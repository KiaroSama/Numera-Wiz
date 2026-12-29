//! Shared human media workspace; all authoritative behavior is requested from the owner.
mod ale_export;
mod audio_edit;
mod avc_export;
mod batches;
mod capabilities;
mod cleanup;
pub mod client;
mod command_palette;
mod command_workspace;
mod config_import;
mod contact_sheet;
mod cover_add;
mod cover_extract;
#[cfg(not(target_arch = "wasm32"))]
mod demo_materialize;
mod demo_project;
mod demo_video;
mod donate_dialog;
mod export_studio;
mod folders;
mod icons;
mod icons_tools;
mod job_controls;
mod jobs;
mod media_catalog;
mod media_join;
mod menu_bar;
mod monitor_guides;
#[cfg(not(target_arch = "wasm32"))]
mod native_picture;
mod svg_icons;
#[cfg(not(target_arch = "wasm32"))]
pub use native_picture::{NativePictureFrame, NativePictureMailbox};
mod effects_panel;
mod gpu_panel;
mod normalize;
mod observations;
mod packet_cut;
mod preferences;
mod presentation_events;
mod preview;
mod preview_save;
mod projects;
mod quick_export;
mod reference;
mod requests;
mod responses;
mod scenes;
mod shortcuts_input;
mod studio_dialogs;
mod studio_dock;
mod studio_engine;
mod studio_panels;
mod studio_panels_ext;
#[cfg(test)]
mod studio_parity_tests;
#[cfg(test)]
mod studio_parity_ui_tests;
mod studio_ref_edit;
mod studio_ref_meter;
mod studio_ref_monitors;
mod studio_ref_project;
mod studio_ref_timeline;
mod studio_shell;
mod studio_tools_panel;
mod subtitle_burn;
mod theme;
mod theme_palettes;
mod theme_sweep;
mod timeline_canvas;
mod titlebar;
mod titlebar_menus;
mod track_append;
mod unsaved_dialog;
mod video_retime;
mod workspace;
pub use client::{CommandClient, DocumentReply, Reply, SaveReply};
use eframe::egui;
use nw_domain::{
    audio_analysis::{
        AudioTrackReport, Decibels, LoudnessMeasurement, MAX_TRACKS, VolumeMeasurement,
    },
    commands::{ProjectRef, Request, Response},
    mux::{CleanIntent, NoMatch, Preservation, Selection, Selector},
    records::Asset,
    views::{AssetSummary, PlanReview, SnapshotPage},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use web_time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Project(projects::ProjectAction),
    CommandCatalog,
    CommandSchema,
    CommandOutput,
    CommandCredential,
    Assets,
    Asset,
    Register,
    Intake,
    ProjectImportIntake(u64),
    Output(u64),
    Scope,
    Plan(u64),
    Submit,
    Jobs,
    Cancel,
    Inspect,
    Capabilities,
    GpuStatus,
    GpuBenchmark,
    PreferencesGet,
    PreferencesSet,
    ImportConfig(u64),
    SourcePreview,
    ContactSheet,
    CoverExtract,
    #[cfg(target_arch = "wasm32")]
    SourceSegment,
    VolumeMeasurement,
    LoudnessMeasurement,
    CompareAudio,
    CompareVideo,
    StreamObservations,
    VideoRangeEstimate,
    VideoSignalInspect,
    WaveCues,
    ChapterExchange,
    InventoryReport,
    AleDocument,
    ClearCapabilities,
    ProbePath,
    SceneCandidates,
    ProjectSceneCandidates(u64),
    ProjectNote,
    ProjectAssetLog,
    AssetPresets,
    PresentationEvents,
    ShortcutMap,
    ArtifactManifest,
    SelectionReport(u64),
    BatchOutput(u64, usize),
    BatchPlan(u64),
    BatchSubmit,
    BatchInspect,
    BatchCancel,
    BatchHistory,
    FolderRegister,
    FolderInspect,
    FolderOpenAsset,
    FolderBatchAsset,
    FolderBatchPlan(u64),
}
struct Pending {
    request: Request,
    action: Action,
}
struct DeferredIntent {
    request: Request,
    action: Action,
}
struct Received {
    request_id: Option<String>,
    action: Action,
    response: Result<Response, String>,
}
type TitlebarCallback = Arc<dyn Fn(bool, [u8; 3], [u8; 3]) + Send + Sync>;

struct SourceProbe {
    path: String,
    report: String,
}
pub struct WizApp {
    client: Arc<dyn CommandClient>,
    session: String,
    sequence: u64,
    inbox: Arc<Mutex<Option<Received>>>,
    pending: Option<Pending>,
    waiting: bool,
    error: Option<String>,
    status: String,
    scope: Option<String>,
    deferred: Option<DeferredIntent>,
    assets: Vec<AssetSummary>,
    asset_detail: Option<Arc<Asset>>,
    assets_cursor: Option<String>,
    assets_snapshot: Option<String>,
    selected: Option<String>,
    source: String,
    source_probe: Option<SourceProbe>,
    scenes: scenes::Scenes,
    output: String,
    output_needed: bool,
    intent: CleanIntent,
    cleanup_collision: nw_domain::plans::CollisionPolicy,
    file_times: nw_domain::file_times::FileTimeRequest,
    execution_limits: nw_domain::execution::CleanupLimits,
    patches: Vec<cleanup::PatchForm>,
    metadata: cleanup::MetadataForm,
    video_signal: cleanup::VideoSignalForm,
    chapter_exchange: cleanup::ChapterExchange,
    inventory_report: cleanup::InventoryReport,
    chapter_document: String,
    chapter_global_tags: bool,
    audio_mode: usize,
    subtitle_mode: usize,
    audio_values: String,
    subtitle_values: String,
    audio_order: String,
    subtitle_order: String,
    generation: u64,
    plan: Option<Arc<PlanReview>>,
    jobs: Vec<jobs::JobRow>,
    jobs_cursor: Option<String>,
    jobs_snapshot: Option<String>,
    last_jobs: Instant,
    stream_page: usize,
    inspect: String,
    capability_report: Option<nw_domain::capabilities::CapabilityReport>,
    gpu_ui: gpu_panel::GpuUi,
    #[cfg(all(windows, target_arch = "x86_64"))]
    h264_mirror_job: String,
    #[cfg(all(windows, target_arch = "x86_64"))]
    h264_mirror_pair: capabilities::MirrorPairForm,
    config_import: config_import::ConfigImportUi,
    source_preview: preview::SourcePreview,
    contact_sheet: contact_sheet::Draft,
    cover_extract: cover_extract::Draft,
    cover_add_asset: Option<String>,
    volume_measurement: Option<VolumeMeasurement>,
    loudness_measurement: Option<LoudnessMeasurement>,
    compare_audio_indices: BTreeSet<u32>,
    audio_track_report: Option<AudioTrackReport>,
    reference_metrics: reference::ReferenceUi,
    observations: observations::ObservationUi,
    track_append: track_append::TrackAppendUi,
    packet_cut: packet_cut::CutForm,
    normalize: normalize::NormalizeUi,
    caption_burn: subtitle_burn::CaptionBurnUi,
    media_join: media_join::JoinUi,
    video_retime: video_retime::RetimeUi,
    audio_edit: audio_edit::AudioEditUi,
    avc_export: avc_export::AvcUi,
    wave_cues: Option<nw_domain::chapters::WaveCueInventory>,
    ale_export: ale_export::AleExport,
    artifact_manifest: Option<nw_domain::artifacts::ArtifactManifest>,
    save_control: Option<Arc<nw_domain::download::SaveControl>>,
    save_inbox: Arc<Mutex<Option<Result<nw_domain::download::SaveReceipt, String>>>>,
    save_status: String,
    #[cfg(target_arch = "wasm32")]
    focus_artifact_save: bool,
    #[cfg(not(target_arch = "wasm32"))]
    save_destination: String,
    selection_report: Option<Arc<nw_domain::reports::SelectionReport>>,
    report_by_index: bool,
    report_page: usize,
    batch: batches::BatchUi,
    folder: folders::FolderUi,
    projects: projects::ProjectsUi,
    command_workspace: command_workspace::CommandWorkspace,
    event_window: presentation_events::EventWindow,
    theme_kind: theme::ThemeKind,
    cached_tokens: theme::Tokens,
    theme_sweep: theme_sweep::ThemeSweep,
    prefs: nw_domain::preferences::StudioPreferences,
    prefs_loaded: bool,
    prefs_save_pending: bool,
    prefs_open: bool,
    pref_section: preferences::PrefSection,
    donate_open: bool,
    copied_wallet: Option<usize>,
    unsaved_exit_open: bool,
    project_dirty: bool,
    allow_close_confirmed: bool,
    startup_maximize_pending: bool,
    titlebar_sync_pending: bool,
    last_viewport_dark: Option<bool>,
    titlebar_cb: Option<TitlebarCallback>,
    studio_mode: studio_dock::StudioMode,
    dock: studio_dock::StudioDockState,
    demo: demo_project::DemoProjectState,
    studio: studio_engine::StudioEditState,
    active_dialog: Option<studio_dialogs::StudioDialog>,
    guides: monitor_guides::MonitorGuidesState,
    donor_tools: studio_tools_panel::DonorToolsUi,
    ffmpeg_status_text: String,
    palette: command_palette::CommandPaletteState,
    quick_export: quick_export::QuickExportState,
    about_open: bool,
    studio_tool: studio_shell::MediaToolTab,
    effects_ui: effects_panel::EffectsPanelState,
    logo_texture: Option<egui::TextureHandle>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    native_startup_frame: Option<workspace::NativeStartupFrame>,
}
impl WizApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        client: Arc<dyn CommandClient>,
        session: String,
    ) -> Self {
        Self::with_context(&cc.egui_ctx, client, session)
    }

    pub fn request_startup_maximize(&mut self) {
        self.startup_maximize_pending = true;
    }

    pub fn set_titlebar_callback(
        &mut self,
        cb: impl Fn(bool, [u8; 3], [u8; 3]) + Send + Sync + 'static,
    ) {
        self.titlebar_cb = Some(Arc::new(cb));
        self.titlebar_sync_pending = true;
    }

    fn with_context(ctx: &egui::Context, client: Arc<dyn CommandClient>, session: String) -> Self {
        theme::install_fonts(ctx);
        let prefs = nw_domain::preferences::StudioPreferences::default();
        let initial_tokens = theme::apply_preferences(ctx, &prefs);
        let mut app = Self {
            client,
            session,
            command_workspace: command_workspace::CommandWorkspace::default(),
            event_window: presentation_events::EventWindow::default(),
            theme_kind: initial_tokens.kind,
            cached_tokens: initial_tokens,
            theme_sweep: theme_sweep::ThemeSweep::default(),
            prefs,
            prefs_loaded: false,
            prefs_save_pending: false,
            prefs_open: false,
            pref_section: preferences::PrefSection::default(),
            donate_open: false,
            copied_wallet: None,
            unsaved_exit_open: false,
            project_dirty: false,
            allow_close_confirmed: false,
            startup_maximize_pending: false,
            titlebar_sync_pending: false,
            last_viewport_dark: None,
            titlebar_cb: None,
            studio_mode: studio_dock::StudioMode::Edit,
            dock: studio_dock::StudioDockState::default(),
            demo: demo_project::DemoProjectState::default(),
            studio: studio_engine::StudioEditState::default(),
            active_dialog: None,
            guides: monitor_guides::MonitorGuidesState::default(),
            donor_tools: studio_tools_panel::DonorToolsUi::default(),
            ffmpeg_status_text: "Not checked yet".into(),
            palette: command_palette::CommandPaletteState::default(),
            quick_export: quick_export::QuickExportState::default(),
            about_open: false,
            studio_tool: studio_shell::MediaToolTab::default(),
            effects_ui: effects_panel::EffectsPanelState::default(),
            logo_texture: None,
            #[cfg(all(windows, target_arch = "x86_64"))]
            native_startup_frame: None,
            sequence: 0,
            inbox: Arc::new(Mutex::new(None)),
            pending: None,
            waiting: false,
            error: None,
            status: "Ready".into(),
            scope: None,
            deferred: None,
            assets: vec![],
            asset_detail: None,
            assets_cursor: None,
            assets_snapshot: None,
            selected: None,
            source: String::new(),
            source_probe: None,
            scenes: scenes::Scenes::default(),
            output: String::new(),
            output_needed: false,
            cleanup_collision: Default::default(),
            file_times: nw_domain::file_times::FileTimeRequest::default(),
            execution_limits: nw_domain::execution::CleanupLimits::default(),
            intent: CleanIntent {
                audio_selection: Selection {
                    selector: Selector::All,
                    no_match: NoMatch::SkipFile,
                },
                subtitle_selection: Selection {
                    selector: Selector::All,
                    no_match: NoMatch::AllowEmpty,
                },
                audio_order: vec![],
                subtitle_order: vec![],
                stream_tag_patches: vec![],
                disposition_patches: vec![],
                metadata_patch: None,
                chapter_import: None,
                preservation: Preservation::default(),
            },
            patches: vec![],
            metadata: Default::default(),
            video_signal: Default::default(),
            chapter_exchange: cleanup::ChapterExchange::default(),
            inventory_report: cleanup::InventoryReport::default(),
            chapter_document: String::new(),
            chapter_global_tags: false,
            audio_mode: 0,
            subtitle_mode: 0,
            audio_values: String::new(),
            subtitle_values: String::new(),
            audio_order: String::new(),
            subtitle_order: String::new(),
            generation: 0,
            plan: None,
            jobs: vec![],
            jobs_cursor: None,
            jobs_snapshot: None,
            last_jobs: Instant::now(),
            stream_page: 0,
            inspect: String::new(),
            capability_report: None,
            gpu_ui: gpu_panel::GpuUi::default(),
            #[cfg(all(windows, target_arch = "x86_64"))]
            h264_mirror_job: String::new(),
            #[cfg(all(windows, target_arch = "x86_64"))]
            h264_mirror_pair: Default::default(),
            config_import: Default::default(),
            source_preview: Default::default(),
            contact_sheet: Default::default(),
            cover_extract: Default::default(),
            cover_add_asset: None,
            volume_measurement: None,
            loudness_measurement: None,
            compare_audio_indices: BTreeSet::new(),
            audio_track_report: None,
            reference_metrics: Default::default(),
            observations: Default::default(),
            track_append: Default::default(),
            packet_cut: Default::default(),
            normalize: Default::default(),
            caption_burn: Default::default(),
            media_join: Default::default(),
            video_retime: Default::default(),
            audio_edit: Default::default(),
            avc_export: Default::default(),
            wave_cues: None,
            ale_export: Default::default(),
            artifact_manifest: None,
            save_control: None,
            save_inbox: Arc::new(Mutex::new(None)),
            save_status: String::new(),
            #[cfg(target_arch = "wasm32")]
            focus_artifact_save: false,
            #[cfg(not(target_arch = "wasm32"))]
            save_destination: String::new(),
            selection_report: None,
            report_by_index: false,
            report_page: 0,
            batch: batches::BatchUi::default(),
            folder: folders::FolderUi::default(),
            projects: projects::ProjectsUi::default(),
        };
        app.query("assets.list", json!({}), Action::Assets, ctx);
        app
    }
}
impl Drop for WizApp {
    fn drop(&mut self) {
        if let Some(control) = &self.save_control {
            control.cancel();
        }
    }
}
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(test)]
mod root_test_cases;

#[cfg(test)]
mod studio_ui_tests;

#[cfg(test)]
mod projects_render_tests;

#[cfg(test)]
mod projects_widgets_tests;

#[cfg(test)]
mod studio_panels_tests;

#[cfg(test)]
mod studio_overlays_tests;

#[cfg(test)]
mod avc_cleanup_coverage_tests;

#[cfg(test)]
mod batches_tools_coverage_tests;

#[cfg(test)]
mod studio_dock_tests;

#[cfg(test)]
mod v12_ui_tests;

#[cfg(test)]
mod v13_ui_tests;

#[cfg(test)]
mod v14_ui_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn delayed_suggestion_preserves_the_current_selection_and_manual_output() {
        super::root_test_cases::exercise();
    }
}
