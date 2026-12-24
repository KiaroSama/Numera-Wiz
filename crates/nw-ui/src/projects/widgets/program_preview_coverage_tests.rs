//! Headless coverage tests for the program preview widget and interchange panels.

use super::*;
use crate::{
    NativePictureFrame, NativePictureMailbox,
    client::{CommandClient, DocumentReply, Reply, SaveReply},
    projects::feature_panels_tests::{
        A_TRACK, ASSET_ID, BIN, CLIP_1, PROJECT, SEQ, SOURCE, TICKET, V_TRACK, V_TRACK_2, boot,
        empty_page, r, reset_idle,
    },
};
#[cfg(not(target_arch = "wasm32"))]
use nw_domain::preview::native_wire::OpenRequest;
use nw_domain::preview::{
    FRAME_EXPORT_COMMAND, FrameOrigin, HEIGHT, PROGRAM_PLAYBACK_COMMAND, ProgramPreviewResolution,
    RGBA_BYTES, TimelineFrame, WIDTH,
};
use nw_domain::{
    commands::{Request, Response},
    download::InlineDocument,
    interchange::{EdlExport, MAX_BINARY_IMPORT_BASE64_BYTES, MAX_DOCUMENT_BYTES, MAX_OTIO_BYTES},
    projects::{EntityId, ProjectId, Revision, TrackKind, hash},
    time::{Rational, TimeRange},
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
struct PreviewPort {
    waiting: Mutex<VecDeque<(Request, Reply)>>,
    saved: Mutex<Vec<(InlineDocument, DocumentReply)>>,
    raw_enabled: bool,
    retained_enabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    raw_calls: Mutex<Vec<(OpenRequest, NativePictureMailbox)>>,
    #[cfg(not(target_arch = "wasm32"))]
    retained_calls: Mutex<Vec<(Request, Rational, bool, NativePictureMailbox)>>,
}

impl CommandClient for PreviewPort {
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
        self.raw_enabled
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn supports_retained_program(&self) -> bool {
        self.retained_enabled
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_native_picture(
        &self,
        req: OpenRequest,
        mailbox: NativePictureMailbox,
        _ctx: egui::Context,
    ) {
        self.raw_calls.lock().unwrap().push((req, mailbox));
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_retained_program(
        &self,
        cap: Request,
        rate: Rational,
        audio: bool,
        mailbox: NativePictureMailbox,
        _ctx: egui::Context,
    ) {
        self.retained_calls
            .lock()
            .unwrap()
            .push((cap, rate, audio, mailbox));
    }
}

impl PreviewPort {
    fn pop(&self) -> (Request, Reply) {
        self.waiting.lock().unwrap().pop_front().expect("pending")
    }
    fn ok(&self, result: Value) -> Request {
        let (req, rep) = self.pop();
        rep(Ok(Response::success(&req.request_id, result)));
        req
    }
    fn drain_len(&self) -> usize {
        self.waiting.lock().unwrap().len()
    }
    fn drain_commands(&self) -> Vec<String> {
        self.waiting
            .lock()
            .unwrap()
            .drain(..)
            .map(|(req, _)| req.command.id)
            .collect()
    }
}

pub(super) fn raw(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1200.0, 3200.0),
        )),
        focused: true,
        events,
        ..Default::default()
    }
}

pub(super) fn find_text(
    shapes: &[egui::epaint::ClippedShape],
    needle: &str,
    exact: bool,
) -> Option<egui::Rect> {
    for clipped in shapes {
        match &clipped.shape {
            egui::epaint::Shape::Text(text)
                if if exact {
                    text.galley.text() == needle
                } else {
                    text.galley.text().contains(needle)
                } =>
            {
                return Some(text.galley.rect.translate(text.pos.to_vec2()));
            }
            egui::epaint::Shape::Vec(kids) => {
                for kid in kids {
                    let wrapped = egui::epaint::ClippedShape {
                        clip_rect: clipped.clip_rect,
                        shape: kid.clone(),
                        transform_after_tessellation: clipped.transform_after_tessellation,
                    };
                    if let Some(rect) = find_text(std::slice::from_ref(&wrapped), needle, exact) {
                        return Some(rect);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

pub(super) fn render(
    ctx: &egui::Context,
    mut draw: impl FnMut(&mut egui::Ui),
) -> Vec<egui::epaint::ClippedShape> {
    let out = ctx.run_ui(raw(Vec::new()), &mut draw);
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    shapes
}

fn click(ctx: &egui::Context, label: &str, draw: impl FnMut(&mut egui::Ui)) -> bool {
    click_in_rect(ctx, label, egui::vec2(1200.0, 3200.0), draw)
}

fn click_tall(ctx: &egui::Context, label: &str, draw: impl FnMut(&mut egui::Ui)) -> bool {
    click_in_rect(ctx, label, egui::vec2(1200.0, 200_000.0), draw)
}

fn click_in_rect(
    ctx: &egui::Context,
    label: &str,
    size: egui::Vec2,
    mut draw: impl FnMut(&mut egui::Ui),
) -> bool {
    let input = |events| egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        focused: true,
        events,
        ..Default::default()
    };
    let out = ctx.run_ui(input(Vec::new()), &mut draw);
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    let Some(rect) = find_text(&shapes, label, true) else {
        return false;
    };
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
        ctx.run_ui(input(ev), &mut draw)
            .drop_without_applying_deltas();
    }
    ctx.run_ui(input(Vec::new()), &mut draw)
        .drop_without_applying_deltas();
    true
}

fn boot_preview(port: Arc<PreviewPort>) -> (egui::Context, WizApp, Group) {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let mut app = WizApp::with_context(&ctx, port.clone(), "preview-cov".into());
    port.ok(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    port.ok(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);

    let (_, _, group) = boot(Arc::new(
        crate::projects::feature_panels_tests::PanelPort::default(),
    ));
    app.projects.active = true;
    app.projects.generation = 1;
    app.projects.group = Some(Arc::new(group.clone()));
    app.projects.forms.preview_at = ExactForm::new("0", "1");
    let _ = (
        ASSET_ID, BIN, CLIP_1, V_TRACK_2, A_TRACK, TICKET, SOURCE, V_TRACK,
    );
    (ctx, app, group)
}

fn mutate_or_pop_cmd(app: &mut WizApp, port: &PreviewPort, ctx: &egui::Context) -> Request {
    let (req, rep) = port.pop();
    if req.command.id == "access.replay_scope.create" {
        rep(Ok(Response::success(
            &req.request_id,
            json!({"replay_scope":"AAAA.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}),
        )));
        app.receive(ctx);
        let (next, _) = port.pop();
        reset_idle(app);
        return next;
    }
    reset_idle(app);
    req
}

#[test]
fn prepare_selection_resolution_and_raw_native_guards() {
    let port = Arc::new(PreviewPort {
        raw_enabled: true,
        retained_enabled: true,
        ..Default::default()
    });
    let (ctx, mut app, mut group) = boot_preview(port.clone());

    // Missing sequence errors on both selection and raw native preparation.
    let mut no_seq = group.clone();
    no_seq.sequence = None;
    assert!(
        app.prepare_program_selection(&no_seq, SEQ, group.view.range)
            .is_err()
    );
    #[cfg(not(target_arch = "wasm32"))]
    {
        assert!(app.prepare_raw_native_picture(&no_seq, SEQ, true).is_err());
        app.start_retained_native_picture(&no_seq, SEQ, &ctx);
        assert!(app.error.is_none());
    }

    // Setting same resolution does not bump generation; changing stops playback.
    let gen0 = app.projects.program_generation;
    app.set_program_resolution(ProgramPreviewResolution::Compact);
    assert_eq!(app.projects.program_generation, gen0);
    app.set_program_resolution(ProgramPreviewResolution::Hd720p);
    assert!(app.projects.program_generation > gen0);
    assert_eq!(
        app.prepare_program_selection(&group, SEQ, group.view.range)
            .unwrap()
            .resolution,
        ProgramPreviewResolution::Hd720p
    );

    // Invalid sequence_id / revision and Hd720p >2s range errors.
    assert!(
        app.prepare_program_selection(&group, "not-a-uuid", group.view.range)
            .is_err()
    );
    let mut bad_rev = group.clone();
    bad_rev.key.revision = "oops".into();
    assert!(
        app.prepare_program_selection(&bad_rev, SEQ, group.view.range)
            .is_err()
    );
    let long_range = TimeRange {
        start: r(0, 1),
        end: r(5, 1),
    };
    assert!(
        app.prepare_program_selection(&group, SEQ, long_range)
            .is_err()
    );

    #[cfg(not(target_arch = "wasm32"))]
    {
        // Zero sample rate fails.
        let mut zero_sr = group.clone();
        zero_sr.sequence.as_mut().unwrap().settings.sample_rate = 0;
        assert!(
            app.prepare_raw_native_picture(&zero_sr, SEQ, false)
                .is_err()
        );

        // visible = true uses view range directly and returns None start.
        let (req, start) = app.prepare_raw_native_picture(&group, SEQ, true).unwrap();
        assert!(start.is_none());
        assert_eq!((req.width, req.height), (1280, 720));

        // visible = false with audio off uses sequence sample rate directly.
        app.projects.forms.native_preview_sound = false;
        let (req_no_audio, start_no_audio) =
            app.prepare_raw_native_picture(&group, SEQ, false).unwrap();
        assert_eq!(start_no_audio, Some(r(0, 1)));
        assert!(!req_no_audio.audio);

        // visible = false with audio on and non-48k sample rate computes common grid.
        group.sequence.as_mut().unwrap().settings.sample_rate = 44_100;
        app.projects.forms.native_preview_sound = true;
        let (req_44k, _) = app.prepare_raw_native_picture(&group, SEQ, false).unwrap();
        assert!(req_44k.audio);

        // Invalid preview_at fails when visible = false.
        app.projects.forms.preview_at = ExactForm::new("bad", "1");
        assert!(app.prepare_raw_native_picture(&group, SEQ, false).is_err());
        app.projects.forms.preview_at = ExactForm::new("0", "1");

        // Retained timing error (> 10 minutes or off-grid) and Hd720p selection error (>2s).
        let mut bad_timing = group.clone();
        bad_timing.view.range = TimeRange {
            start: r(0, 1),
            end: r(700, 1),
        };
        app.start_retained_native_picture(&bad_timing, SEQ, &ctx);
        assert!(app.error.take().is_some());

        let mut too_long_hd = group.clone();
        too_long_hd.view.range = TimeRange {
            start: r(0, 1),
            end: r(4, 1),
        };
        app.start_retained_native_picture(&too_long_hd, SEQ, &ctx);
        assert!(app.error.take().is_some());

        // Exhausted request sequence causes new_request to return None without panicking.
        let prev_seq = app.sequence;
        app.sequence = u64::MAX;
        app.start_retained_native_picture(&group, SEQ, &ctx);
        assert!(port.retained_calls.lock().unwrap().is_empty());
        assert!(app.error.take().is_some());
        app.sequence = prev_seq;

        // Valid retained start captures command and sets active mailbox.
        group.sequence.as_mut().unwrap().settings.sample_rate = 48_000;
        app.start_retained_native_picture(&group, SEQ, &ctx);
        let calls = port.retained_calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0.command.id, PROGRAM_PLAYBACK_COMMAND);
        assert!(calls[0].3.display_allowed() || !calls[0].3.cancelled());
        drop(calls);
        assert!(
            app.projects
                .native_picture
                .as_ref()
                .is_some_and(|v| v.active)
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_picture_mailbox_lifecycle_and_resolution_combo() {
    let port = Arc::new(PreviewPort {
        raw_enabled: true,
        retained_enabled: false,
        ..Default::default()
    });
    let (ctx, mut app, group) = boot_preview(port.clone());

    // Open Timeline frame section and switch resolution via ComboBox.
    assert!(click(&ctx, "Timeline frame", |ui| app
        .timeline_preview(ui, &group)));
    assert!(click(&ctx, "Compact (320 × 180)", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(click(&ctx, "720p (1280 × 720)", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert_eq!(
        app.projects.forms.program_resolution,
        ProgramPreviewResolution::Hd720p
    );
    assert!(click(&ctx, "720p (1280 × 720)", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(click(&ctx, "Compact (320 × 180)", |ui| {
        app.timeline_preview(ui, &group)
    }));

    // Start raw native playback via "Play timeline window".
    assert!(click(&ctx, "Play timeline window", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let (_, mailbox) = port.raw_calls.lock().unwrap().pop().expect("raw call");
    let shapes = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert!(find_text(&shapes, "Preparing picture...", false).is_some());

    // Valid first frame creates texture; second frame updates existing texture.
    mailbox.publish(NativePictureFrame {
        width: 320,
        height: 180,
        at: r(0, 1),
        rgba: vec![64; 320 * 180 * 4],
    });
    let shapes = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert!(find_text(&shapes, "Sequence time 0/1 s", false).is_some());

    mailbox.publish(NativePictureFrame {
        width: 320,
        height: 180,
        at: r(1, 25),
        rgba: vec![192; 320 * 180 * 4],
    });
    let shapes = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert!(find_text(&shapes, "Sequence time 1/25 s", false).is_some());

    // Expired display deadline clears displayed picture.
    mailbox.set_display_deadline(Instant::now() - Duration::from_secs(1));
    let _ = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert!(
        app.projects
            .native_picture
            .as_ref()
            .is_some_and(|v| v.picture.is_none())
    );

    // Mismatched raster cancels mailbox, clears active, and reports error.
    let mailbox_bad = mailbox.clone();
    mailbox_bad.set_display_deadline(Instant::now() + Duration::from_secs(30));
    mailbox_bad.publish(NativePictureFrame {
        width: 10,
        height: 10,
        at: r(2, 25),
        rgba: vec![0; 10 * 10 * 4],
    });
    let _ = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert!(
        app.error
            .take()
            .is_some_and(|msg| msg.contains("selected raster"))
    );
    assert!(
        app.projects
            .native_picture
            .as_ref()
            .is_some_and(|v| !v.active)
    );

    // Play visible range via raw path, then finish with Err outcome.
    assert!(click(&ctx, "Play visible range", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let (visible_req, visible_mb) = port.raw_calls.lock().unwrap().pop().expect("visible call");
    assert_eq!(visible_req.range, group.view.range);
    visible_mb.finish(Err("decode exploded".into()));
    let _ = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert_eq!(app.error.take().as_deref(), Some("decode exploded"));

    // Start again and stop playback via UI button.
    assert!(click(&ctx, "Play timeline window", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let (_, stop_mb) = port.raw_calls.lock().unwrap().pop().expect("stop call");
    assert!(click(&ctx, "Stop playback", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(stop_mb.cancelled());

    // Changing preview_at drops stale requested_time native picture view.
    assert!(click(&ctx, "Play timeline window", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let _ = port.raw_calls.lock().unwrap().pop();
    app.projects.forms.preview_at = ExactForm::new("1", "1");
    let _ = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert!(app.projects.native_picture.is_none());

    // Error branch when prepare_raw_native_picture fails during Play click.
    let mut bad_group = group.clone();
    bad_group.sequence.as_mut().unwrap().settings.sample_rate = 0;
    assert!(click(&ctx, "Play timeline window", |ui| {
        app.timeline_preview(ui, &bad_group)
    }));
    assert!(app.error.take().is_some());

    // Retained-only client routes "Play visible range" to retained program path.
    let retained_port = Arc::new(PreviewPort {
        raw_enabled: false,
        retained_enabled: true,
        ..Default::default()
    });
    let (ctx2, mut app2, group2) = boot_preview(retained_port.clone());
    assert!(click(&ctx2, "Timeline frame", |ui| {
        app2.timeline_preview(ui, &group2)
    }));
    assert!(click(&ctx2, "Play visible range", |ui| {
        app2.timeline_preview(ui, &group2)
    }));
    assert_eq!(retained_port.retained_calls.lock().unwrap().len(), 1);
}

#[test]
fn timeline_preview_decode_edl_and_track_exchange_branches() {
    let port = Arc::new(PreviewPort::default());
    let (ctx, mut app, mut group) = boot_preview(port.clone());

    // No sequence selected returns early without rendering Timeline frame.
    let mut no_seq = group.clone();
    no_seq.view.sequence = None;
    let shapes = render(&ctx, |ui| app.timeline_preview(ui, &no_seq));
    assert!(find_text(&shapes, "Timeline frame", false).is_none());

    // Open Timeline frame section with native_picture disabled (returns early).
    assert!(click(&ctx, "Timeline frame", |ui| app
        .timeline_preview(ui, &group)));
    let shapes = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert!(find_text(&shapes, "Play timeline window", false).is_none());

    // Invalid preview_at click surfaces parse error.
    app.projects.forms.preview_at = ExactForm::new("nope", "1");
    assert!(click(&ctx, "Decode timeline frame", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(app.error.take().is_some());

    // Valid Decode timeline frame + Previous frame / Next frame.
    app.projects.forms.preview_at = ExactForm::new("1", "25");
    assert!(click(&ctx, "Previous frame", |ui| app
        .timeline_preview(ui, &group)));
    let req = port.ok(serde_json::to_value(TimelineFrame {
        project_id: ProjectId::parse(PROJECT).unwrap(),
        sequence_id: EntityId::parse(SEQ).unwrap(),
        revision: Revision::parse("2").unwrap(),
        at: r(0, 1),
        origin: FrameOrigin::Gap {},
        width: WIDTH,
        height: HEIGHT,
        rgba_base64: STANDARD.encode(vec![90u8; RGBA_BYTES]),
    })
    .unwrap());
    assert_eq!(req.command.id, "timeline.preview_frame");
    app.receive(&ctx);
    assert!(app.projects.preview_frame.is_some());
    // Render both matching and non-matching preview_at to exercise texture display branch.
    let _ = render(&ctx, |ui| app.timeline_preview(ui, &group));
    app.projects.forms.preview_at = ExactForm::new("2", "25");
    let _ = render(&ctx, |ui| app.timeline_preview(ui, &group));

    // EDL export + Copy EDL + Copy reel map.
    assert!(click(&ctx, "Export picture track as EDL", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(click(&ctx, "Prepare cut list", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let edl_doc = "TITLE: NUMERA WIZ\nFCM: NON-DROP FRAME\n\n".to_string();
    let edl = EdlExport {
        project_id: ProjectId::parse(PROJECT).unwrap(),
        sequence_id: EntityId::parse(SEQ).unwrap(),
        track_id: EntityId::parse(V_TRACK).unwrap(),
        revision: Revision::parse("2").unwrap(),
        range: group.view.range,
        frames_per_second: 25,
        document_sha256: hash(edl_doc.as_bytes()),
        document: edl_doc,
        reels: Vec::new(),
    };
    let edl_req = port.ok(serde_json::to_value(&edl).unwrap());
    assert_eq!(edl_req.command.id, "interchange.edl.export");
    app.receive(&ctx);
    assert!(click(&ctx, "Copy EDL", |ui| app.timeline_preview(ui, &group)));
    assert!(click(&ctx, "Copy reel map", |ui| {
        app.timeline_preview(ui, &group)
    }));

    // EDL import: invalid JSON reels, oversize limit, valid empty reels, valid JSON reels.
    assert!(click(&ctx, "Import picture cut list", |ui| {
        app.timeline_preview(ui, &group)
    }));
    app.projects.forms.edl_document = "001 AX V C 00:00:00:00 00:00:01:00".into();
    app.projects.forms.edl_reels = "{bad json".into();
    assert!(click(&ctx, "Apply cut list", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(app.error.take().is_some());

    app.projects.forms.edl_document = "\u{200b}".repeat(MAX_DOCUMENT_BYTES / 3 + 1);
    app.projects.forms.edl_reels.clear();
    assert!(click_tall(&ctx, "Apply cut list", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert_eq!(
        app.error.take().as_deref(),
        Some("EDL input exceeds 16 KiB")
    );

    app.projects.forms.edl_document = "001 AX V C 00:00:00:00 00:00:01:00".into();
    app.projects.forms.edl_reels.clear();
    assert!(click(&ctx, "Apply cut list", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let req = mutate_or_pop_cmd(&mut app, &port, &ctx);
    assert_eq!(req.command.id, "interchange.edl.import");
    assert_eq!(req.params["reels"], json!([]));

    app.projects.forms.edl_reels = "[]".into();
    assert!(click(&ctx, "Apply cut list", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let req = mutate_or_pop_cmd(&mut app, &port, &ctx);
    assert_eq!(req.command.id, "interchange.edl.import");

    // Non-24/25/30 frame rate hides EDL import panel.
    group.sequence.as_mut().unwrap().settings.frame_rate = r(60, 1);
    let shapes = render(&ctx, |ui| app.timeline_preview(ui, &group));
    assert!(find_text(&shapes, "Import picture cut list", false).is_none());
    group.sequence.as_mut().unwrap().settings.frame_rate = r(25, 1);

    // Track exchange panels: text (OTIO) and binary (AAF) export + import branches.
    assert!(click(&ctx, "OpenTimelineIO", |ui| app
        .timeline_preview(ui, &group)));
    assert!(click(&ctx, "Prepare track export", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(
        port.drain_commands()
            .contains(&"interchange.otio.export".to_string())
    );
    reset_idle(&mut app);

    app.projects
        .forms
        .track_imports
        .insert(TrackExchange::Otio, ("{}".into(), "{bad".into()));
    assert!(click(&ctx, "Import at range start", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(app.error.take().is_some());

    app.projects.forms.track_imports.insert(
        TrackExchange::Otio,
        ("\u{200b}".repeat(MAX_OTIO_BYTES / 3 + 1), String::new()),
    );
    assert!(click_tall(&ctx, "Import at range start", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(app.error.take().is_some_and(|m| m.contains("size limit")));

    app.projects
        .forms
        .track_imports
        .insert(TrackExchange::Otio, ("{}".into(), String::new()));
    assert!(click(&ctx, "Import at range start", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let req = mutate_or_pop_cmd(&mut app, &port, &ctx);
    assert_eq!(req.command.id, "interchange.otio.import");
    assert!(req.params.get("document").is_some());

    // Collapse OTIO, open AAF binary panel, test oversize + valid document_base64 import.
    assert!(click(&ctx, "OpenTimelineIO", |ui| app
        .timeline_preview(ui, &group)));
    assert!(click(&ctx, "AAF", |ui| app.timeline_preview(ui, &group)));
    app.projects.forms.track_imports.insert(
        TrackExchange::Aaf,
        ("QUFB".into(), "\u{200b}".repeat(MAX_OTIO_BYTES / 3 + 1)),
    );
    assert!(click_tall(&ctx, "Import at range start", |ui| {
        app.timeline_preview(ui, &group)
    }));
    assert!(app.error.take().is_some_and(|m| m.contains("size limit")));
    let _ = MAX_BINARY_IMPORT_BASE64_BYTES;

    app.projects
        .forms
        .track_imports
        .insert(TrackExchange::Aaf, ("QUFB".into(), "[]".into()));
    assert!(click(&ctx, "Import at range start", |ui| {
        app.timeline_preview(ui, &group)
    }));
    let req = mutate_or_pop_cmd(&mut app, &port, &ctx);
    assert_eq!(req.command.id, "interchange.aaf.import");
    assert_eq!(req.params["document_base64"], "QUFB");
    let _ = (FRAME_EXPORT_COMMAND, TrackKind::Video, port.drain_len());
}
