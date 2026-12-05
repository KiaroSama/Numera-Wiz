//! Read indexed entities and time windows from one retained snapshot.
use super::*;
use nw_domain::projects::marker_navigation::{Direction, Target};
use nw_domain::time::Rational;

impl ProjectReadSnapshot {
    pub fn header(&self) -> &ProjectHeader {
        &self.header
    }
    pub fn header_raw(&self) -> &str {
        &self.header_raw
    }
    pub fn history_summary(&self) -> Result<Value> {
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let raw = bounded_table_raw(
            &table,
            &format!("project-history-summary/{}", self.header.id),
            4096,
        )?
        .ok_or_else(|| DomainError::new("PROJECT_CORRUPT", "Project history summary is missing"))?;
        serde_json::from_str(&raw).map_err(storage)
    }
    pub fn history(&self) -> Result<ProjectHistory> {
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        table_value(&table, &format!("project-history/{}", self.header.id))?.ok_or_else(|| {
            DomainError::new("PROJECT_CORRUPT", "Project history checkpoint missing")
        })
    }
    pub fn patch(&self, id: &OperationId) -> Result<StoredPatch> {
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        table_value(&table, &format!("project-patch/{}/{id}", self.header.id))?
            .ok_or_else(|| DomainError::new("PROJECT_CORRUPT", "Retained history patch missing"))
    }
    pub fn bin_page(
        &self,
        bin: &EntityId,
        after: Option<&str>,
        limit: usize,
        budget: usize,
    ) -> Result<IndexedPage> {
        self.bin_page_ordered(
            bin,
            after,
            limit,
            budget,
            domain::asset_query::Sort::NameAsc,
        )
    }
    fn bin_page_ordered(
        &self,
        bin: &EntityId,
        after: Option<&str>,
        limit: usize,
        budget: usize,
        sort: domain::asset_query::Sort,
    ) -> Result<IndexedPage> {
        let owner: Bin = self.entity(bin)?.payload("bin")?;
        self.index_page(
            &format!("project-bin/{}/{bin}/", self.header.id),
            after,
            limit,
            budget,
            owner.member_count,
            sort,
        )
    }
    pub fn bin_search_page(
        &self,
        bin: &EntityId,
        after: Option<&str>,
        limit: usize,
        budget: usize,
        query: &str,
    ) -> Result<IndexedPage> {
        domain::label(query)?;
        let needle = query.to_lowercase();
        self.bin_filtered_page(
            Some(bin),
            after,
            limit,
            budget,
            domain::asset_query::Sort::NameAsc,
            |name, _| name.to_lowercase().contains(&needle),
        )
    }
    pub fn bin_filtered_page(
        &self,
        bin: Option<&EntityId>,
        after: Option<&str>,
        limit: usize,
        budget: usize,
        sort: domain::asset_query::Sort,
        matches: impl Fn(&str, &str) -> bool,
    ) -> Result<IndexedPage> {
        let mut page = if let Some(bin) = bin {
            self.bin_page_ordered(bin, after, limit, budget, sort)?
        } else {
            self.index_page(
                &format!("project-bin/{}/", self.header.id),
                after,
                limit,
                budget,
                0,
                domain::asset_query::Sort::NameAsc,
            )?
        };
        // Keep the original next key even when the scanned page has no match.
        for item in std::mem::take(&mut page.items) {
            let corrupt =
                || DomainError::new("PROJECT_CORRUPT", "Bin index is missing item fields");
            let name = item["name"].as_str().ok_or_else(corrupt)?;
            let kind = item["kind"].as_str().ok_or_else(corrupt)?;
            if matches(name, kind) {
                page.items.push(item);
            }
        }
        page.total_count = page.items.len();
        if page.next_key.is_some() {
            page.count_accuracy = "lower_bound".into();
        }
        Ok(page)
    }
    pub fn track_page(
        &self,
        sequence: &EntityId,
        after: Option<&str>,
        limit: usize,
        budget: usize,
    ) -> Result<IndexedPage> {
        let owner: Sequence = self.entity(sequence)?.payload("sequence")?;
        let mut page = self.index_page(
            &format!("project-track/{}/{sequence}/", self.header.id),
            after,
            limit,
            budget,
            owner.track_count,
            domain::asset_query::Sort::NameAsc,
        )?;
        for item in &mut page.items {
            if item.get("enabled").is_none() {
                let summary: TrackSummary =
                    serde_json::from_value(item.clone()).map_err(storage)?;
                let entity = self.entity(&summary.id)?;
                if entity.kind != "track" || entity.owner_id.as_ref() != Some(sequence) {
                    return Err(domain::invalid("Track index points to a different entity"));
                }
                item["enabled"] = json!(entity.enabled);
            }
        }
        Ok(page)
    }
    pub fn marker_page(
        &self,
        sequence: &EntityId,
        after: Option<&str>,
        limit: usize,
        budget: usize,
    ) -> Result<IndexedPage> {
        let _: Sequence = self.entity(sequence)?.payload("sequence")?;
        let mut page = self.index_page(
            &format!("project-marker/{}/{sequence}/", self.header.id),
            after,
            limit,
            budget,
            0,
            domain::asset_query::Sort::NameAsc,
        )?;
        if page.next_key.is_some() {
            page.count_accuracy = "lower_bound".into();
        }
        Ok(page)
    }
    pub fn neighboring_marker(
        &self,
        sequence: &EntityId,
        at: Rational,
        direction: Direction,
    ) -> Result<(Rational, Option<Target>)> {
        use std::ops::Bound::{Excluded, Included};
        let sequence_entity = self.entity(sequence)?;
        sequence_entity.semantics()?;
        let rate = sequence_entity
            .payload::<Sequence>("sequence")?
            .settings
            .frame_rate;
        if at < Rational::ZERO || rate <= Rational::ZERO {
            return Err(domain::invalid(
                "Marker navigation needs a nonnegative playhead and positive sequence rate",
            ));
        }
        let ticks_num = i128::from(at.numerator()) * i128::from(rate.numerator());
        let ticks_den = i128::from(at.denominator()) * i128::from(rate.denominator());
        let floor = ticks_num / ticks_den;
        let ceiling = if ticks_num % ticks_den == 0 {
            floor
        } else {
            floor + 1
        };

        let prefix = format!("project-marker/{}/{sequence}/", self.header.id);
        let index_end = format!("{prefix}\u{10ffff}");
        let boundary = match direction {
            Direction::Previous => ceiling,
            Direction::Next => floor + 1,
        };
        let boundary = u64::try_from(boundary).map_or_else(
            |_| index_end.clone(),
            |tick| format!("{prefix}{tick:016x}/"),
        );
        if (direction == Direction::Previous && at == Rational::ZERO)
            || (direction == Direction::Next && boundary == index_end)
        {
            return Ok((rate, None));
        }

        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let bounds = match direction {
            Direction::Previous => (Included(prefix.as_str()), Excluded(boundary.as_str())),
            Direction::Next => (Included(boundary.as_str()), Excluded(index_end.as_str())),
        };
        let mut rows = table.range(bounds).map_err(storage)?;
        let row = match direction {
            Direction::Previous => rows.next_back(),
            Direction::Next => rows.next(),
        };
        let Some(row) = row else {
            return Ok((rate, None));
        };
        let (key, raw) = row.map_err(storage)?;
        if raw.value().len() > PAGE_BYTES {
            return Err(domain::limit(
                "The indexed marker exceeds the page byte budget",
            ));
        }
        let summary: MarkerSummary = decode(raw.value())?;
        let tick = grid_tick(summary.at, rate)?;
        if key.value() != format!("{prefix}{tick:016x}/{}", summary.id)
            || !direction.includes(summary.at, at)
        {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Sequence marker index differs",
            ));
        }
        Ok((
            rate,
            Some(Target {
                id: summary.id,
                at: summary.at,
            }),
        ))
    }
    fn index_page(
        &self,
        prefix: &str,
        after: Option<&str>,
        limit: usize,
        budget: usize,
        total: usize,
        sort: domain::asset_query::Sort,
    ) -> Result<IndexedPage> {
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let (rows, more) = bounded_range(&table, prefix, after, limit, budget, sort)?;
        let next_key = if more {
            rows.last().map(|r| r.0.clone())
        } else {
            None
        };
        let scanned = rows.len() + usize::from(more);
        Ok(IndexedPage {
            items: rows.into_iter().map(|r| r.1).collect(),
            next_key,
            total_count: total,
            count_accuracy: "exact".into(),
            scanned,
        })
    }
    fn clip_rows(
        &self,
        sequence: &EntityId,
        track_id: &EntityId,
        start: nw_domain::time::Rational,
        end: Option<nw_domain::time::Rational>,
        after: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<(String, ClipSummary)>, bool)> {
        let track: Track = self.entity(track_id)?.payload("track")?;
        self.clip_rows_with_track(
            sequence,
            track_id,
            &track,
            (start, end),
            (after, limit),
            None,
        )
    }
    // The legacy wrapper keeps its exact admission behavior. Compiler callers already
    // hold a budget-admitted Track and bound raw index bytes before summary decoding.
    pub(super) fn clip_rows_with_track(
        &self,
        sequence: &EntityId,
        track_id: &EntityId,
        track: &Track,
        range: (nw_domain::time::Rational, Option<nw_domain::time::Rational>),
        page: (Option<&str>, usize),
        summary_budget: Option<usize>,
    ) -> Result<(Vec<(String, ClipSummary)>, bool)> {
        let (start, end) = range;
        let (after, limit) = page;
        let mut summary_bytes = 0;
        let mut admit_summary = |bytes: usize| -> Result<()> {
            if let Some(budget) = summary_budget {
                if bytes > 1024 || bytes > budget.saturating_sub(summary_bytes) {
                    return Err(domain::limit(
                        "Compiler clip index exceeds summary admission",
                    ));
                }
                summary_bytes += bytes;
            }
            Ok(())
        };
        if track.sequence_id != *sequence {
            return Err(domain::invalid("Viewport track is not in this sequence"));
        }
        let prefix = format!("project-clip/{}/{sequence}/{track_id}/", self.header.id);
        let scaled = start.checked_mul(track.grid)?;
        let tick = scaled.numerator() / scaled.denominator();
        let lower = format!("{prefix}{tick:016x}/");
        let upper = if let Some(end) = end {
            let upper_time = end.checked_mul(track.grid)?;
            let upper_tick = upper_time.numerator() / upper_time.denominator();
            format!(
                "{prefix}{:016x}/",
                upper_tick
                    .checked_add(1)
                    .ok_or_else(|| domain::limit("Viewport grid overflow"))?
            )
        } else {
            format!("{prefix}\u{10ffff}")
        };
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let mut rows = Vec::new();
        if after.is_none()
            && let Some(row) = table
                .range(prefix.as_str()..lower.as_str())
                .map_err(storage)?
                .next_back()
        {
            let (key, data) = row.map_err(storage)?;
            admit_summary(data.value().len())?;
            let clip: ClipSummary = decode(data.value())?;
            if clip.sequence_start.checked_add(clip.duration)? > start {
                if limit == 0 {
                    return Ok((rows, true));
                }
                rows.push((key.value().to_owned(), clip));
            }
        }
        if after.is_some_and(|a| !a.starts_with(&prefix)) {
            return Err(domain::invalid(
                "Clip continuation is outside the selected track",
            ));
        }
        for row in table
            .range(after.unwrap_or(&lower)..upper.as_str())
            .map_err(storage)?
        {
            let (key, data) = row.map_err(storage)?;
            if after == Some(key.value()) {
                continue;
            }
            admit_summary(data.value().len())?;
            let clip: ClipSummary = decode(data.value())?;
            if end.is_some_and(|end| clip.sequence_start >= end) {
                break;
            }
            if clip.sequence_start.checked_add(clip.duration)? <= start {
                continue;
            }
            if rows.len() == limit {
                return Ok((rows, true));
            }
            rows.push((key.value().to_owned(), clip));
        }
        Ok((rows, false))
    }
    pub fn adjacent_clips(
        &self,
        selected: &EntityId,
        clip: &Clip,
    ) -> Result<nw_domain::projects::views::ClipNeighbors> {
        let invalid_index = || {
            DomainError::new(
                "PROJECT_CORRUPT",
                "Selected clip differs from its track index",
            )
        };
        let track: Track = self.entity(&clip.track_id)?.payload("track")?;
        let tick = Rational::new(track.grid.denominator(), track.grid.numerator())?;
        let end = clip.end()?;
        let range = (
            clip.sequence_start.checked_sub(tick)?.max(Rational::ZERO),
            Some(end.checked_add(tick)?),
        );
        let (rows, more) = self.clip_rows_with_track(
            &clip.sequence_id,
            &clip.track_id,
            &track,
            range,
            (None, 3),
            // Include the predecessor and upper-bound rows read by the range scan.
            Some(5 * 1024),
        )?;
        if more {
            return Err(invalid_index());
        }
        let mut neighbors = nw_domain::projects::views::ClipNeighbors {
            left: None,
            right: None,
        };
        let mut found = false;
        let prefix = format!(
            "project-clip/{}/{}/{}/",
            self.header.id, clip.sequence_id, clip.track_id
        );
        for (key, row) in rows {
            let start = grid_tick(row.sequence_start, track.grid)?;
            if row.track_id != clip.track_id
                || row.duration <= Rational::ZERO
                || key != format!("{prefix}{start:016x}/{}", row.id)
            {
                return Err(invalid_index());
            }
            if &row.id == selected {
                if found
                    || row.sequence_start != clip.sequence_start
                    || row.duration != clip.duration
                    || row.source_id != clip.source_id
                {
                    return Err(invalid_index());
                }
                found = true;
                continue;
            }
            let slot = if row.sequence_start.checked_add(row.duration)? == clip.sequence_start {
                &mut neighbors.left
            } else if row.sequence_start == end {
                &mut neighbors.right
            } else {
                return Err(invalid_index());
            };
            if slot.replace(row.id).is_some() {
                return Err(invalid_index());
            }
        }
        if !found {
            return Err(invalid_index());
        }
        Ok(neighbors)
    }

    pub fn clip_range(
        &self,
        sequence: &EntityId,
        track_ids: &[EntityId],
        range: nw_domain::time::TimeRange,
        after: Option<&str>,
        limit: usize,
        budget: usize,
    ) -> Result<IndexedPage> {
        range.validate()?;
        if track_ids.is_empty() || track_ids.len() > 64 || limit == 0 || limit > 512 {
            return Err(domain::limit(
                "Viewport requires 1-64 tracks and 1-512 items",
            ));
        }
        let _: Sequence = self.entity(sequence)?.payload("sequence")?;
        let mut tracks = Vec::new();
        let mut seen = BTreeSet::new();
        for id in track_ids {
            if !seen.insert(id.clone()) {
                return Err(domain::invalid("Duplicate viewport track"));
            }
            let track: Track = self.entity(id)?.payload("track")?;
            if track.sequence_id != *sequence {
                return Err(domain::invalid(
                    "Viewport track belongs to another sequence",
                ));
            }
            tracks.push((track.order, id));
        }
        tracks.sort();
        let continuation = after
            .map(|key| {
                key.split_once(':')
                    .ok_or_else(|| domain::invalid("Invalid viewport continuation"))
            })
            .transpose()?;
        let mut items = Vec::new();
        let mut bytes = 0;
        let mut last = None;
        let mut scanned = tracks.len();
        for (order, track) in tracks {
            let order_key = format!("{order:08x}");
            if continuation.is_some_and(|(saved, _)| saved > order_key.as_str()) {
                continue;
            }
            let track_after = continuation
                .filter(|(saved, _)| *saved == order_key.as_str())
                .map(|(_, key)| key);
            let (rows, more) = self.clip_rows(
                sequence,
                track,
                range.start,
                Some(range.end),
                track_after,
                limit + 1,
            )?;
            scanned += rows.len() + 1;
            for (key, item) in rows {
                let encoded = encode(&item)?;
                if items.len() == limit || bytes + encoded.len() + 1 > budget {
                    if items.is_empty() {
                        return Err(domain::limit("Viewport summary exceeds page budget"));
                    }
                    return Ok(IndexedPage {
                        total_count: items.len(),
                        items,
                        next_key: last,
                        count_accuracy: "lower_bound".into(),
                        scanned,
                    });
                }
                bytes += encoded.len() + 1;
                items.push(serde_json::to_value(item).map_err(storage)?);
                last = Some(format!("{order_key}:{key}"));
            }
            if more {
                return Ok(IndexedPage {
                    total_count: items.len(),
                    items,
                    next_key: last,
                    count_accuracy: "lower_bound".into(),
                    scanned,
                });
            }
        }
        Ok(IndexedPage {
            total_count: items.len(),
            items,
            next_key: None,
            count_accuracy: "exact".into(),
            scanned,
        })
    }
}
impl ProjectRead for ProjectReadSnapshot {
    fn header(&self) -> &ProjectHeader {
        &self.header
    }
    fn raw_entity(&self, id: &EntityId) -> Result<Option<String>> {
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        bounded_table_raw(&table, &entity_key(&self.header.id, id), 192 * 1024)
    }
    fn has_dependency_target(&self, id: &EntityId) -> Result<bool> {
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let prefix = format!("project-dependency/{}/{id}/", self.header.id);
        let mut rows = table.range(prefix.as_str()..).map_err(storage)?;
        match rows.next() {
            Some(row) => {
                let (key, _) = row.map_err(storage)?;
                Ok(key.value().starts_with(&prefix))
            }
            None => Ok(false),
        }
    }
    fn dependents(&self, id: &EntityId, limit: usize) -> Result<Vec<EntityId>> {
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let prefix = format!("project-dependency/{}/{id}/", self.header.id);
        let mut ids = Vec::new();
        for row in table.range(prefix.as_str()..).map_err(storage)? {
            let (key, value) = row.map_err(storage)?;
            if !key.value().starts_with(&prefix) {
                break;
            }
            if ids.len() >= limit {
                return Err(domain::limit(
                    "Dependency closure exceeds its finite budget",
                ));
            }
            ids.push(decode(value.value())?);
        }
        Ok(ids)
    }
    fn source_clip_ids(&self, id: &EntityId, limit: usize) -> Result<Vec<EntityId>> {
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let project = &self.header.id;
        // The live count includes the retained binding itself and excludes history.
        let references =
            table_value::<Value>(&table, &format!("project-reference/{project}/{id}"))?;
        let corrupt = || {
            DomainError::new(
                "PROJECT_CORRUPT",
                "Live source reference count differs from the clip index",
            )
        };
        let count = references
            .and_then(|value| value["live"].as_u64())
            .and_then(|live| live.checked_sub(1))
            .and_then(|clips| usize::try_from(clips).ok())
            .ok_or_else(corrupt)?;
        if count > limit {
            return Err(domain::limit("Source clip scope exceeds its finite budget"));
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let prefix = format!("project-clip/{project}/");
        let mut ids = BTreeSet::new();
        for (index, row) in table.range(prefix.as_str()..).map_err(storage)?.enumerate() {
            let (key, value) = row.map_err(storage)?;
            if !key.value().starts_with(&prefix) {
                break;
            }
            if index >= PROJECT_GENERATION_LIMIT as usize || value.value().len() > 1024 {
                return Err(domain::limit(
                    "Source clip index exceeds its finite scan budget",
                ));
            }
            let clip: ClipSummary = decode(value.value())?;
            if clip.source_id == *id {
                if !ids.insert(clip.id) {
                    return Err(corrupt());
                }
                if ids.len() == count {
                    return Ok(ids.into_iter().collect());
                }
            }
        }
        Err(corrupt())
    }
    fn intersecting(
        &self,
        sequence: &EntityId,
        track: &EntityId,
        start: nw_domain::time::Rational,
        end: nw_domain::time::Rational,
        limit: usize,
    ) -> Result<Vec<EntityEnvelope>> {
        // A newly-created track has no interval index yet.
        if self.raw_entity(track)?.is_none() {
            return Ok(Vec::new());
        }
        let (rows, more) = self.clip_rows(sequence, track, start, Some(end), None, limit)?;
        if more {
            return Err(domain::limit(
                "Collision candidates exceed the bounded edit closure",
            ));
        }
        rows.iter().map(|(_, clip)| self.entity(&clip.id)).collect()
    }
    fn following(
        &self,
        sequence: &EntityId,
        track: &EntityId,
        from: nw_domain::time::Rational,
        limit: usize,
    ) -> Result<Vec<EntityEnvelope>> {
        let (rows, more) = self.clip_rows(sequence, track, from, None, None, limit)?;
        if more || rows.len() > limit {
            return Err(domain::limit(
                "Gap closure exceeds the permitted clip count",
            ));
        }
        rows.iter().map(|(_, clip)| self.entity(&clip.id)).collect()
    }
}
