//! Parse the typed project read request and render its bounded projection.
use super::{MAX_PAGE_BYTES, ProjectTicket, Request, commands, value};
use nw_domain::{
    DomainError, Result,
    projects::{
        self as domain,
        edit::ProjectRead,
        views::{InspectInput, SequenceInspectInput},
        *,
    },
};
use serde_json::{Value, json};

pub(super) struct Query {
    pub(super) projection: String,
    pub(super) revision: Option<Revision>,
    pub(super) replacement: Option<String>,
    pub(super) cursor: Option<String>,
    pub(super) marker_snapshot: bool,
    limit: usize,
    entity: Option<EntityId>,
    include_adjacent: bool,
    bin: Option<EntityId>,
    bin_query: Option<String>,
    asset_filter: Option<asset_query::Filter>,
    asset_sort: Option<asset_query::Sort>,
    pub(super) preset_id: Option<EntityId>,
    sequence: Option<EntityId>,
    tracks: Vec<EntityId>,
    range: Option<nw_domain::time::TimeRange>,
    pub(super) binding: String,
}
impl Query {
    pub(super) fn parse(request: &Request) -> Result<Self> {
        let mut query = if request.command.id == asset_query::COMMAND {
            let input: asset_query::Input = commands::parse(request.params.clone())?;
            if let Some(filter) = &input.filter {
                filter.validate()?;
            }
            if input.preset_id.is_some()
                && (input.bin_id.is_none() || input.filter.is_some() || input.sort.is_some())
            {
                return Err(domain::invalid(
                    "A saved asset view requires a bin and no ad hoc filter or sort",
                ));
            }
            if input.sort == Some(asset_query::Sort::NameDesc) && input.bin_id.is_none() {
                return Err(domain::invalid(
                    "Descending name sort requires an explicit bin",
                ));
            }
            Self {
                projection: asset_query::PROJECTION.into(),
                revision: input.revision,
                replacement: input.replace_snapshot,
                cursor: input.cursor,
                marker_snapshot: false,
                limit: input.limit,
                entity: None,
                include_adjacent: false,
                bin: input.bin_id,
                bin_query: None,
                asset_filter: input.filter,
                asset_sort: Some(input.sort.unwrap_or_default()),
                preset_id: input.preset_id,
                sequence: None,
                tracks: Vec::new(),
                range: None,
                binding: String::new(),
            }
        } else if request.command.id == "projects.inspect" {
            let input: InspectInput = commands::parse(request.params.clone())?;
            if input.sort != "label" {
                return Err(domain::invalid("Project bin sort is label then ID"));
            }
            match input.projection.as_str() {
                "summary"
                    if input.entity_id.is_none()
                        && input.bin_id.is_none()
                        && input.query.is_none()
                        && input.cursor.is_none()
                        && !input.include_adjacent => {}
                "entity"
                    if input.entity_id.is_some()
                        && input.bin_id.is_none()
                        && input.query.is_none()
                        && input.cursor.is_none() => {}
                "bin_page"
                    if input.bin_id.is_some()
                        && input.entity_id.is_none()
                        && !input.include_adjacent => {}
                _ => {
                    return Err(domain::invalid(
                        "Invalid project projection or projection-specific fields",
                    ));
                }
            }
            if let Some(query) = input.query.as_deref() {
                domain::label(query)?;
            }
            Self {
                projection: input.projection,
                revision: input.revision,
                replacement: input.replace_snapshot,
                cursor: input.cursor,
                marker_snapshot: false,
                limit: input.limit,
                entity: input.entity_id,
                include_adjacent: input.include_adjacent,
                bin: input.bin_id,
                bin_query: input.query,
                asset_filter: None,
                asset_sort: None,
                preset_id: None,
                sequence: None,
                tracks: Vec::new(),
                range: None,
                binding: String::new(),
            }
        } else {
            let input: SequenceInspectInput = commands::parse(request.params.clone())?;
            if input.marker_snapshot
                && (input.projection != "marker_page" || input.revision.is_none())
            {
                return Err(domain::invalid(
                    "A marker snapshot requires marker_page and an explicit revision",
                ));
            }
            match input.projection.as_str() {
                "entity"
                    if input.track_ids.is_empty()
                        && input.range.is_none()
                        && input.cursor.is_none() => {}
                "track_page" | "marker_page"
                    if input.track_ids.is_empty() && input.range.is_none() => {}
                "viewport"
                    if !input.track_ids.is_empty()
                        && input.track_ids.len() <= 64
                        && input.range.is_some() => {}
                _ => {
                    return Err(domain::invalid(
                        "Invalid sequence projection or projection-specific fields",
                    ));
                }
            }
            if let Some(range) = &input.range {
                range.validate()?;
            }
            let mut tracks = input.track_ids;
            tracks.sort();
            if tracks.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(domain::invalid("Duplicate viewport tracks"));
            }
            Self {
                projection: input.projection,
                revision: input.revision,
                replacement: input.replace_snapshot,
                cursor: input.cursor,
                marker_snapshot: input.marker_snapshot,
                limit: input.limit,
                entity: None,
                include_adjacent: false,
                bin: None,
                bin_query: None,
                asset_filter: None,
                asset_sort: None,
                preset_id: None,
                sequence: Some(input.sequence_id),
                tracks,
                range: input.range,
                binding: String::new(),
            }
        };
        if !(1..=512).contains(&query.limit)
            || query.cursor.as_ref().is_some_and(|v| v.len() > 2048)
            || query
                .replacement
                .as_ref()
                .is_some_and(|v| validate_id(v).is_err())
            || (query.cursor.is_some() && query.replacement.is_some())
        {
            return Err(domain::invalid(
                "Invalid project page size, cursor or replacement",
            ));
        }
        let mut binding = json!({"command":request.command.id,"projection":query.projection,"limit":query.limit,"entity":query.entity,"bin":query.bin,"sequence":query.sequence,"tracks":query.tracks,"range":query.range,"sort":"label_or_track_order_exact_grid"});
        if query.marker_snapshot {
            binding["marker_snapshot"] = json!(true);
        }
        // This option enriches a cursor-free entity in the same captured snapshot.
        // It adds no distinct pagination or authorization binding.
        if let Some(name) = &query.bin_query {
            binding["query"] = json!(name);
        }
        if let Some(filter) = &query.asset_filter {
            binding["filter"] = json!(filter);
        }
        if let Some(sort) = query
            .asset_sort
            .filter(|sort| *sort != asset_query::Sort::default())
        {
            binding["sort"] = json!(sort);
        }
        if let Some(preset) = &query.preset_id {
            binding["preset_id"] = json!(preset);
        }
        query.binding =
            serde_json::to_string(&binding).map_err(|e| domain::invalid(e.to_string()))?;
        if query.binding.len() > 8192 {
            return Err(domain::limit("Project query binding exceeds 8 KiB"));
        }
        Ok(query)
    }
    pub(super) fn use_preset(&mut self, options: asset_presets::Options) {
        self.asset_filter = options.filter;
        self.asset_sort = Some(options.sort);
    }
    pub(super) fn render(
        &self,
        ticket: &ProjectTicket,
        id: &str,
        binding: &str,
        after: Option<&str>,
        prior_count: usize,
    ) -> Result<Value> {
        let read = &ticket.read;
        let header = read.header();
        let mut result = json!({"schema_version":1,"project_revision":ticket.project_revision,"snapshot_id":id,"snapshot_expires_at":ticket.expires_at,"projection":self.projection,"event_cursor":null});
        match self.projection.as_str() {
            "summary" => {
                result["project_id"] = json!(header.id);
                result["root_bin_id"] = json!(header.root_bin_id);
                result["name"] = json!(header.name);
                result["entity_count"] = json!(header.entity_count);
                result["sequence_count"] = json!(header.sequence_count);
                result["schema_major"] = json!(header.schema_major);
                result["envelope_version"] = json!(header.envelope_version);
                result["compatibility"] = json!(if header.writable().is_ok() {
                    "supported"
                } else {
                    "read_only_unsupported"
                });
                result["history"] = read.history_summary()?;
            }
            "entity" => {
                let entity_id = self
                    .entity
                    .as_ref()
                    .or(self.sequence.as_ref())
                    .ok_or_else(|| domain::invalid("Entity identity required"))?;
                let entity = read.entity(entity_id)?;
                if self.sequence.is_some() && entity.kind != "sequence" {
                    return Err(DomainError::object_not_found());
                }
                let projection = entity_projection(&entity)?;
                if self.include_adjacent
                    && entity.kind == "clip"
                    && entity.semantics().is_ok()
                    && projection.get("payload_json").is_none()
                {
                    let clip = entity.payload::<Clip>("clip")?;
                    result["adjacent_clips"] = value(&read.adjacent_clips(entity_id, &clip)?)?;
                    // Keep clip inspection available when a legacy link graph cannot be resolved.
                    result["trim_grids"] =
                        value(&domain::edit::linked_trim_grids(read, entity_id).ok())?;
                }
                result["entity"] = projection;
            }
            _ => {
                let page = match self.projection.as_str() {
                    "bin_page" => {
                        let budget = MAX_PAGE_BYTES - 8192;
                        if let Some(sort) = self.asset_sort {
                            let matcher =
                                self.asset_filter.as_ref().map(asset_query::Filter::matcher);
                            read.bin_filtered_page(
                                self.bin.as_ref(),
                                after,
                                self.limit,
                                budget,
                                sort,
                                |name, kind| {
                                    matcher.as_ref().is_none_or(|matches| matches(name, kind))
                                },
                            )?
                        } else {
                            let bin = self
                                .bin
                                .as_ref()
                                .ok_or_else(|| domain::invalid("Bin identity required"))?;
                            if let Some(query) = self.bin_query.as_deref() {
                                read.bin_search_page(bin, after, self.limit, budget, query)?
                            } else {
                                read.bin_page(bin, after, self.limit, budget)?
                            }
                        }
                    }
                    "track_page" => read.track_page(
                        self.sequence
                            .as_ref()
                            .ok_or_else(|| domain::invalid("Sequence identity required"))?,
                        after,
                        self.limit,
                        MAX_PAGE_BYTES - 8192,
                    )?,
                    "marker_page" => read.marker_page(
                        self.sequence
                            .as_ref()
                            .ok_or_else(|| domain::invalid("Sequence identity required"))?,
                        after,
                        self.limit,
                        MAX_PAGE_BYTES - 8192,
                    )?,
                    "viewport" => read.clip_range(
                        self.sequence
                            .as_ref()
                            .ok_or_else(|| domain::invalid("Sequence identity required"))?,
                        &self.tracks,
                        self.range
                            .ok_or_else(|| domain::invalid("Viewport range required"))?,
                        after,
                        self.limit,
                        MAX_PAGE_BYTES - 8192,
                    )?,
                    _ => return Err(domain::invalid("Unknown project projection")),
                };
                let count = prior_count
                    .checked_add(page.items.len())
                    .ok_or_else(|| domain::limit("Cursor item count overflow"))?;
                result["items"] = json!(page.items);
                result["next_cursor"] = json!(
                    page.next_key
                        .as_ref()
                        .map(|key| ticket.cursor(id, binding, key, count))
                );
                result["total_count"] = json!(if self.bin_query.is_some()
                    || self.asset_sort.is_some()
                    || matches!(self.projection.as_str(), "viewport" | "marker_page")
                {
                    count
                } else {
                    page.total_count
                });
                result["count_accuracy"] = json!(page.count_accuracy);
            }
        }
        if serde_json::to_vec(&result)
            .map_err(|e| domain::invalid(e.to_string()))?
            .len()
            > MAX_PAGE_BYTES
        {
            return Err(domain::limit(
                "Detail section exceeds the bounded project response budget",
            ));
        }
        Ok(result)
    }
}
fn entity_projection(entity: &EntityEnvelope) -> Result<Value> {
    let mut result = json!({"id":entity.id,"kind":entity.kind,"kind_version":entity.kind_version,"envelope_version":entity.envelope_version,"owner_id":entity.owner_id,"enabled":entity.enabled,"references":entity.references,"semantic_scope":entity.semantic_scope,"name":entity.label,"payload_sha256":entity.payload_sha256,"compatibility":if entity.semantics().is_ok() { "supported_or_optional_annotation" } else { "read_only_affected_scope" }});
    let payload = if entity.envelope_version == 1
        && entity.clip_effects_codec()
        && entity.semantics().is_ok()
    {
        let mut payload = value(&entity.payload::<Clip>("clip")?)?;
        payload["picture_effects"] = value(&entity.clip_effects()?)?;
        payload
    } else if entity.envelope_version == 1 && entity.clip_gain_codec() && entity.semantics().is_ok()
    {
        let mut payload = value(&entity.payload::<Clip>("clip")?)?;
        payload["gain_centidb"] = json!(entity.clip_gain_centidb()?);
        payload
    } else if entity.envelope_version == 1
        && entity.gain_track_codec()
        && entity.semantics().is_ok()
    {
        match entity.payload::<Track>("track") {
            Ok(track) if track.kind == TrackKind::Audio => {
                let mut payload = value(&track)?;
                payload["gain_centidb"] = json!(entity.track_gain_centidb()?);
                payload
            }
            _ => json!({"payload_json":entity.payload_json}),
        }
    } else if entity.envelope_version == 1 && entity.kind_version == 1 {
        match entity.kind.as_str() {
            "clip" => value(&entity.payload::<Clip>("clip")?)?,
            "sequence" => value(&entity.payload::<Sequence>("sequence")?)?,
            "track" => value(&entity.payload::<Track>("track")?)?,
            "bin" => value(&entity.payload::<Bin>("bin")?)?,
            "sequence_marker" => value(&entity.payload::<SequenceMarker>("sequence_marker")?)?,
            "source_binding" => {
                let mut value = value(&entity.payload::<SourceBinding>("source_binding")?)?;
                if let Some(kind) = value.as_object_mut().and_then(|v| v.remove("kind")) {
                    value["source_kind"] = kind;
                }
                value
            }
            _ => json!({"payload_json":entity.payload_json}),
        }
    } else {
        json!({"payload_json":entity.payload_json})
    };
    if let Some(fields) = payload.as_object() {
        result
            .as_object_mut()
            .expect("Object projection")
            .extend(fields.clone());
    }
    if let Some(label_id) = asset_labels::read(entity)? {
        result["label_id"] = json!(label_id);
    }
    Ok(result)
}
