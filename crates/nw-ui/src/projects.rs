//! Shared project presentation and bounded immutable projection controller.
mod asset_labels;
mod asset_log;
mod asset_presets;
mod asset_search;
mod bin_rename;
mod captions;
mod clip_selection;
mod clipboard;
mod export;
mod forms;
mod frame_export;
mod gif_export;
mod import_place;
mod lanes;
mod marker_csv;
mod notes;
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
#[cfg(test)]
pub(super) mod tests;
mod through_edits;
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
        views::{ClipSummary, MarkerSummary, ProjectItemSummary, ProjectSummary, TrackSummary},
    },
    time::{Rational, TimeRange},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};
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

struct TrackDocument {
    document: String,
    sources: Vec<nw_domain::interchange::OtioSource>,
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
    SourceTimecode,
    SourceAvailability,
    CopyClips,
    RelinkReview,
    ScopeImage,
    ScopeStatistics,
    #[cfg(target_arch = "wasm32")]
    ProgramSegment,
    EdlExport,
    TrackExport(TrackExchange),
    ExportReview,
    ExportSubmit,
    Markers,
    MarkerCsv,
    PackagePlan,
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
    clip_enabled: bool,
    clip_label: Option<nw_domain::projects::asset_labels::LabelId>,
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
    picture: Option<(Rational, egui::TextureHandle)>,
    active: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for NativePictureView {
    fn drop(&mut self) {
        self.mailbox.cancel();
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
    armed_source: Option<lanes::ArmedSource>,
    source_patch: source_patch::Draft,
    import_place: import_place::Draft,
    timeline_key_scope: bool,
    pub(super) shortcuts: shortcuts::ProjectShortcuts,
    preview_frame: Option<(Rational, egui::TextureHandle)>,
    frame_export: frame_export::FrameExport,
    gif_export: gif_export::GifExport,
    scope_generation: u32,
    scope_image: Option<signal_scopes::ScopeImage>,
    scope_statistics: Option<nw_domain::scopes::StatisticsResult>,
    #[cfg(not(target_arch = "wasm32"))]
    native_picture: Option<NativePictureView>,
    pub(super) program_save: program_save::ProgramSave,
    edl: Option<nw_domain::interchange::EdlExport>,
    track_documents: BTreeMap<TrackExchange, TrackDocument>,
    export_mode: TimelineExportMode,
    export_review: Option<ReviewedMediaPlan>,
    package_preview: Option<nw_domain::projects::package_plan::Preview>,
    marker_page: Option<Page<MarkerSummary>>,
    marker_csv: marker_csv::Draft,
    marker_edit: Option<nw_domain::projects::EntityId>,
    wave_projection: Option<nw_domain::projects::wave_projection::Projection>,
    through_edits: Option<nw_domain::projects::through_edits::Matches>,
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
        self.marker_csv = marker_csv::Draft::default();
        self.clear_marker_edit();
        self.wave_projection = None;
        self.relink = relink::Draft::default();
        self.through_edits = None;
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
    let expected_projection = if request.command.id == asset_query::COMMAND {
        json!(asset_query::PROJECTION)
    } else {
        request.params["projection"].clone()
    };
    if request.project.as_ref().map(|project| project.id.as_str())
        != Some(group.key.project.as_str())
        || request.params["revision"] != group.key.revision
        || result["project_revision"] != group.key.revision
        || result["snapshot_id"] != group.key.snapshot
        || result["projection"] != expected_projection
        || result["schema_version"] != 1
    {
        return Err("Project, revision, ticket or projection changed during the captured load; explicitly Refresh".into());
    }
    Ok(())
}
impl WizApp {
    pub(super) fn schedule_projects(&mut self, ctx: &egui::Context) {
        let was_stale = self.projects.stale;
        self.projects.prune_handles();
        if self.projects.active && !was_stale && self.projects.stale && self.request_idle() {
            self.status="Captured project view expired locally. Explicitly Refresh; accepted jobs continue running.".into();
        }
        if self.projects.active && !self.projects.handles.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
    pub(super) fn leave_projects(&mut self, ctx: &egui::Context) {
        self.project_navigate(Navigation::Cleanup, ctx);
    }
    fn project_action(&self, phase: Phase) -> Action {
        Action::Project(ProjectAction {
            generation: self.projects.generation,
            phase,
        })
    }
    pub(super) fn enter_projects(&mut self, ctx: &egui::Context) {
        if !self.workspace_switch_allowed() {
            return;
        }
        self.projects.active = true;
        self.project_navigate(Navigation::Catalog, ctx);
    }
    fn project_navigate(&mut self, target: Navigation, ctx: &egui::Context) {
        if !self.request_idle() {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        self.client.close_browser_playback();
        if matches!(&target, Navigation::Catalog | Navigation::Cleanup) {
            self.stop_live_viewport();
        }
        self.projects.prune_handles();
        let retain_seeds = match (&target, &self.projects.clip_selection) {
            (Navigation::Open(view), Some(selection)) => {
                selection.project == view.project
                    && Some(selection.sequence.as_str()) == view.sequence.as_deref()
                    && Some(selection.revision.as_str()) == view.revision.as_deref()
            }
            _ => false,
        };
        if !retain_seeds {
            self.projects.clip_selection = None;
        }
        if matches!(target, Navigation::Cleanup) && self.projects.terminal_failure {
            self.projects.active = false;
            self.projects.navigation = None;
            self.projects.staging = None;
            self.status = "Cleanup. Project retirement remains unconfirmed until acknowledgement or local tracking expiry.".into();
            return;
        }
        if matches!(target, Navigation::Open(_)) && self.projects.handles.len() >= TRACKED_HANDLES {
            self.error = Some("Four project handles await retirement or expiry. Return to the catalog to retire them before opening another project.".into());
            return;
        }
        if let Err(error) = self.projects.advance() {
            self.error = Some(error);
            return;
        }
        self.projects.bin_query_input = match &target {
            Navigation::Open(view) => view.bin_query.clone().unwrap_or_default(),
            _ => String::new(),
        };
        self.projects.forms.bin_rename.clear();
        self.projects.asset_filter_draft = match &target {
            Navigation::Open(view) => asset_search::Draft::for_view(view),
            _ => asset_search::Draft::default(),
        };
        if matches!(target, Navigation::Catalog | Navigation::Cleanup) {
            self.projects.sequence_form = false;
            self.projects.source_form = false;
            self.projects.timeline_key_scope = false;
        }
        self.projects.stale = self.projects.group.is_some();
        self.projects.terminal_failure = false;
        self.projects.staging = None;
        self.projects.navigation = Some(target);
        self.project_catalog_request(ctx);
    }
    fn project_catalog_request(&mut self, ctx: &egui::Context) {
        let replacement = self
            .projects
            .handles
            .first()
            .map(|handle| handle.id.clone());
        self.status = if replacement.is_some() {
            "Retiring the previous captured project view…"
        } else {
            "Loading readable projects…"
        }
        .into();
        self.query(
            "projects.list",
            json!({"limit":64,"replace_snapshot":replacement}),
            self.project_action(Phase::Catalog),
            ctx,
        );
    }
    fn project_refresh(&mut self, ctx: &egui::Context) {
        if let Some(group) = self.projects.group.clone() {
            let mut view = self.projects.restored_view(&group);
            view.revision = None;
            self.project_navigate(Navigation::Open(Box::new(view)), ctx);
        } else {
            self.project_navigate(Navigation::Catalog, ctx);
        }
    }
    fn project_reselect(&mut self, mut view: View, ctx: &egui::Context) {
        if !self.request_idle() {
            return;
        }
        self.projects.restoration = None;
        if let Some(group) = &self.projects.group {
            view.revision = Some(group.key.revision.clone());
        }
        self.project_navigate(Navigation::Open(Box::new(view)), ctx);
    }
    fn project_search_bin(&mut self, query: Option<String>, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        if let Some(query) = query.as_deref()
            && let Err(error) = nw_domain::projects::label(query)
        {
            self.error = Some(error.message);
            return;
        }
        let mut view = self
            .projects
            .group
            .as_ref()
            .expect("Ready group")
            .view
            .clone();
        if view.bin_query != query || view.has_asset_view_options() {
            view.bin_query = query;
            view.clear_asset_view_options();
            self.project_reselect(view, ctx);
        } else if query.is_none() {
            self.projects.bin_query_input.clear();
        }
    }
    fn project_ready(&self) -> bool {
        self.projects.active
            && self.request_idle()
            && self.projects.navigation.is_none()
            && self.projects.staging.is_none()
            && !self.projects.stale
            && self.projects.group.is_some()
    }
    pub(super) fn stop_project_playback(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.projects.native_picture = None;
        }
        #[cfg(target_arch = "wasm32")]
        self.client.close_browser_playback();
    }
    pub(super) fn project_monitor_asset(&self) -> Option<&Asset> {
        if self.projects.source_form && self.projects.forms.registered {
            self.projects.asset.as_deref()
        } else {
            None
        }
    }
    pub(super) fn refresh_project_catalog_if_open(&mut self, ctx: &egui::Context) {
        if self.projects.active && self.projects.group.is_none() {
            self.project_navigate(Navigation::Catalog, ctx);
        }
    }
    pub(super) fn mark_project_command_stale(&mut self, project_id: &str) {
        if self
            .projects
            .group
            .as_ref()
            .is_some_and(|group| group.key.project == project_id)
        {
            self.projects.stale = true;
            self.projects.preview_frame = None;
            self.projects.export_review = None;
            self.projects.armed_source = None;
            self.stop_project_playback();
        }
    }
    fn mutate_project(&mut self, command: &str, params: Value, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let reference = ProjectRef {
            id: group.key.project.clone(),
            expected_revision: Some(group.key.revision.clone()),
        };
        let action = self.project_action(Phase::Mutation);
        if self.mutate_with_project(command, params, Some(reference), action, ctx) {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.projects.native_picture = None;
            }
            #[cfg(target_arch = "wasm32")]
            self.client.close_browser_playback();
            self.projects.stale = true;
        }
    }
    fn create_project(&mut self, ctx: &egui::Context) {
        if !self.projects.active
            || !self.request_idle()
            || self.projects.navigation.is_some()
            || self.projects.staging.is_some()
        {
            return;
        }
        if let Err(error) = nw_domain::projects::label(&self.projects.forms.project_name) {
            self.error = Some(error.message);
            return;
        }
        self.mutate_with_project(
            "projects.create",
            json!({"name":self.projects.forms.project_name}),
            None,
            self.project_action(Phase::Create),
            ctx,
        );
    }
    pub(super) fn recover_project_selection(
        &mut self,
        action: ProjectAction,
        request: &Request,
        error: &nw_domain::DomainError,
        ctx: &egui::Context,
    ) -> Result<bool, String> {
        // Only a correlated canonical entity absence can start this one-read recovery.
        // Transport, malformed replies, policy/expiry errors and failed revalidation
        // continue through the normal terminal/unknown-outcome paths.
        if error.code != "OBJECT_NOT_FOUND"
            || action.generation != self.projects.generation
            || !matches!(action.phase, Phase::Sequence | Phase::Track | Phase::Clip)
        {
            return Ok(false);
        }
        let Some(stage) = self.projects.staging.as_mut() else {
            return Ok(false);
        };
        let Some(group) = stage.group.as_mut() else {
            return Ok(false);
        };
        let (command, field, selected) = match action.phase {
            Phase::Sequence => ("sequences.inspect", "sequence_id", &group.view.sequence),
            Phase::Track => ("projects.inspect", "entity_id", &group.view.track),
            Phase::Clip => ("projects.inspect", "entity_id", &group.view.clip),
            _ => return Ok(false),
        };
        if stage.phase != action.phase
            || group.key.generation != action.generation
            || request
                .project
                .as_ref()
                .map(|reference| reference.id.as_str())
                != Some(group.key.project.as_str())
            || request.command.id != command
            || selected.is_none()
            || request.params
                != json!({"projection":"entity",(field):selected,"limit":PAGE,"revision":group.key.revision})
        {
            return Ok(false);
        }
        let restoration = group.view.clone();
        if action.phase == Phase::Sequence {
            group.view.sequence = None;
            group.sequence = None;
            group.tracks = Page::empty();
            group.page_bytes[1] = 0;
        }
        if matches!(action.phase, Phase::Sequence | Phase::Track) {
            group.view.track = None;
            group.track = None;
            group.viewport = Page::empty();
            group.page_bytes[2] = 0;
        }
        group.view.clip = None;
        group.clip = None;
        group.clip_label = None;
        group.source = None;
        // Cleared payloads leave a conservative byte upper bound. The only new
        // read must equal the retained summary, so it adds no cached payload.
        self.projects.restoration = Some((action.generation, restoration));
        self.project_query(
            Phase::RevalidateSelection,
            "projects.inspect",
            json!({"projection":"summary","limit":PAGE}),
            ctx,
        )?;
        self.status = "Selected entity is unavailable. Rechecking captured project history…".into();
        Ok(true)
    }
    pub(super) fn project_request_failed(&mut self, action: Action) {
        #[cfg(target_arch = "wasm32")]
        if matches!(
            action,
            Action::Project(ProjectAction {
                phase: Phase::ProgramSegment,
                ..
            })
        ) {
            return;
        }
        if matches!(
            action,
            Action::Project(ProjectAction {
                phase: Phase::PreviewFrame
                    | Phase::FrameExport
                    | Phase::GifExport
                    | Phase::ScopeImage
                    | Phase::ScopeStatistics
                    | Phase::EdlExport
                    | Phase::TrackExport(_)
                    | Phase::PackagePlan
                    | Phase::SourceMark(_)
                    | Phase::ReverseMatch
                    | Phase::SourceTimecode
                    | Phase::SourceAvailability
                    | Phase::ExportReview
                    | Phase::ExportSubmit
                    | Phase::Markers
                    | Phase::MarkerCsv
                    | Phase::WaveProjection
                    | Phase::ThroughEdits
                    | Phase::Captions,
                ..
            })
        ) {
            return;
        }
        if matches!(action, Action::Project(_))
            || (matches!(action, Action::Scope)
                && self
                    .deferred
                    .as_ref()
                    .is_some_and(|intent| matches!(intent.action, Action::Project(_))))
        {
            self.projects.stale = true;
            self.projects.terminal_failure = true;
            self.projects.staging = None;
            self.projects.navigation = None;
            self.status = "Project view is stale. Explicitly Refresh and review before resubmitting; Return to Cleanup remains available. Retirement is unconfirmed.".into();
        }
    }
    fn project_query(
        &mut self,
        phase: Phase,
        command: &str,
        mut params: Value,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let stage = self
            .projects
            .staging
            .as_ref()
            .ok_or("No staged project load")?;
        let project = stage.view.project.clone();
        if let Some(group) = &stage.group {
            params["revision"] = json!(group.key.revision);
            let snapshot = group.key.snapshot.clone();
            self.projects.bind(&snapshot, command, &params)?;
        } else if let Some(revision) = &stage.view.revision {
            params["revision"] = json!(revision);
        }
        self.projects
            .staging
            .as_mut()
            .expect("Staging retained")
            .phase = phase;
        self.query_with_project(
            command,
            params,
            Some(ProjectRef {
                id: project,
                expected_revision: None,
            }),
            self.project_action(phase),
            ctx,
        );
        Ok(())
    }
    fn publish_project(&mut self) -> Result<(), String> {
        let stage = self
            .projects
            .staging
            .take()
            .ok_or("No staged project load")?;
        let group = stage.group.ok_or("No captured project summary")?;
        if group.key.generation != self.projects.generation {
            return Err("Project workflow changed before publication".into());
        }
        self.projects.prune_handles();
        if !self
            .projects
            .handles
            .iter()
            .any(|handle| handle.id == group.key.snapshot)
        {
            return Err("Captured view expired before publication; explicitly Refresh".into());
        }
        let unavailable = self
            .projects
            .restoration
            .as_ref()
            .is_some_and(|(generation, view)| {
                *generation == group.key.generation
                    && view.project == group.key.project
                    && view.revision.as_deref() == Some(group.key.revision.as_str())
            });
        if !unavailable {
            self.projects.restoration = None;
        }
        if self
            .projects
            .clip_selection
            .as_ref()
            .is_some_and(|selection| !selection.matches(&group))
        {
            self.projects.clip_selection = None;
        }
        self.projects.group = Some(Arc::new(group));
        self.projects.stale = false;
        self.projects.terminal_failure = false;
        self.status = if unavailable {
            "Selected entity is unavailable in this captured view. History is ready; explicit Refresh or history actions can recheck the same selection."
        } else {
            "Captured project view ready. Changes are applied only after the owner's projected result."
        }.into();
        Ok(())
    }
    pub(super) fn receive_project(
        &mut self,
        action: ProjectAction,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if action.generation != self.projects.generation {
            return Err("Stale project workflow response ignored".into());
        }
        if matches!(
            action.phase,
            Phase::Summary
                | Phase::RevalidateSelection
                | Phase::Bin
                | Phase::Sequence
                | Phase::Tracks
                | Phase::Track
                | Phase::Viewport
                | Phase::Markers
                | Phase::Clip
                | Phase::Source
                | Phase::NextBin
                | Phase::NextTracks
                | Phase::NextViewport
        ) {
            let project = &request
                .project
                .as_ref()
                .ok_or("Projection request has no captured project")?
                .id;
            // A non-cursor query at the still-current revision may legally allocate
            // a new ticket after expiry/policy changes. Reject mixed panes below,
            // but retain that acknowledged handle for explicit retirement too.
            self.projects
                .remember_ticket(&text(&result, "snapshot_id", 128)?, project)?;
        }
        let bytes = result_bytes(&result)?;
        match action.phase {
            Phase::Catalog => {
                let page: SnapshotPage<ProjectSummary> =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if page.schema_version != 1
                    || page.projection != "projects.summary.v1"
                    || page.project_revision.is_some()
                    || page.items.len() > 64
                    || page.total_count != page.items.len()
                    || page.count_accuracy != "exact"
                    || page.next_cursor.is_some()
                {
                    return Err("Catalog is not a complete bounded header projection".into());
                }
                if let Some(id) = request.params["replace_snapshot"].as_str() {
                    self.projects.handles.retain(|handle| handle.id != id);
                }
                self.projects.catalog = page.items;
                if !self.projects.handles.is_empty() {
                    self.project_catalog_request(ctx);
                    return Ok(());
                }
                let target = self
                    .projects
                    .navigation
                    .take()
                    .ok_or("Catalog navigation target is missing")?;
                match target {
                    Navigation::Cleanup => {
                        self.projects.restoration = None;
                        self.projects.active = false;
                        self.projects.group = None;
                        self.status="Cleanup. Previous captured project handles were acknowledged by the catalog.".into();
                    }
                    Navigation::Catalog => {
                        self.projects.restoration = None;
                        self.projects.group = None;
                        self.projects.stale = false;
                        self.projects.focus_catalog = true;
                        self.status = "Readable projects loaded.".into();
                    }
                    Navigation::Open(view) => {
                        if !self
                            .projects
                            .catalog
                            .iter()
                            .any(|item| item.id.as_str() == view.project)
                        {
                            return Err(
                                "The selected project is no longer in the readable catalog".into(),
                            );
                        }
                        self.projects.staging = Some(Staging {
                            view: *view,
                            group: None,
                            phase: Phase::Summary,
                        });
                        self.project_query(
                            Phase::Summary,
                            "projects.inspect",
                            json!({"projection":"summary","limit":PAGE}),
                            ctx,
                        )?;
                    }
                }
                return Ok(());
            }
            Phase::Create | Phase::Mutation => {
                let project = identifier(&result, "project_id")?;
                let revision = text(&result, "revision", 20)?;
                Revision::parse(&revision).map_err(|error| error.message)?;
                if request
                    .project
                    .as_ref()
                    .is_some_and(|reference| reference.id != project)
                {
                    return Err("Accepted project identity differs from the captured intent".into());
                }
                let receipt = receipt
                    .filter(|id| !id.is_empty() && id.len() <= 128)
                    .ok_or("Accepted project mutation has no bounded receipt")?;
                let acceptance = if request.command.id == nw_domain::projects::BIN_UPDATE {
                    let name = bin_rename::accepted_name(request, &result)?;
                    format!("Bin name {name} · revision {revision} · receipt {receipt}")
                } else {
                    format!("Accepted revision {revision} · receipt {receipt}")
                };
                self.projects.acceptance = Some(acceptance);
                let mut view = if action.phase == Phase::Create {
                    View::new(project.clone())
                } else {
                    self.projects
                        .group
                        .as_ref()
                        .map(|group| {
                            if matches!(
                                request.command.id.as_str(),
                                "history.undo" | "history.redo"
                            ) {
                                self.projects.restored_view(group)
                            } else {
                                group.view.clone()
                            }
                        })
                        .unwrap_or_else(|| View::new(project.clone()))
                };
                view.project = project;
                view.revision = Some(revision);
                if let Some(sequence) = result["created"]["sequence_id"].as_str() {
                    nw_domain::projects::validate_id(sequence).map_err(|e| e.message)?;
                    view.sequence = Some(sequence.into());
                    view.track = None;
                    view.clip = None;
                }
                // Topology results list expanded members, which may be on a
                // different track. Keep primary inspection separate from seeds.
                if !matches!(request.command.id.as_str(), "clips.link" | "clips.unlink")
                    && let Some(clip) = result["created"]["clip_ids"]
                        .as_array()
                        .and_then(|items| items.first())
                        .and_then(Value::as_str)
                {
                    nw_domain::projects::validate_id(clip).map_err(|e| e.message)?;
                    view.clip = Some(clip.into());
                }
                if request.command.id == "clips.remove"
                    && let Some(clip) = view.clip.as_deref()
                    && [&result["changed_ids"], &request.params["clip_ids"]]
                        .iter()
                        .filter_map(|ids| ids.as_array())
                        .flatten()
                        .any(|id| id.as_str() == Some(clip))
                {
                    view.clip = None;
                }
                if request.command.id == "sequences.create" {
                    self.projects.sequence_form = false;
                }
                if matches!(
                    request.command.id.as_str(),
                    "clips.place"
                        | nw_domain::scene_analysis::PLACE_COMMAND
                        | nw_domain::projects::import_place::COMMAND
                ) {
                    view.track = Some(identifier(&request.params, "track_id")?);
                    self.projects.source_form = false;
                }
                if request.command.id == "clips.place_patched" {
                    view.track = Some(identifier(&request.params["patches"][0], "track_id")?);
                    self.projects.source_form = false;
                }
                if request.command.id == nw_domain::projects::clipboard::DUPLICATE {
                    view.track = Some(identifier(&result["created"], "primary_track_id")?);
                }
                if request.command.id == "clips.move"
                    && request.params["target_track_id"].is_string()
                {
                    let clip = request.params["clip_ids"][0]
                        .as_str()
                        .ok_or("Accepted relocation has no primary clip")?;
                    nw_domain::projects::validate_id(clip).map_err(|error| error.message)?;
                    view.track = Some(identifier(&request.params, "target_track_id")?);
                    view.clip = Some(clip.into());
                }
                self.project_navigate(Navigation::Open(Box::new(view)), ctx);
                return Ok(());
            }
            Phase::CopyClips => return self.accept_project_clipboard(result, request, receipt),
            Phase::Assets => {
                let page: SnapshotPage<AssetSummary> =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if page.schema_version != 1
                    || page.projection != "assets.summary.v1"
                    || page.project_revision.is_some()
                    || page.items.len() > PAGE
                    || page.snapshot_id.is_empty()
                    || page.snapshot_id.len() > 128
                    || page
                        .next_cursor
                        .as_ref()
                        .is_some_and(|cursor| cursor.is_empty() || cursor.len() > 256)
                    || !["exact", "lower_bound"].contains(&page.count_accuracy.as_str())
                {
                    return Err("Invalid source inventory page".into());
                }
                self.projects.assets = page.items;
                self.projects.assets_cursor = page.next_cursor;
                self.projects.assets_snapshot = Some(page.snapshot_id);
                return Ok(());
            }
            Phase::Asset => {
                let asset: Asset =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if request.params["id"] != asset.id {
                    return Err("Inspected source identity changed".into());
                }
                self.projects.stream = asset
                    .probe
                    .streams
                    .iter()
                    .find(|stream| {
                        matches!(
                            stream.kind,
                            nw_domain::mux::StreamKind::Video | nw_domain::mux::StreamKind::Audio
                        ) && !stream.attached_picture()
                    })
                    .map(|stream| stream.index);
                self.projects.asset = Some(Arc::new(asset));
                return Ok(());
            }
            Phase::PreviewFrame => {
                let frame: nw_domain::preview::TimelineFrame =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed project for this preview")?;
                if frame.project_id.as_str() != group.key.project
                    || group.view.sequence.as_deref() != Some(frame.sequence_id.as_str())
                    || frame.revision.to_string() != group.key.revision
                    || request.params["at"] != json!(frame.at)
                    || frame.width != nw_domain::preview::WIDTH
                    || frame.height != nw_domain::preview::HEIGHT
                    || frame.rgba_base64.len() != nw_domain::preview::RGBA_BYTES.div_ceil(3) * 4
                {
                    return Err("Timeline preview differs from the displayed project, sequence or selected time".into());
                }
                let rgba = STANDARD
                    .decode(&frame.rgba_base64)
                    .map_err(|_| "Invalid frame pixel encoding")?;
                if rgba.len() != nw_domain::preview::RGBA_BYTES {
                    return Err("Invalid timeline preview pixel count".into());
                }
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &rgba);
                let texture = ctx.load_texture(
                    "timeline-preview-frame",
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.projects.preview_frame = Some((frame.at, texture));
                return Ok(());
            }
            Phase::RelinkReview => return self.accept_project_relink(result, request, receipt),
            Phase::ScopeImage => return self.accept_timeline_scope(request, result, ctx),
            Phase::FrameExport => return self.accept_project_frame_export(request, result),
            Phase::GifExport => return self.accept_project_gif_export(request, result),
            Phase::ScopeStatistics => return self.accept_signal_statistics(request, result),
            #[cfg(target_arch = "wasm32")]
            Phase::ProgramSegment => {
                use nw_domain::preview::{ProgramSegment, ProgramSegmentInput};
                let expected: ProgramSegmentInput = serde_json::from_value(request.params.clone())
                    .map_err(|error| error.to_string())?;
                let segment: ProgramSegment =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed project for playback")?;
                if segment.selection != expected
                    || segment.project_id.as_str() != group.key.project
                    || group.view.sequence.as_deref()
                        != Some(segment.selection.sequence_id.as_str())
                    || segment.selection.revision.to_string() != group.key.revision
                    || self.projects.forms.preview_at.value().ok() != Some(expected.range.start)
                {
                    return Err(
                        "Playback capture differs from the displayed project or timeline time"
                            .into(),
                    );
                }
                self.client
                    .open_browser_playback(segment.playback, "Timeline preview");
                return Ok(());
            }
            Phase::PackagePlan => return self.accept_collection_preview(result, request, receipt),
            Phase::EdlExport => {
                let edl: nw_domain::interchange::EdlExport =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed sequence for the EDL export")?;
                if edl.project_id.as_str() != group.key.project
                    || group.view.sequence.as_deref() != Some(edl.sequence_id.as_str())
                    || group.view.track.as_deref() != Some(edl.track_id.as_str())
                    || edl.revision.to_string() != group.key.revision
                    || edl.range != group.view.range
                    || nw_domain::projects::hash(edl.document.as_bytes()) != edl.document_sha256
                {
                    return Err(
                        "EDL differs from the displayed revision, track, range or accepted digest"
                            .into(),
                    );
                }
                self.projects.edl = Some(edl);
                return Ok(());
            }
            Phase::TrackExport(format) => {
                use nw_domain::interchange::{
                    BinaryTrackExport, MAX_BINARY_BYTES, OtioExport, decode_binary_document,
                };
                let (project, sequence, track, revision, range, digest, expected, document) =
                    if format.is_binary() {
                        let result: BinaryTrackExport =
                            serde_json::from_value(result).map_err(|error| error.to_string())?;
                        let raw = decode_binary_document(&result.document_base64, MAX_BINARY_BYTES)
                            .map_err(|error| error.message)?;
                        (
                            result.project_id,
                            result.sequence_id,
                            result.track_id,
                            result.revision,
                            result.range,
                            nw_domain::projects::hash(&raw),
                            result.document_sha256,
                            TrackDocument {
                                document: result.document_base64,
                                sources: result.sources,
                            },
                        )
                    } else {
                        let result: OtioExport =
                            serde_json::from_value(result).map_err(|error| error.to_string())?;
                        (
                            result.project_id,
                            result.sequence_id,
                            result.track_id,
                            result.revision,
                            result.range,
                            nw_domain::projects::hash(result.document.as_bytes()),
                            result.document_sha256,
                            TrackDocument {
                                document: result.document,
                                sources: result.sources,
                            },
                        )
                    };
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed sequence for the track export")?;
                if project.as_str() != group.key.project
                    || group.view.sequence.as_deref() != Some(sequence.as_str())
                    || group.view.track.as_deref() != Some(track.as_str())
                    || revision.to_string() != group.key.revision
                    || range != group.view.range
                    || digest != expected
                {
                    return Err(
                        "Track document differs from the displayed revision, track, range or accepted digest"
                            .into(),
                    );
                }
                self.projects.track_documents.insert(format, document);
                return Ok(());
            }
            Phase::ExportReview => return self.accept_timeline_export(result, request),
            Phase::SourceAvailability => {
                return self.accept_project_availability(result, request, receipt);
            }
            Phase::SourceTimecode => {
                return self.accept_project_source_timecode(result, request, receipt);
            }
            Phase::ReverseMatch => {
                return self.accept_project_reverse_match(result, request, receipt, ctx);
            }
            Phase::SourceMark(mark) => {
                return self.accept_project_source_mark(mark, result, request);
            }
            Phase::ExportSubmit => {
                let id = result["job_id"]
                    .as_str()
                    .ok_or("Accepted export job identity is missing")?;
                nw_domain::projects::validate_id(id).map_err(|error| error.message)?;
                self.projects.export_review = None;
                self.status = format!("Export queued: {id}");
                self.last_jobs = Instant::now() - Duration::from_secs(2);
                return Ok(());
            }
            Phase::MarkerCsv => return self.accept_project_marker_csv(request, result, receipt),
            Phase::Markers => {
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed sequence for markers")?;
                let page: SnapshotPage<MarkerSummary> =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if page.schema_version != 1
                    || page.projection != "marker_page"
                    || page.project_revision.as_deref() != Some(group.key.revision.as_str())
                    || group.view.sequence.as_deref() != request.params["sequence_id"].as_str()
                    || page.items.len() > 32
                {
                    return Err(
                        "Marker page does not match the displayed sequence and revision".into(),
                    );
                }
                self.projects.marker_page = Some(Page::parse(page)?);
                return Ok(());
            }
            Phase::ThroughEdits => {
                return self.accept_project_through_edits(result, request, receipt);
            }
            Phase::Captions => {
                return self.accept_project_captions(result, request, receipt);
            }
            Phase::WaveProjection => {
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed clip for WAVE cues")?;
                let projection: nw_domain::projects::wave_projection::Projection =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                let asset = group
                    .source
                    .as_ref()
                    .and_then(|value| value["asset_id"].as_str());
                if projection.project_id.as_str() != group.key.project
                    || group.view.sequence.as_deref() != Some(projection.sequence_id.as_str())
                    || group.view.clip.as_deref() != Some(projection.clip_id.as_str())
                    || request.params["clip_id"].as_str() != Some(projection.clip_id.as_str())
                    || projection.revision.to_string() != group.key.revision
                    || asset != Some(projection.asset_id.as_str())
                    || projection.sample_rate_hz == 0
                    || projection.cues.len() > 256
                {
                    return Err("WAVE cues differ from the displayed clip and revision".into());
                }
                self.projects.wave_projection = Some(projection);
                return Ok(());
            }
            _ => {}
        }
        if matches!(
            action.phase,
            Phase::NextBin | Phase::NextTracks | Phase::NextViewport
        ) {
            return self.receive_project_page(action.phase, result, request);
        }
        let stage = self
            .projects
            .staging
            .as_ref()
            .ok_or("No matching staged project load")?;
        if stage.phase != action.phase {
            return Err("Out-of-order project phase ignored".into());
        }
        if action.phase == Phase::Summary {
            let ticket = text(&result, "snapshot_id", 128)?;
            let project = stage.view.project.clone();
            // Track the first handle before validating later summary/detail fields.
            self.projects.remember_ticket(&ticket, &project)?;
            self.projects
                .bind(&ticket, &request.command.id, &request.params)?;
            let stage = self.projects.staging.as_ref().expect("Staging retained");
            let revision = text(&result, "project_revision", 20)?;
            Revision::parse(&revision).map_err(|error| error.message)?;
            if identifier(&result, "project_id")? != project
                || result["schema_version"] != 1
                || result["projection"] != "summary"
                || stage
                    .view
                    .revision
                    .as_ref()
                    .is_some_and(|expected| expected != &revision)
            {
                return Err("Captured summary identity/revision changed".into());
            }
            let root = identifier(&result, "root_bin_id")?;
            nw_domain::projects::label(&text(&result, "name", 128)?)
                .map_err(|error| error.message)?;
            let mut view = stage.view.clone();
            view.revision = Some(revision.clone());
            if view.bin.is_none() {
                view.bin = Some(root);
            }
            let (bin_command, bin_params) = view.bin_page_request();
            let first_seen = self
                .projects
                .handles
                .iter()
                .find(|handle| handle.id == ticket)
                .ok_or("Summary handle expired")?
                .first_seen;
            let group = Group {
                key: GroupKey {
                    generation: action.generation,
                    project,
                    revision,
                    snapshot: ticket,
                    first_seen,
                },
                view,
                summary: result,
                bins: Page::empty(),
                sequence: None,
                tracks: Page::empty(),
                track: None,
                viewport: Page::empty(),
                clip: None,
                clip_enabled: false,
                clip_label: None,
                picture_effects: Vec::new(),
                source: None,
                bytes,
                page_bytes: [0; 3],
            };
            self.projects
                .staging
                .as_mut()
                .expect("Staging retained")
                .group = Some(group);
            return self.project_query(Phase::Bin, bin_command, bin_params, ctx);
        }
        let group = self
            .projects
            .staging
            .as_mut()
            .and_then(|stage| stage.group.as_mut())
            .ok_or("Missing staged captured summary")?;
        verify(group, request, &result)?;
        if action.phase == Phase::RevalidateSelection {
            // The identical summary binding must still resolve to this immutable
            // ticket, revision and content under current owner authorization.
            if result != group.summary {
                return Err(
                    "Captured summary changed while reconciling the unavailable selection".into(),
                );
            }
            return self.publish_project();
        }
        group.bytes = group
            .bytes
            .checked_add(bytes)
            .filter(|total| *total <= GROUP_BYTES)
            .ok_or("Captured group exceeds its two MiB cache bound")?;
        let mut next = None;
        match action.phase {
            Phase::Bin => {
                group.page_bytes[0] = bytes;
                group.bins = Page::parse(
                    serde_json::from_value::<SnapshotPage<ProjectItemSummary>>(result)
                        .map_err(|error| error.to_string())?,
                )?;
                if group.view.sequence.is_none() {
                    group.view.sequence = group
                        .bins
                        .items
                        .iter()
                        .find(|row| row.kind == "sequence")
                        .map(|row| row.id.to_string());
                }
                if let Some(sequence) = &group.view.sequence {
                    next = Some((
                        Phase::Sequence,
                        "sequences.inspect",
                        json!({"projection":"entity","sequence_id":sequence,"limit":PAGE}),
                    ));
                }
            }
            Phase::Sequence => {
                let entity = &result["entity"];
                if entity["id"] != request.params["sequence_id"] || entity["kind"] != "sequence" {
                    return Err("Sequence detail identity changed".into());
                }
                group.sequence = Some(
                    serde_json::from_value(entity.clone()).map_err(|error| error.to_string())?,
                );
                next = Some((
                    Phase::Tracks,
                    "sequences.inspect",
                    json!({"projection":"track_page","sequence_id":group.view.sequence,"limit":PAGE}),
                ));
            }
            Phase::Tracks => {
                group.page_bytes[1] = bytes;
                group.tracks = Page::parse(
                    serde_json::from_value::<SnapshotPage<TrackSummary>>(result)
                        .map_err(|error| error.to_string())?,
                )?;
                if group.view.track.is_none() {
                    group.view.track = group.tracks.items.first().map(|track| track.id.to_string());
                }
                if group.view.show_lanes && group.view.track.is_some() {
                    next = Some((
                        Phase::Viewport,
                        "sequences.inspect",
                        group.viewport_params()?,
                    ));
                } else {
                    next = group.current_track_query();
                }
            }
            Phase::Track => {
                let entity = &result["entity"];
                if entity["id"] != request.params["entity_id"] {
                    return Err("Track detail identity changed".into());
                }
                let track: Track =
                    serde_json::from_value(entity.clone()).map_err(|error| error.to_string())?;
                if Some(track.sequence_id.as_str()) != group.view.sequence.as_deref()
                    || track.grid <= Rational::ZERO
                {
                    return Err("Track sequence or rate grid changed".into());
                }
                group.track = Some(track);
                next = if group.view.show_lanes {
                    group.current_clip_query()
                } else {
                    Some((
                        Phase::Viewport,
                        "sequences.inspect",
                        group.viewport_params()?,
                    ))
                };
            }
            Phase::Viewport => {
                group.page_bytes[2] = bytes;
                let viewport = Page::parse(
                    serde_json::from_value::<SnapshotPage<ClipSummary>>(result)
                        .map_err(|error| error.to_string())?,
                )?;
                if !group.accepts_viewport(&viewport)? {
                    return Err(
                        "Viewport contains an uncaptured track or invalid exact interval".into(),
                    );
                }
                group.viewport = viewport;
                if group.view.show_lanes {
                    if let Some(clip) = group
                        .viewport
                        .items
                        .iter()
                        .find(|clip| Some(clip.id.as_str()) == group.view.clip.as_deref())
                    {
                        group.view.track = Some(clip.track_id.to_string());
                    }
                    next = group.current_track_query();
                } else {
                    next = group.current_clip_query();
                }
            }
            Phase::Clip => {
                let entity = &result["entity"];
                if entity["id"] != request.params["entity_id"] || entity["kind"] != "clip" {
                    return Err("Clip detail identity changed".into());
                }
                let clip: Clip =
                    serde_json::from_value(entity.clone()).map_err(|error| error.to_string())?;
                if Some(clip.sequence_id.as_str()) != group.view.sequence.as_deref() {
                    return Err("Clip selection changed sequence".into());
                }
                if Some(clip.track_id.as_str()) != group.view.track.as_deref() {
                    if !group
                        .tracks
                        .items
                        .iter()
                        .any(|track| track.id == clip.track_id)
                    {
                        return Err(
                            "The clip moved to an uncaptured track; explicitly Refresh".into()
                        );
                    }
                    // An off-screen relocatable clip is authoritative by ID and revision. Reload
                    // the destination track with a fresh ticket to retain the eight-binding cap.
                    let mut view = group.view.clone();
                    view.track = Some(clip.track_id.to_string());
                    self.project_navigate(Navigation::Open(Box::new(view)), ctx);
                    return Ok(());
                }
                let effects: Vec<ClipEffect> = entity
                    .get("picture_effects")
                    .map(|stack| serde_json::from_value(stack.clone()))
                    .transpose()
                    .map_err(|error| error.to_string())?
                    .unwrap_or_default();
                validate_stack(&effects).map_err(|error| error.message)?;
                group.picture_effects = effects;
                group.clip_enabled = entity["enabled"].as_bool().unwrap_or(true);
                group.clip_label = entity
                    .get("label_id")
                    .map(|label| serde_json::from_value(label.clone()))
                    .transpose()
                    .map_err(|error| error.to_string())?;
                next = Some((
                    Phase::Source,
                    "projects.inspect",
                    json!({"projection":"entity","entity_id":clip.source_id,"limit":PAGE}),
                ));
                group.clip = Some(clip);
            }
            Phase::Source => {
                if result["entity"]["id"] != request.params["entity_id"]
                    || result["entity"]["kind"] != "source_binding"
                {
                    return Err("Source binding detail identity changed".into());
                }
                group.source = Some(result["entity"].clone());
            }
            _ => return Err("Unexpected captured projection phase".into()),
        }
        if let Some((phase, command, params)) = next {
            self.project_query(phase, command, params, ctx)
        } else {
            self.publish_project()
        }
    }
    fn project_next_page(&mut self, phase: Phase, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let (command, params) = match phase {
            Phase::NextBin => {
                let (command, mut params) = group.view.bin_page_request();
                params["cursor"] = json!(group.bins.next);
                params["revision"] = json!(group.key.revision);
                (command, params)
            }
            Phase::NextTracks => (
                "sequences.inspect",
                json!({"projection":"track_page","sequence_id":group.view.sequence,"limit":PAGE,"cursor":group.tracks.next,"revision":group.key.revision}),
            ),
            Phase::NextViewport => match group.viewport_params() {
                Ok(mut params) => {
                    params["cursor"] = json!(group.viewport.next);
                    params["revision"] = json!(group.key.revision);
                    ("sequences.inspect", params)
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            },
            _ => return,
        };
        if !params["cursor"].is_string() {
            return;
        }
        let snapshot = group.key.snapshot.clone();
        let project = group.key.project.clone();
        if let Err(error) = self.projects.bind(&snapshot, command, &params) {
            self.error = Some(error);
            return;
        }
        self.query_with_project(
            command,
            params,
            Some(ProjectRef {
                id: project,
                expected_revision: None,
            }),
            self.project_action(phase),
            ctx,
        );
    }
    fn receive_project_page(
        &mut self,
        phase: Phase,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        let current = self
            .projects
            .group
            .as_ref()
            .ok_or("No captured group for continuation")?;
        verify(current, request, &result)?;
        let mut group = current.as_ref().clone();
        let part = match phase {
            Phase::NextBin => 0,
            Phase::NextTracks => 1,
            Phase::NextViewport => 2,
            _ => return Err("Unexpected page continuation".into()),
        };
        let bytes = result_bytes(&result)?;
        group.bytes = group
            .bytes
            .checked_sub(group.page_bytes[part])
            .and_then(|size| size.checked_add(bytes))
            .filter(|size| *size <= GROUP_BYTES)
            .ok_or("Continued group exceeds its two MiB cache bound")?;
        group.page_bytes[part] = bytes;
        match phase {
            Phase::NextBin => {
                group.bins =
                    Page::parse(serde_json::from_value(result).map_err(|error| error.to_string())?)?
            }
            Phase::NextTracks => {
                group.tracks =
                    Page::parse(serde_json::from_value(result).map_err(|error| error.to_string())?)?
            }
            Phase::NextViewport => {
                let viewport = Page::parse(
                    serde_json::from_value(result).map_err(|error| error.to_string())?,
                )?;
                if !group.accepts_viewport(&viewport)? {
                    return Err("Continued viewport changed track or exact interval".into());
                }
                group.viewport = viewport;
                if !group
                    .viewport
                    .items
                    .iter()
                    .any(|clip| Some(clip.id.as_str()) == group.view.clip.as_deref())
                {
                    group.view.clip = None;
                    group.clip = None;
                    group.clip_label = None;
                    group.source = None;
                }
            }
            _ => return Err("Unexpected page continuation".into()),
        }
        // Replace the page; never append a cursor history or accumulate a graph.
        self.projects.prune_handles();
        if !self
            .projects
            .handles
            .iter()
            .any(|handle| handle.id == group.key.snapshot)
        {
            return Err("Captured page expired before publication; explicitly Refresh".into());
        }
        self.projects.group = Some(Arc::new(group));
        Ok(())
    }
}
