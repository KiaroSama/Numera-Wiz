//! Tests for source patching, scenes, live viewport, program preview, exports, scopes, mix peak, and package plans.

use super::*;
use crate::client::{CommandClient, DocumentReply, Reply, SaveReply};
use nw_domain::{
    audio_analysis::Decibels,
    commands::{Request, Response},
    download::InlineDocument,
    gif_export,
    preview::{
        DisplayProfile, FRAME_EXPORT_COMMAND, ProgramPreviewResolution, native_wire::OpenRequest,
    },
    projects::{
        EntityId, ProjectId, Revision, SourcePatchCollision, TrackKind, hash,
        mix_peak::{self, SAMPLE_RATE, gain_for},
        package_plan,
    },
    scene_analysis::{self, Candidate, Input as SceneInput, Report as SceneReport},
    scopes::{ScopeKind, ScopeRequest, SignalProfile, StatisticsRequest},
    time::{Rational, TimeRange},
    viewport,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

pub(super) const PROJECT: &str = "30000000-0000-4000-8000-000000000001";
pub(super) const BIN: &str = "30000000-0000-4000-8000-000000000002";
pub(super) const TICKET: &str = "30000000-0000-4000-8000-000000000003";
pub(super) const SEQ: &str = "90000000-0000-4000-8000-000000000001";
pub(super) const V_TRACK: &str = "90000000-0000-4000-8000-000000000002";
pub(super) const V_TRACK_2: &str = "90000000-0000-4000-8000-000000000006";
pub(super) const A_TRACK: &str = "90000000-0000-4000-8000-000000000005";
pub(super) const SOURCE: &str = "90000000-0000-4000-8000-000000000003";
pub(super) const CLIP_1: &str = "90000000-0000-4000-8000-000000000100";
pub(super) const MARKER_1: &str = "90000000-0000-4000-8000-000000000200";
pub(super) const SESSION: &str = "90000000-0000-4000-8000-000000000300";
pub(super) const CTRL: &str = "90000000-0000-4000-8000-000000000301";
pub(super) const ASSET_ID: &str = "90000000-0000-4000-8000-000000000500";

pub(super) fn sha(b: u8) -> String {
    format!("{b:02x}").repeat(32)
}
pub(super) fn r(n: i64, d: i64) -> Rational {
    Rational::new(n, d).expect("rational")
}
pub(super) fn eid(s: &str) -> EntityId {
    EntityId::parse(s).unwrap()
}
pub(super) fn pid(s: &str) -> ProjectId {
    ProjectId::parse(s).unwrap()
}

#[derive(Default)]
pub(super) struct PanelPort {
    waiting: Mutex<VecDeque<(Request, Reply)>>,
    saved: Mutex<Vec<(InlineDocument, DocumentReply)>>,
    pub(super) native: bool,
    pub(super) retained: bool,
    #[cfg(not(target_arch = "wasm32"))]
    retained_calls: Mutex<Vec<Request>>,
}

impl CommandClient for PanelPort {
    fn send(&self, req: Request, reply: Reply) {
        self.waiting.lock().unwrap().push_back((req, reply));
    }
    fn choose_media(&self, reply: Reply) {
        reply(Err("unused".into()));
    }
    fn save_artifact(
        &self,
        _: nw_domain::artifacts::ArtifactManifest,
        _: Option<String>,
        _: Arc<nw_domain::download::SaveControl>,
        reply: SaveReply,
    ) {
        reply(Err("unused".into()));
    }
    fn save_inline_document(&self, doc: InlineDocument, reply: DocumentReply) {
        self.saved.lock().unwrap().push((doc, reply));
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn supports_native_picture(&self) -> bool {
        self.native
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn supports_retained_program(&self) -> bool {
        self.retained
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_native_picture(
        &self,
        _: OpenRequest,
        _: crate::NativePictureMailbox,
        _: egui::Context,
    ) {
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_retained_program(
        &self,
        cap: Request,
        _: Rational,
        _: bool,
        _: crate::NativePictureMailbox,
        _: egui::Context,
    ) {
        self.retained_calls.lock().unwrap().push(cap);
    }
}

impl PanelPort {
    pub(super) fn pop(&self) -> (Request, Reply) {
        self.waiting.lock().unwrap().pop_front().expect("pending")
    }
    pub(super) fn ok(&self, result: Value) -> Request {
        let (req, rep) = self.pop();
        rep(Ok(Response::success(&req.request_id, result)));
        req
    }
    pub(super) fn err(&self, code: &str, msg: &str) {
        let (req, rep) = self.pop();
        let mut resp = Response::success(&req.request_id, json!({}));
        resp.ok = false;
        resp.result = None;
        resp.error = Some(nw_domain::DomainError::new(code, msg));
        rep(Ok(resp));
    }
    pub(super) fn finish_saved(&self, out: Result<String, String>) -> InlineDocument {
        let (d, rep) = self.saved.lock().unwrap().pop().expect("doc");
        rep(out);
        d
    }
}

pub(super) fn reset_idle(app: &mut WizApp) {
    app.waiting = false;
    app.pending = None;
    app.deferred = None;
    app.projects.stale = false;
    app.projects.navigation = None;
    app.projects.staging = None;
}

pub(super) fn pop_mutation(app: &mut WizApp, port: &PanelPort, ctx: &egui::Context) -> Request {
    let (req, rep) = port.pop();
    if req.command.id == "access.replay_scope.create" {
        let scope = json!({"replay_scope":"AAAA.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"});
        rep(Ok(Response::success(&req.request_id, scope)));
        app.receive(ctx);
        let (next, _) = port.pop();
        reset_idle(app);
        return next;
    }
    reset_idle(app);
    req
}

pub(super) fn empty_page(snapshot: &str, projection: &str) -> Value {
    json!({"schema_version":1,"project_revision":null,"snapshot_id":snapshot,
        "snapshot_expires_at":"30","projection":projection,"items":[],
        "next_cursor":null,"event_cursor":null,"total_count":0,"count_accuracy":"exact"})
}

pub(super) fn boot(port: Arc<PanelPort>) -> (egui::Context, WizApp, Group) {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let mut app = WizApp::with_context(&ctx, port.clone(), "panels".into());
    port.ok(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    port.ok(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);
    let mut view = View::new(PROJECT.into());
    view.revision = Some("2".into());
    view.bin = Some(BIN.into());
    view.sequence = Some(SEQ.into());
    view.track = Some(V_TRACK.into());
    view.clip = Some(CLIP_1.into());
    view.range = TimeRange {
        start: r(0, 1),
        end: r(2, 1),
    };
    view.show_lanes = true;
    fn pg<T>(items: Vec<T>) -> Page<T> {
        Page {
            total: items.len(),
            items,
            next: None,
            accuracy: "exact".into(),
        }
    }
    let group = Group {
        key: GroupKey {
            generation: 1,
            project: PROJECT.into(),
            revision: "2".into(),
            snapshot: TICKET.into(),
            first_seen: Instant::now(),
        },
        view,
        summary: json!({"project_id":PROJECT,"read_only":false,"name":"Panels"}),
        bins: pg(serde_json::from_value(json!([
            {"id":SEQ,"kind":"sequence","name":"Main Seq"},
            {"id":SOURCE,"kind":"source_binding","name":"Src One"}
        ])).unwrap()),
        sequence: Some(serde_json::from_value(json!({
            "settings":{"width":320,"height":180,"frame_rate":r(25,1),"sample_rate":48000,"audio_layout":"stereo"},
            "track_count":3,"locked":false
        })).unwrap()),
        tracks: pg(serde_json::from_value(json!([
            {"id":V_TRACK,"kind":"video","name":"V1","order":0,"clip_count":1},
            {"id":V_TRACK_2,"kind":"video","name":"V2","order":1,"clip_count":0},
            {"id":A_TRACK,"kind":"audio","name":"A1","order":2,"clip_count":0}
        ])).unwrap()),
        track: Some(serde_json::from_value(json!({
            "sequence_id":SEQ,"kind":"video","order":0,"grid":r(25,1),"clip_count":1,"locked":false
        })).unwrap()),
        viewport: pg(serde_json::from_value(json!([{
            "id":CLIP_1,"track_id":V_TRACK,"source_id":SOURCE,"sequence_start":r(0,1),"duration":r(2,1)
        }])).unwrap()),
        clip: Some(serde_json::from_value(json!({
            "sequence_id":SEQ,"track_id":V_TRACK,"source_id":SOURCE,
            "occurrence_id":"90000000-0000-4000-8000-000000000150",
            "source_range":{"start":r(0,1),"end":r(4,1)},"sequence_start":r(0,1),
            "duration":r(2,1),"rate":r(1,1),"link_group_id":null,"locked":false
        })).unwrap()),
        clip_neighbors: None,
        clip_trim_grids: vec![r(25, 1)],
        clip_trim_unavailable: false,
        clip_name: Some("Clip One".into()),
        clip_enabled: true,
        clip_label: None,
        clip_gain_centidb: 0,
        picture_effects: Vec::new(),
        source: Some(
            json!({"id":SOURCE,"kind":"source_binding","source_kind":"registered",
            "media_kind":"video","asset_id":ASSET_ID,"stream_index":0,
            "content_sha256":sha(0xaa),"probe_sha256":sha(0xbb)}),
        ),
        bytes: 128,
        page_bytes: [64, 32, 32],
    };
    app.projects.active = true;
    app.projects.generation = 1;
    app.projects.group = Some(Arc::new(group.clone()));
    app.projects.marker_page = Some(pg(serde_json::from_value(
        json!([{"id":MARKER_1,"name":"Beat","at":r(1,1),"length":r(0,1),"color":"blue"}]),
    )
    .unwrap()));
    app.projects.forms.preview_at = forms::ExactForm::new("0", "1");
    app.projects.forms.sequence_start = forms::ExactForm::new("1", "1");
    app.projects.forms.source_start = forms::ExactForm::new("0", "1");
    app.projects.forms.source_end = forms::ExactForm::new("2", "1");
    app.projects.forms.asset_relative = true;
    (ctx, app, group)
}

fn fixture_asset() -> Asset {
    serde_json::from_value(json!({
        "id":ASSET_ID,"creator":"test","display_name":"video.mkv",
        "identity":{"path":"/tmp/video.mkv","bytes":"1024","sha256":sha(0xaa)},
        "probe":{
            "format":"matroska","container_duration":r(10,1),
            "global_tags":{},"chapters":[],"verification_scope":"fixture",
            "streams":[
                {"index":0,"kind":"video","codec":"h264","tags":{},"dispositions":[]},
                {"index":1,"kind":"audio","codec":"aac","tags":{},"dispositions":[]},
                {"index":2,"kind":"video","codec":"mjpeg","tags":{},"dispositions":["attached_pic"]},
                {"index":3,"kind":"subtitle","codec":"ass","tags":{},"dispositions":[]}
            ]
        }
    }))
    .unwrap()
}

fn raw(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, 2600.0),
        )),
        events,
        ..Default::default()
    }
}

fn find_text(
    shapes: &[egui::epaint::ClippedShape],
    needle: &str,
    exact: bool,
) -> Option<egui::Rect> {
    for c in shapes {
        match &c.shape {
            egui::epaint::Shape::Text(t)
                if if exact {
                    t.galley.text() == needle
                } else {
                    t.galley.text().contains(needle)
                } =>
            {
                return Some(t.galley.rect.translate(t.pos.to_vec2()));
            }
            egui::epaint::Shape::Vec(kids) => {
                for k in kids {
                    let w = egui::epaint::ClippedShape {
                        clip_rect: c.clip_rect,
                        shape: k.clone(),
                        transform_after_tessellation: c.transform_after_tessellation,
                    };
                    if let Some(rect) = find_text(std::slice::from_ref(&w), needle, exact) {
                        return Some(rect);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn assert_rendered(ctx: &egui::Context, needle: &str, mut draw: impl FnMut(&mut egui::Ui)) {
    let out = ctx.run_ui(raw(Vec::new()), &mut draw);
    assert!(
        find_text(&out.shapes, needle, false).is_some(),
        "missing {needle:?}"
    );
    out.drop_without_applying_deltas();
}

pub(super) fn click_in(
    ctx: &egui::Context,
    needle: &str,
    mut draw: impl FnMut(&mut egui::Ui),
) -> bool {
    let out = ctx.run_ui(raw(Vec::new()), &mut draw);
    let rect = find_text(&out.shapes, needle, true);
    out.drop_without_applying_deltas();
    let Some(rect) = rect else { return false };
    let pos = rect.center();
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        ctx.run_ui(raw(ev), &mut draw)
            .drop_without_applying_deltas();
    }
    ctx.run_ui(raw(Vec::new()), &mut draw)
        .drop_without_applying_deltas();
    true
}

pub(super) fn run_once(ctx: &egui::Context, mut draw: impl FnMut(&mut egui::Ui)) {
    let out = ctx.run_ui(raw(Vec::new()), &mut draw);
    assert!(!out.shapes.is_empty());
    out.drop_without_applying_deltas();
}

fn vp_state(range: TimeRange, rev: u64, video: u16, audio: u16) -> viewport::State {
    viewport::State {
        session_id: eid(SESSION),
        session_generation: Revision(1),
        session_revision: Revision(rev),
        project_id: pid(PROJECT),
        project_revision: Revision(2),
        sequence_id: eid(SEQ),
        range,
        viewport_width: 800,
        time_scale: viewport::scale(range, 800).unwrap(),
        track_heights: viewport::TrackHeights { video, audio },
    }
}

#[test]
fn source_patch_streams_modes_shortcuts_and_drag_arm() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, group) = boot(port.clone());
    let asset = fixture_asset();
    let click = |app: &mut WizApp, label| {
        assert!(click_in(&ctx, label, |ui| {
            app.source_patch_controls(ui, &asset);
        }));
    };

    app.place_source_patch_from_shortcut(&asset, SourcePatchCollision::Reject, &ctx);
    assert!(app.status.contains("Choose source streams"));

    app.projects.stream = Some(2);
    click(&mut app, "Source patches");
    click(&mut app, "Patch selected stream");
    assert!(app.error.take().unwrap().contains("ordinary picture"));

    app.projects.forms.asset_relative = false;
    app.projects.stream = Some(0);
    click(&mut app, "Patch selected stream");
    app.projects.stream = Some(1);
    click(&mut app, "Patch selected stream");
    click(&mut app, "Remove patch");
    app.place_source_patch_from_shortcut(&asset, SourcePatchCollision::Overwrite, &ctx);
    assert!(app.error.take().unwrap().contains("destination"));

    click(&mut app, "Choose destination");
    click(&mut app, "A1");
    click(&mut app, "Insert");
    click(&mut app, "Additional tracks and markers");
    let _ = click_in(&ctx, "V2", |ui| {
        app.source_patch_controls(ui, &asset);
    });
    let _ = click_in(&ctx, "Beat", |ui| {
        app.source_patch_controls(ui, &asset);
    });
    click(&mut app, "Drag patched streams in track lanes");
    assert!(app.error.take().is_some());

    app.projects.forms.asset_relative = true;
    app.projects.stream = Some(0);
    click(&mut app, "Place in empty space");
    click(&mut app, "Remove patch");
    click(&mut app, "Patch selected stream");
    click(&mut app, "Choose destination");
    click(&mut app, "V1");
    click(&mut app, "Drag patched streams in track lanes");
    assert!(app.projects.armed_source.is_some(), "{:?}", app.error);
    click(&mut app, "Place patched streams");
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "clips.place_patched"
    );
    assert_eq!(group.view.sequence.as_deref(), Some(SEQ));
}

#[test]
fn scene_candidates_scan_validate_toggle_and_apply() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, group) = boot(port.clone());
    assert!(click_in(&ctx, "Scene changes in source clip", |ui| {
        app.project_scenes(ui, &group, true)
    }));
    assert!(click_in(&ctx, "Preview scene candidates", |ui| {
        app.project_scenes(ui, &group, true)
    }));
    let (scan_req, _) = port.pop();
    reset_idle(&mut app);
    let selection: SceneInput = serde_json::from_value(scan_req.params.clone()).unwrap();
    let report = SceneReport {
        selection: selection.clone(),
        source_sha256: sha(0xaa),
        ffmpeg_sha256: sha(0xcc),
        time_base: r(1, 25),
        scanned_frames: 50,
        candidates: vec![Candidate {
            timestamp: r(1, 1),
            source_tick: "25".into(),
            score_milli_percent: 42_500,
        }],
        ffmpeg_arguments: vec!["-i".into()],
    };
    assert!(
        app.receive_project_scenes(99, json!(report), &scan_req)
            .is_ok()
    );
    let bad = json!({"selection":selection,"source_sha256":sha(0xff),"ffmpeg_sha256":sha(0xcc),"time_base":r(1,25),"scanned_frames":50,"candidates":[],"ffmpeg_arguments":[]});
    assert!(
        app.receive_project_scenes(group.key.generation, bad, &scan_req)
            .is_err()
    );
    app.receive_project_scenes(group.key.generation, json!(report), &scan_req)
        .unwrap();
    assert!(click_in(&ctx, "1/1 s · tick 25 · 42.500%", |ui| {
        app.project_scenes(ui, &group, true)
    }));
    for (btn, mode) in [
        ("Cut selected scenes", "cuts"),
        ("Mark selected scenes", "markers"),
        ("Create scene subclips", "subclips"),
    ] {
        reset_idle(&mut app);
        assert!(click_in(&ctx, btn, |ui| app.project_scenes(ui, &group, true)));
        let req = pop_mutation(&mut app, &port, &ctx);
        assert_eq!(req.command.id, scene_analysis::APPLY_COMMAND);
        assert_eq!(req.params["mode"], mode);
    }
}

#[test]
fn live_viewport_open_attach_page_resize_conflicts_and_detach() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, mut group) = boot(port.clone());
    let (initial, next) = (
        TimeRange {
            start: r(0, 1),
            end: r(2, 1),
        },
        TimeRange {
            start: r(2, 1),
            end: r(4, 1),
        },
    );
    assert!(click_in(&ctx, "Live viewport session", |ui| app
        .live_viewport_controls(ui, &group)));
    app.follow_live_viewport("not-a-uuid", &ctx);
    assert_rendered(&ctx, "UUID", |ui| app.live_viewport_controls(ui, &group));
    app.open_live_viewport(&group, 800, &ctx);
    port.ok(json!(vp_state(initial, 0, 32, 32)));
    app.update_live_viewport(&group, &ctx);
    let attach = json!({"state":vp_state(initial, 0, 32, 32),"control_stream_id":CTRL,"next_control_sequence":"1"});
    assert_eq!(port.ok(attach).command.id, viewport::ATTACH);
    app.update_live_viewport(&group, &ctx);
    assert_eq!(
        app.projects
            .viewport_session
            .lane_height(&group, TrackKind::Video),
        32.0
    );
    assert!(click_in(&ctx, "Next screen", |ui| app
        .live_viewport_controls(ui, &group)));
    port.ok(json!({"state":vp_state(initial, 9, 32, 32),"control_stream_id":CTRL,"applied_control_sequence":"1"}));
    app.update_live_viewport(&group, &ctx);
    assert!(click_in(&ctx, "Retry exact viewport control", |ui| app
        .live_viewport_controls(ui, &group)));
    port.ok(json!({"state":vp_state(next, 1, 32, 32),"control_stream_id":CTRL,"applied_control_sequence":"1"}));
    app.update_live_viewport(&group, &ctx);
    group.view.range = next;
    reset_idle(&mut app);
    port.waiting.lock().unwrap().clear();
    assert!(click_in(&ctx, "Taller Video tracks", |ui| app
        .live_viewport_controls(ui, &group)));
    assert_eq!(
        port.ok(json!({"state":vp_state(next, 2, 44, 32),"control_stream_id":CTRL,"applied_control_sequence":"2"}))
            .command
            .id,
        viewport::TRACK_HEIGHTS
    );
    app.update_live_viewport(&group, &ctx);
    assert_eq!(
        app.projects
            .viewport_session
            .lane_height(&group, TrackKind::Video),
        44.0
    );
    assert!(click_in(&ctx, "Stop following viewport", |ui| app
        .live_viewport_controls(ui, &group)));
    assert_eq!(port.pop().0.command.id, viewport::DETACH);
    app.follow_live_viewport(SESSION, &ctx);
    port.err("SESSION_REVISION_CONFLICT", "conflict");
    app.update_live_viewport(&group, &ctx);
    assert_rendered(&ctx, "conflict", |ui| {
        app.live_viewport_controls(ui, &group)
    });
}

#[test]
fn program_preview_native_frame_and_gif_exports() {
    let port = Arc::new(PanelPort {
        native: true,
        retained: true,
        ..Default::default()
    });
    let (ctx, mut app, mut group) = boot(port.clone());

    app.set_program_resolution(ProgramPreviewResolution::Hd720p);
    assert_eq!(
        app.prepare_program_selection(&group, SEQ, group.view.range)
            .unwrap()
            .resolution,
        ProgramPreviewResolution::Hd720p
    );
    let (raw_req, start) = app.prepare_raw_native_picture(&group, SEQ, false).unwrap();
    assert!(start.is_some() && raw_req.width == 1280);
    app.start_retained_native_picture(&group, SEQ, &ctx);
    assert_eq!(port.retained_calls.lock().unwrap().len(), 1);
    app.stop_project_playback();
    group.sequence.as_mut().unwrap().settings.sample_rate = 0;
    assert!(app.prepare_raw_native_picture(&group, SEQ, true).is_err());
    group.sequence.as_mut().unwrap().settings.sample_rate = 48_000;

    assert!(click_in(&ctx, "Timeline frame", |ui| {
        app.project_workspace(ui)
    }));
    let sc = port.ok(json!(nw_domain::shortcuts::View::new(
        Revision(0),
        nw_domain::shortcuts::Keymap::default()
    )));
    assert_eq!(sc.command.id, nw_domain::shortcuts::INSPECT);
    app.receive(&ctx);
    reset_idle(&mut app);
    assert!(click_in(&ctx, "Prepare frame export", |ui| {
        app.project_frame_export_panel(ui, &group, true)
    }));
    let (frame_req, _) = port.pop();
    reset_idle(&mut app);
    assert_eq!(frame_req.command.id, FRAME_EXPORT_COMMAND);
    let png = b"\x89PNG\r\n\x1a\nfixture";
    let png_res = json!({
        "metadata": {
            "observation_id":"obs-1",
            "target":{"kind":"timeline_frame","project_id":PROJECT,"sequence_id":SEQ,"revision":"2","at":r(0,1)},
            "timing":null,"component_sha256":sha(1),"graph_sha256":sha(2),
            "frame_selection":"exact_sequence_grid","source_policy":"original_required",
            "display_profile":DisplayProfile::TimelineExportRgba8,"fit":"contain",
            "encoding":{"format":"png"},"delivery":"inline","width":320,"height":180,
            "mime_type":"image/png","encoded_byte_count":png.len(),"encoded_sha256":hash(png)
        },
        "png_base64": STANDARD.encode(png)
    });
    app.accept_project_frame_export(&frame_req, png_res)
        .unwrap();
    assert!(click_in(&ctx, "Save frame PNG…", |ui| {
        app.project_frame_export_panel(ui, &group, true)
    }));
    assert_eq!(
        port.finish_saved(Ok("/tmp/f.png".into())).filename,
        "frame.png"
    );
    run_once(&ctx, |ui| app.project_frame_export_panel(ui, &group, true));

    app.waiting = false;
    assert!(click_in(&ctx, "Export two timeline ranges as GIF", |ui| {
        app.project_gif_export_panel(ui, &group, true)
    }));
    assert!(click_in(&ctx, "Prepare timeline GIF", |ui| {
        app.project_gif_export_panel(ui, &group, true)
    }));
    let (gif_req, _) = port.pop();
    let gif_input: gif_export::Input = serde_json::from_value(gif_req.params.clone()).unwrap();
    let gif_bytes = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;";
    let gif_res = json!({
        "receipt": {"project_id":PROJECT,"input":gif_input,"width":160,"height":90,"frame_count":2,
            "delay_centiseconds":10,"component_sha256":sha(3),"graph_sha256":sha(4),
            "edited_source_sha256":sha(5),"palette_sha256":sha(6),
            "encoded_sha256":hash(gif_bytes),"encoded_byte_count":gif_bytes.len(),
            "mime_type":gif_export::MIME_TYPE},
        "gif_base64": STANDARD.encode(gif_bytes)
    });
    assert!(app.accept_project_gif_export(&gif_req, json!({})).is_err());
    app.accept_project_gif_export(&gif_req, gif_res).unwrap();
    assert!(click_in(&ctx, "Save GIF…", |ui| {
        app.project_gif_export_panel(ui, &group, true)
    }));
    assert_eq!(
        port.finish_saved(Err("disk full".into())).filename,
        "timeline.gif"
    );
    run_once(&ctx, |ui| app.project_gif_export_panel(ui, &group, true));
}

#[test]
fn scopes_mix_peak_and_package_plan_panels() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, group) = boot(port.clone());

    assert!(click_in(&ctx, "Signal scopes", |ui| {
        app.timeline_scope_controls(ui, &group, true)
    }));
    app.request_timeline_scope(signal_scopes::ScopeMode::Raster(ScopeKind::RgbParade), &ctx)
        .unwrap();
    let (scope_req, _) = port.pop();
    reset_idle(&mut app);
    let expected: ScopeRequest = serde_json::from_value(scope_req.params.clone()).unwrap();
    let (w, h) = ScopeKind::RgbParade.dimensions();
    let rgba = vec![128u8; ScopeKind::RgbParade.rgba_bytes()];
    let scope_res = json!({
        "project_id":PROJECT,"selection":expected,"interval":{"start":r(0,1),"end":r(1,25)},
        "origin":{"kind":"gap"},"original_source_pts":null,"signal_profile":SignalProfile::MonitorRgb8FullRange,
        "component_sha256":sha(1),"graph_sha256":sha(2),"monitor_rgba_sha256":sha(3),
        "rgba_sha256":hash(&rgba),"width":w,"height":h,"rgba_base64":STANDARD.encode(&rgba)
    });
    app.accept_timeline_scope(&scope_req, scope_res, &ctx)
        .unwrap();
    assert!(
        app.accept_timeline_scope(&scope_req, json!({}), &ctx)
            .is_err()
    );

    app.waiting = false;
    app.request_timeline_scope(signal_scopes::ScopeMode::Statistics, &ctx)
        .unwrap();
    let (stat_req, _) = port.pop();
    reset_idle(&mut app);
    let stat_sel: StatisticsRequest = serde_json::from_value(stat_req.params.clone()).unwrap();
    let levels = json!({"min":16,"p10":32,"mean":100.0,"p90":180,"max":235});
    let stat_res = json!({
        "project_id":PROJECT,"selection":stat_sel,"interval":{"start":r(0,1),"end":r(1,25)},
        "origin":{"kind":"gap"},"original_source_pts":null,"signal_profile":SignalProfile::MonitorRgb8ToBt709Limited,
        "component_sha256":sha(1),"graph_sha256":sha(2),"monitor_rgba_sha256":sha(3),
        "statistics":{"y":levels,"cb":levels,"cr":levels}
    });
    app.accept_signal_statistics(&stat_req, stat_res).unwrap();
    run_once(&ctx, |ui| app.timeline_scope_controls(ui, &group, true));

    app.waiting = false;
    assert!(click_in(&ctx, "Mix peak review", |ui| {
        app.project_mix_peak_controls(ui, &group, SEQ)
    }));
    assert!(click_in(&ctx, "Measure mix peak", |ui| {
        app.project_mix_peak_controls(ui, &group, SEQ)
    }));
    let (mix_req, _) = port.pop();
    reset_idle(&mut app);
    let mix_in: mix_peak::Input = serde_json::from_value(mix_req.params.clone()).unwrap();
    let peak = Decibels::Finite {
        micro_db: -12_040_000,
    };
    let gain = gain_for(mix_in.target_centidbfs, &peak).unwrap().unwrap();
    let review = json!({
        "project_id":PROJECT,"sequence_id":mix_in.sequence_id,"revision":mix_in.revision,
        "range":mix_in.range,"target_centidbfs":mix_in.target_centidbfs,"sample_rate":SAMPLE_RATE,
        "samples_per_channel":96_000,"original_peak":peak,
        "prediction":{"gain_centidb":gain,"measured_peak":Decibels::Silence}
    });
    assert!(
        app.accept_mix_peak(review.clone(), &mix_req, Some("r1"))
            .is_err()
    );
    app.accept_mix_peak(review, &mix_req, None).unwrap();
    run_once(&ctx, |ui| app.project_mix_peak_controls(ui, &group, SEQ));

    app.waiting = false;
    assert!(click_in(&ctx, "Collection preview", |ui| {
        app.collection_preview_controls(ui, &group, SEQ)
    }));
    assert!(click_in(&ctx, "Verify registered file contents", |ui| {
        app.collection_preview_controls(ui, &group, SEQ)
    }));
    let (pkg_req, _) = port.pop();
    assert_eq!(pkg_req.command.id, package_plan::COMMAND);
    let issues: Vec<Value> = [
        "unavailable",
        "source_changed",
        "unsupported_dependency",
        "byte_budget",
    ]
    .into_iter()
    .map(|reason| json!({"clip_id":CLIP_1,"source_binding_id":SOURCE,"reason":reason}))
    .collect();
    let preview = json!({
        "project_id":PROJECT,"sequence_id":SEQ,"revision":"2","scope":"direct_registered_whole_files",
        "sources":[{"asset_id":ASSET_ID,"registered_bytes":"1024","registered_sha256":sha(0xaa),"referenced_streams":[0]}],
        "generated_clip_count":1,"content_review":{"checked_bytes":"1024","issues":issues}
    });
    app.accept_collection_preview(preview.clone(), &pkg_req, None)
        .unwrap();
    run_once(&ctx, |ui| app.collection_preview_controls(ui, &group, SEQ));
    assert!(
        app.accept_collection_preview(preview, &pkg_req, Some("rcpt"))
            .is_err()
    );
}
