//! Shared project presentation and bounded immutable projection controller.
mod asset_labels;
mod asset_log;
mod asset_presets;
mod asset_search;
mod bin_rename;
mod captions;
mod clip_neighbors;
mod clip_rename;
mod clip_selection;
mod clipboard;
#[cfg(test)]
mod editing_panels_tests;
mod export;
#[cfg(test)]
mod feature_panels_tests;
mod forms;
mod frame_export;
mod frame_match;
mod gap_navigation;
mod gif_export;
mod import_place;
mod lanes;
mod marker_csv;
mod marker_navigation;
mod marker_page;
mod mix_peak;
mod navigation;
mod notes;
mod owner_responses;
mod package_plan;
mod program_save;
mod relink;
mod reverse_match;
mod scenes;
mod shortcuts;
mod signal_scopes;
mod source_availability;
mod source_marks;
mod source_patch;
mod source_timecode;
mod subsequence;
#[cfg(test)]
pub(super) mod tests;
mod through_edits;
mod track_exchange;
mod track_removal;
mod viewport;
mod widgets;
use crate::{Action, Asset, AssetSummary, Request, SnapshotPage, WizApp, egui};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use clip_selection::ClipEdit;
use export::TimelineExportMode;
use forms::Forms;
use nw_domain::{
    commands::ProjectRef,
    media_execution::ReviewedMediaPlan,
    projects::{
        Clip, Revision, Sequence, Track, TrackKind, asset_query,
        effects::{ClipEffect, validate_stack},
        views::{
            ClipNeighbors, ClipSummary, MarkerSummary, ProjectItemSummary, ProjectSummary,
            TrackSummary,
        },
    },
    time::{Rational, TimeRange},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};
use track_exchange::TrackDocument;
use web_time::Instant;

const PAGE: usize = 128;
const GROUP_BYTES: usize = 2 * 1024 * 1024;
const TRACKED_HANDLES: usize = 4;
const BINDINGS: usize = 8;

fn exact(value: Rational) -> String {
    format!("{}/{}", value.numerator(), value.denominator())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TrackExchange {
    Otio,
    Fcp7,
    Fcpxml,
    Aaf,
    Omf,
}

impl TrackExchange {
    fn is_binary(self) -> bool {
        matches!(self, Self::Aaf | Self::Omf)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SourceMark {
    In,
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Catalog,
    Summary,
    RevalidateSelection,
    Bin,
    Sequence,
    Tracks,
    Track,
    Viewport,
    Clip,
    Source,
    NextBin,
    NextTracks,
    NextViewport,
    Assets,
    Asset,
    PreviewFrame,
    FrameExport,
    GifExport,
    SourceMark(SourceMark),
    ReverseMatch,
    MatchFrame,
    MatchFrameAsset,
    MatchFramePreview,
    SourceTimecode,
    SourceAvailability,
    CopyClips,
    RelinkReview,
    ScopeImage,
    ScopeStatistics,
    #[cfg(any(target_arch = "wasm32", test))]
    ProgramSegment(u64),
    EdlExport,
    TrackExport(TrackExchange),
    ExportReview,
    ExportSubmit,
    Markers,
    MarkerCsv,
    MarkerNavigation,
    GapNavigation,
    PackagePlan,
    MixPeak,
    WaveProjection,
    ThroughEdits,
    Captions,
    Create,
    Mutation,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ProjectAction {
    pub generation: u64,
    pub phase: Phase,
}
#[derive(Clone)]
struct View {
    project: String,
    revision: Option<String>,
    bin: Option<String>,
    bin_query: Option<String>,
    asset_filter: Option<asset_query::Filter>,
    asset_sort: asset_query::Sort,
    asset_preset: Option<nw_domain::projects::EntityId>,
    filter_all_bins: bool,
    sequence: Option<String>,
    track: Option<String>,
    clip: Option<String>,
    range: TimeRange,
    show_lanes: bool,
}
impl View {
    fn new(project: String) -> Self {
        Self {
            project,
            revision: None,
            bin: None,
            bin_query: None,
            asset_filter: None,
            asset_sort: asset_query::Sort::default(),
            asset_preset: None,
            filter_all_bins: false,
            sequence: None,
            track: None,
            clip: None,
            range: TimeRange {
                start: Rational::ZERO,
                end: Rational::new(8, 1).expect("Constant rational"),
            },
            show_lanes: false,
        }
    }
    fn has_asset_view_options(&self) -> bool {
        self.asset_filter.is_some()
            || self.asset_sort != asset_query::Sort::default()
            || self.asset_preset.is_some()
    }
    fn clear_asset_view_options(&mut self) {
        self.asset_filter = None;
        self.asset_sort = asset_query::Sort::default();
        self.asset_preset = None;
        self.filter_all_bins = false;
    }
    fn bin_page_request(&self) -> (&'static str, Value) {
        if let Some(preset) = &self.asset_preset {
            return (
                asset_query::COMMAND,
                json!({"bin_id":self.bin,"preset_id":preset,"limit":PAGE}),
            );
        }
        if self.has_asset_view_options() {
            return (
                asset_query::COMMAND,
                json!({"bin_id":if self.filter_all_bins { None } else { self.bin.as_deref() },
                    "filter":self.asset_filter,"sort":self.asset_sort,"limit":PAGE}),
            );
        }
        let mut params = json!({"projection":"bin_page","bin_id":self.bin,"limit":PAGE});
        if let Some(query) = &self.bin_query {
            params["query"] = json!(query);
        }
        ("projects.inspect", params)
    }
}
#[derive(Clone)]
enum Navigation {
    Catalog,
    Open(Box<View>),
    Cleanup,
}
#[derive(Clone)]
struct GroupKey {
    generation: u64,
    project: String,
    revision: String,
    snapshot: String,
    first_seen: Instant,
}
#[derive(Clone)]
struct Page<T> {
    items: Vec<T>,
    next: Option<String>,
    total: usize,
    accuracy: String,
}
impl<T> Page<T> {
    fn empty() -> Self {
        Self {
            items: Vec::new(),
            next: None,
            total: 0,
            accuracy: "exact".into(),
        }
    }
    fn parse(page: SnapshotPage<T>) -> Result<Self, String> {
        if page.items.len() > PAGE
            || page
                .next_cursor
                .as_ref()
                .is_some_and(|cursor| cursor.len() > 2048)
            || !["exact", "lower_bound"].contains(&page.count_accuracy.as_str())
        {
            return Err(
                "Projection page exceeds its count, cursor or count-accuracy contract".into(),
            );
        }
        Ok(Self {
            items: page.items,
            next: page.next_cursor,
            total: page.total_count,
            accuracy: page.count_accuracy,
        })
    }
}
#[derive(Clone)]
struct Group {
    key: GroupKey,
    view: View,
    summary: Value,
    bins: Page<ProjectItemSummary>,
    sequence: Option<Sequence>,
    tracks: Page<TrackSummary>,
    track: Option<Track>,
    viewport: Page<ClipSummary>,
    clip: Option<Clip>,
    clip_neighbors: Option<ClipNeighbors>,
    clip_trim_grids: Vec<Rational>,
    clip_trim_unavailable: bool,
    clip_name: Option<String>,
    clip_enabled: bool,
    clip_label: Option<nw_domain::projects::asset_labels::LabelId>,
    clip_gain_centidb: i16,
    picture_effects: Vec<ClipEffect>,
    source: Option<Value>,
    bytes: usize,
    page_bytes: [usize; 3],
}
struct Staging {
    view: View,
    group: Option<Group>,
    phase: Phase,
}
struct Handle {
    id: String,
    project: String,
    first_seen: Instant,
    bindings: BTreeSet<String>,
}
// Only identities captured from a real viewport are retained; no page payloads or
// inferred group members. The owner expands topology when admitting the edit.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ClipSelection {
    project: String,
    sequence: String,
    revision: String,
    seeds: BTreeSet<String>,
}
impl ClipSelection {
    fn matches(&self, group: &Group) -> bool {
        self.project == group.key.project
            && Some(self.sequence.as_str()) == group.view.sequence.as_deref()
            && self.revision == group.key.revision
    }
}
#[cfg(not(target_arch = "wasm32"))]
struct NativePictureView {
    mailbox: crate::NativePictureMailbox,
    requested_time: Option<Rational>,
    dimensions: (usize, usize),
    picture: Option<(Rational, egui::TextureHandle)>,
    active: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for NativePictureView {
    fn drop(&mut self) {
        self.mailbox.cancel();
    }
}

impl ProjectsUi {
    pub(super) fn is_project_open(&self) -> bool {
        self.group.is_some()
    }

    pub(super) fn active_project_name(&self) -> Option<&str> {
        self.group.as_ref().and_then(|g| g.summary["name"].as_str())
    }

    pub(super) fn open_shortcuts_window(&mut self) {
        self.shortcuts.set_open(true);
    }
}

#[derive(Default)]
pub(super) struct ProjectsUi {
    pub(super) active: bool,
    viewport_session: viewport::LiveViewport,
    generation: u64,
    catalog: Vec<ProjectSummary>,
    navigation: Option<Navigation>,
    staging: Option<Staging>,
    group: Option<Arc<Group>>,
    restoration: Option<(u64, View)>,
    stale: bool,
    pub(super) terminal_failure: bool,
    handles: Vec<Handle>,
    forms: Forms,
    bin_query_input: String,
    asset_filter_draft: asset_search::Draft,
    asset_presets: asset_presets::Draft,
    assets: Vec<AssetSummary>,
    assets_cursor: Option<String>,
    assets_snapshot: Option<String>,
    asset: Option<Arc<Asset>>,
    stream: Option<u32>,
    sequence_form: bool,
    focus_sequence: bool,
    source_form: bool,
    acceptance: Option<String>,
    focus_catalog: bool,
    clip_selection: Option<ClipSelection>,
    clipboard: Option<nw_domain::projects::clipboard::Capture>,
    clipboard_picture_effects: Vec<clipboard::PictureChoice>,
    armed_source: Option<lanes::ArmedSource>,
    source_patch: source_patch::Draft,
    import_place: import_place::Draft,
    timeline_key_scope: bool,
    pub(super) shortcuts: shortcuts::ProjectShortcuts,
    preview_frame: Option<(Rational, egui::TextureHandle)>,
    program_generation: u64,
    frame_export: frame_export::FrameExport,
    gif_export: gif_export::GifExport,
    scope_generation: u32,
    scope_image: Option<signal_scopes::ScopeImage>,
    scope_statistics: Option<nw_domain::scopes::StatisticsResult>,
    #[cfg(not(target_arch = "wasm32"))]
    native_picture: Option<NativePictureView>,
    pub(super) program_save: crate::preview_save::PreviewSave,
    edl: Option<nw_domain::interchange::EdlExport>,
    track_documents: BTreeMap<TrackExchange, TrackDocument>,
    export_mode: TimelineExportMode,
    export_review: Option<ReviewedMediaPlan>,
    package_preview: Option<nw_domain::projects::package_plan::Preview>,
    mix_peak: mix_peak::Draft,
    marker_page: Option<Page<MarkerSummary>>,
    marker_page_snapshot: Option<String>,
    subsequence: subsequence::Draft,
    marker_csv: marker_csv::Draft,
    marker_edit: Option<nw_domain::projects::EntityId>,
    wave_projection: Option<nw_domain::projects::wave_projection::Projection>,
    through_edits: Option<nw_domain::projects::through_edits::Matches>,
    matched_source: Option<frame_match::Pending>,
    marked_through_edits: BTreeSet<nw_domain::projects::EntityId>,
    effect_draft: Option<widgets::effects::EffectDraft>,
    scene_edit: scenes::State,
    note: Option<notes::Draft>,
    captions: Option<captions::Draft>,
    asset_log: Option<asset_log::Draft>,
    source_timecode: Option<source_timecode::Editor>,
    source_availability: source_availability::Draft,
    relink: relink::Draft,
}
impl ProjectsUi {
    fn clear_marker_edit(&mut self) {
        if self.marker_edit.take().is_some() {
            self.forms.marker_name.clear();
            self.forms.marker_comment.clear();
            self.forms.marker_kind = nw_domain::projects::MarkerKind::default();
            self.forms.marker_at = forms::ExactForm::new("0", "1");
            self.forms.marker_length = forms::ExactForm::new("0", "1");
            self.forms.marker_color = "blue".into();
        }
    }
    fn restored_view(&self, group: &Group) -> View {
        self.restoration
            .as_ref()
            // This is only a selection hint: the caller supplies a fresh explicit
            // Refresh or accepted revision, and every entity is read again.
            .filter(|(_, view)| view.project == group.key.project)
            .map_or(&group.view, |(_, view)| view)
            .clone()
    }
    fn advance(&mut self) -> Result<u64, String> {
        self.preview_frame = None;
        self.frame_export = frame_export::FrameExport::default();
        self.gif_export = gif_export::GifExport::default();
        self.scope_image = None;
        self.scope_statistics = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.native_picture = None;
        }
        self.edl = None;
        self.forms.edl_document.clear();
        self.forms.edl_reels.clear();
        self.track_documents.clear();
        self.forms.track_imports.clear();
        self.export_review = None;
        self.package_preview = None;
        self.armed_source = None;
        self.source_patch = source_patch::Draft::default();
        self.import_place = import_place::Draft::default();
        self.marker_page = None;
        self.marker_page_snapshot = None;
        self.subsequence = subsequence::Draft::default();
        self.marker_csv = marker_csv::Draft::default();
        self.clear_marker_edit();
        self.wave_projection = None;
        self.relink = relink::Draft::default();
        self.through_edits = None;
        self.matched_source = None;
        self.marked_through_edits.clear();
        self.captions = None;
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or("Project workflow identity exhausted; reopen the application")?;
        Ok(self.generation)
    }
    fn remember_ticket(&mut self, id: &str, project: &str) -> Result<(), String> {
        if id.is_empty() || id.len() > 128 {
            return Err("Invalid captured ticket identity".into());
        }
        // A response already in flight may arrive after local metadata expiry.
        // The retained group key prevents that old response from renewing its lease.
        for group in [
            self.group.as_deref(),
            self.staging.as_ref().and_then(|stage| stage.group.as_ref()),
        ]
        .into_iter()
        .flatten()
        {
            if group.key.snapshot == id && group.key.first_seen.elapsed() >= Duration::from_secs(30)
            {
                return Err(
                    "Captured response arrived after local expiry; explicitly Refresh".into(),
                );
            }
        }
        if let Some(handle) = self.handles.iter().find(|handle| handle.id == id) {
            return if handle.project == project {
                Ok(())
            } else {
                Err("Captured ticket changed project identity".into())
            };
        }
        if self.handles.len() >= TRACKED_HANDLES {
            return Err("Four project handles await retirement or expiry; return to the catalog before opening another project".into());
        }
        self.handles.push(Handle {
            id: id.into(),
            project: project.into(),
            first_seen: Instant::now(),
            bindings: BTreeSet::new(),
        });
        Ok(())
    }
    fn prune_handles(&mut self) {
        // Response receipt is an upper bound on server creation time. Waiting a full
        // lease from first observation is conservative; reuse never extends it.
        self.handles
            .retain(|handle| handle.first_seen.elapsed() < Duration::from_secs(30));
        if self.group.as_ref().is_some_and(|group| {
            !self
                .handles
                .iter()
                .any(|handle| handle.id == group.key.snapshot)
        }) {
            self.stale = true;
        }
    }
    fn bind(&mut self, snapshot: &str, command: &str, params: &Value) -> Result<(), String> {
        let mut normalized = params.clone();
        if let Some(fields) = normalized.as_object_mut() {
            for key in ["revision", "cursor", "replace_snapshot"] {
                fields.remove(key);
            }
        }
        let binding = json!({"command":command,"params":normalized}).to_string();
        if binding.len() > 8192 {
            return Err("Projection query exceeds its bounded binding".into());
        }
        let handle = self
            .handles
            .iter_mut()
            .find(|handle| handle.id == snapshot)
            .ok_or("Captured view expired; explicitly Refresh")?;
        if handle.first_seen.elapsed() >= Duration::from_secs(30) {
            return Err("Captured view expired locally; explicitly Refresh".into());
        }
        if !handle.bindings.contains(&binding) && handle.bindings.len() >= BINDINGS {
            return Err("This captured view has eight query bindings; explicitly Refresh before another projection".into());
        }
        handle.bindings.insert(binding);
        Ok(())
    }
}
fn text(value: &Value, field: &str, maximum: usize) -> Result<String, String> {
    value[field]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= maximum)
        .map(str::to_owned)
        .ok_or_else(|| format!("Missing or invalid {field}"))
}
fn identifier(value: &Value, field: &str) -> Result<String, String> {
    let id = text(value, field, 36)?;
    nw_domain::projects::validate_id(&id).map_err(|error| error.message)?;
    Ok(id)
}
fn result_bytes(value: &Value) -> Result<usize, String> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| error.to_string())?
        .len();
    if bytes > 256 * 1024 {
        return Err("Owner projection exceeds its response bound".into());
    }
    Ok(bytes)
}
fn verify(group: &Group, request: &Request, result: &Value) -> Result<(), String> {
    verify_snapshot(group, request, result, &group.key.snapshot)
}
fn verify_snapshot(
    group: &Group,
    request: &Request,
    result: &Value,
    snapshot: &str,
) -> Result<(), String> {
    let expected_projection = if request.command.id == asset_query::COMMAND {
        json!(asset_query::PROJECTION)
    } else {
        request.params["projection"].clone()
    };
    if request.project.as_ref().map(|project| project.id.as_str())
        != Some(group.key.project.as_str())
        || request.params["revision"] != group.key.revision
        || result["project_revision"] != group.key.revision
        || result["snapshot_id"] != snapshot
        || result["projection"] != expected_projection
        || result["schema_version"] != 1
    {
        return Err("Project, revision, ticket or projection changed during the captured load; explicitly Refresh".into());
    }
    Ok(())
}
