//! Compiler-only identity reads admit index/raw bytes before allocation or decoding.
use super::{ProjectReadSnapshot, RECORDS, bounded_table_raw, decode, domain, entity_key, storage};
use nw_domain::{
    DomainError, Result,
    media::{
        MAX_CLIPS, MAX_RAW_BYTES, MAX_TRACKS, RenderRead, StillBoundary, StillBoundaryDirection,
        StillBoundaryRead,
    },
    projects::{
        EntityId, Track,
        views::{ClipSummary, TrackSummary},
    },
    time::{Rational, TimeRange},
};
use redb::ReadableTable;
use std::collections::BTreeSet;

impl RenderRead for ProjectReadSnapshot {
    fn render_header_raw(&self) -> &str {
        self.header_raw()
    }

    fn render_raw_entity(
        &self,
        id: &EntityId,
        remaining_raw_bytes: usize,
    ) -> Result<Option<String>> {
        if remaining_raw_bytes > MAX_RAW_BYTES {
            return Err(domain::limit("Invalid compiler raw admission"));
        }
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        // bounded_table_raw checks AccessGuard length before UTF-8 copying. A zero
        // remaining budget also rejects a present row before allocating its String.
        bounded_table_raw(
            &table,
            &entity_key(&self.header.id, id),
            remaining_raw_bytes.min(192 * 1024),
        )
    }

    fn track_ids_for_render(
        &self,
        sequence: &EntityId,
        declared_tracks: usize,
        limit: usize,
    ) -> Result<Vec<EntityId>> {
        if !(1..=MAX_TRACKS).contains(&limit) || declared_tracks > limit {
            return Err(domain::limit("Render exceeds bounded track admission"));
        }
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let prefix = format!("project-track/{}/{sequence}/", self.header.id);
        let mut ids = Vec::new();
        let mut seen = BTreeSet::new();
        let mut bytes = 0;
        for row in table.range(prefix.as_str()..).map_err(storage)? {
            let (key, data) = row.map_err(storage)?;
            if !key.value().starts_with(&prefix) {
                break;
            }
            if ids.len() == limit
                || data.value().len() > 1024
                || data.value().len() > (MAX_TRACKS * 1024usize).saturating_sub(bytes)
            {
                return Err(domain::limit(
                    "Compiler track index exceeds summary admission",
                ));
            }
            bytes += data.value().len();
            let summary: TrackSummary = decode(data.value())?;
            if key.value() != format!("{prefix}{:08x}/{}", summary.order, summary.id)
                || !seen.insert(summary.id.clone())
            {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "Compiler track index identity/order differs",
                ));
            }
            ids.push(summary.id);
        }
        if ids.len() != declared_tracks {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Compiler requires the complete declared track index",
            ));
        }
        Ok(ids)
    }

    fn clip_ids_for_render(
        &self,
        sequence: &EntityId,
        track_id: &EntityId,
        track: &Track,
        range: TimeRange,
        limit: usize,
    ) -> Result<Vec<EntityId>> {
        self.bounded_clip_ids(
            sequence,
            track_id,
            track,
            (range.start, Some(range.end)),
            limit,
        )
    }
}

impl StillBoundaryRead for ProjectReadSnapshot {
    fn visit_still_boundary(
        &self,
        boundary: &StillBoundary<'_>,
        mut remaining_raw_bytes: usize,
        visit: &mut dyn FnMut(&ClipSummary, &str) -> Result<bool>,
    ) -> Result<()> {
        boundary.range.validate()?;
        if remaining_raw_bytes > MAX_RAW_BYTES {
            return Err(domain::limit("Invalid still boundary raw admission"));
        }
        let from = domain::grid_tick(boundary.range.start, boundary.grid)?;
        let to = domain::grid_tick(boundary.range.end, boundary.grid)?;
        let prefix = format!(
            "project-clip/{}/{}/{}/",
            self.header.id, boundary.sequence, boundary.track
        );
        let lower = format!("{prefix}{from:016x}/");
        let upper = format!("{prefix}{to:016x}/");
        let reverse = boundary.direction == StillBoundaryDirection::Before;
        let start = if reverse { &prefix } else { &lower };
        let table = self.read.open_table(RECORDS).map_err(storage)?;
        let mut rows = table
            .range(start.as_str()..upper.as_str())
            .map_err(storage)?;
        for scanned in 0..=MAX_CLIPS {
            let Some(row) = (if reverse {
                rows.next_back()
            } else {
                rows.next()
            }) else {
                return Ok(());
            };
            let (key, data) = row.map_err(storage)?;
            if scanned == MAX_CLIPS || data.value().len() > 1024 {
                return Err(domain::limit("Still boundary index exceeds its row budget"));
            }
            let clip: ClipSummary = decode(data.value())?;
            let tick = domain::grid_tick(clip.sequence_start, boundary.grid)?;
            if clip.track_id != *boundary.track
                || clip.duration <= Rational::ZERO
                || key.value() != format!("{prefix}{tick:016x}/{}", clip.id)
            {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "Still boundary clip index identity or grid differs",
                ));
            }
            // One predecessor may start outside the range and end within it.
            let predecessor = tick < from;
            if predecessor
                && clip.sequence_start.checked_add(clip.duration)? <= boundary.range.start
            {
                return Ok(());
            }
            let raw = bounded_table_raw(
                &table,
                &entity_key(&self.header.id, &clip.id),
                remaining_raw_bytes.min(192 * 1024),
            )?
            .ok_or_else(DomainError::object_not_found)?;
            remaining_raw_bytes -= raw.len();
            if visit(&clip, &raw)? || predecessor {
                return Ok(());
            }
        }
        Err(domain::limit("Still boundary index exceeds its row budget"))
    }
}

impl ProjectReadSnapshot {
    /// Enumerate the complete direct clip index of one selected track.
    pub fn direct_source_clip_ids(
        &self,
        sequence: &EntityId,
        track_id: &EntityId,
        track: &Track,
        remaining_clips: usize,
    ) -> Result<Vec<EntityId>> {
        if track.clip_count > remaining_clips {
            return Err(domain::limit("Direct source preview exceeds 128 clips"));
        }
        let ids = self.bounded_clip_ids(
            sequence,
            track_id,
            track,
            (Rational::ZERO, None),
            remaining_clips.max(1),
        )?;
        if ids.len() != track.clip_count {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Direct source preview requires the complete declared clip index",
            ));
        }
        Ok(ids)
    }

    fn bounded_clip_ids(
        &self,
        sequence: &EntityId,
        track_id: &EntityId,
        track: &Track,
        range: (Rational, Option<Rational>),
        limit: usize,
    ) -> Result<Vec<EntityId>> {
        if !(1..=MAX_CLIPS).contains(&limit) {
            return Err(domain::limit("Invalid compiler clip admission"));
        }
        let (rows, more) = self.clip_rows_with_track(
            sequence,
            track_id,
            track,
            range,
            (None, limit),
            Some(MAX_CLIPS * 1024),
        )?;
        if more {
            return Err(domain::limit("Compiler interval index exceeds128 clips"));
        }
        let prefix = format!("project-clip/{}/{sequence}/{track_id}/", self.header.id);
        let mut seen = BTreeSet::new();
        let mut ids = Vec::with_capacity(rows.len());
        for (key, summary) in rows {
            let tick = domain::grid_tick(summary.sequence_start, track.grid)?;
            if summary.track_id != *track_id
                || key != format!("{prefix}{tick:016x}/{}", summary.id)
                || !seen.insert(summary.id.clone())
            {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "Compiler interval index identity/track differs",
                ));
            }
            ids.push(summary.id);
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) fn exercise_compiler_admission() {
    tests::run();
}
