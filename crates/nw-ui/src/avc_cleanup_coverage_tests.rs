//! Headless coverage tests for AVC video export, cleanup, chapters, and plan review.

use super::{
    Asset, AssetSummary, WizApp,
    client::{CommandClient, DocumentReply, InlineDocument, Reply, SaveReply},
    root_test_cases::Port,
    theme::{self, ThemeKind},
};
use eframe::egui;
use nw_domain::{
    chapters::WaveCue,
    commands::{Request, Response},
    execution::CleanupLimits,
    mux::{Preservation, Stream, StreamKind},
    plans::CollisionPolicy,
    views::PlanReview,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

const VALID_SCOPE: &str = "AAAA.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const VALID_GPU_UUID: &str = "GPU-8932f937-d72c-4106-c12f-20bd9faed9f6";

pub(super) fn sha(b: &str) -> String {
    b.repeat(32)
}

pub(super) fn empty_page(snapshot: &str, projection: &str) -> Value {
    json!({"schema_version":1,"project_revision":null,"snapshot_id":snapshot,"snapshot_expires_at":"30","projection":projection,"items":[],"next_cursor":null,"event_cursor":null,"total_count":0,"count_accuracy":"exact"})
}

fn raw_input(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1440.0, 4000.0),
        )),
        events,
        ..egui::RawInput::default()
    }
}

fn click_event(pos: egui::Pos2) -> Vec<egui::Event> {
    let b = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(pos), b(true), b(false)]
}

fn search(shape: &egui::Shape, needle: &str, exact: bool) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(t) => {
            let txt = t.galley.text();
            (if exact {
                txt == needle
            } else {
                txt.contains(needle)
            })
            .then(|| t.pos + t.galley.size() * 0.5)
        }
        egui::Shape::Vec(cs) => cs.iter().find_map(|c| search(c, needle, exact)),
        _ => None,
    }
}

pub(super) fn find(
    s: &[egui::epaint::ClippedShape],
    needle: &str,
    exact: bool,
) -> Option<egui::Pos2> {
    s.iter()
        .find_map(|c| search(&c.shape, needle, exact).filter(|p| c.clip_rect.contains(*p)))
}

pub(super) fn render(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    mut draw: impl FnMut(&mut egui::Ui),
) -> Vec<egui::epaint::ClippedShape> {
    let out = ctx.run_ui(raw_input(events), |ui| {
        egui::CentralPanel::default().show(ui, |ui| draw(ui));
    });
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    shapes
}

pub(super) fn click(
    ctx: &egui::Context,
    label: &str,
    exact: bool,
    mut draw: impl FnMut(&mut egui::Ui),
) -> bool {
    let _ = render(ctx, vec![], &mut draw);
    let shapes = render(ctx, vec![], &mut draw);
    let Some(pos) = find(&shapes, label, exact) else {
        return false;
    };
    let _ = render(ctx, click_event(pos), &mut draw);
    true
}

pub(super) fn click_all(
    ctx: &egui::Context,
    labels: &[(&str, bool)],
    mut draw: impl FnMut(&mut egui::Ui),
) {
    for &(label, exact) in labels {
        let _ = click(ctx, label, exact, &mut draw);
    }
}

pub(super) fn type_at(
    ctx: &egui::Context,
    pos: egui::Pos2,
    text: &str,
    mut draw: impl FnMut(&mut egui::Ui),
) {
    let key = |k, m| egui::Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: m,
    };
    let _ = render(ctx, click_event(pos), &mut draw);
    let ev = vec![
        key(egui::Key::A, egui::Modifiers::COMMAND),
        key(egui::Key::Backspace, egui::Modifiers::NONE),
        egui::Event::Text(text.into()),
    ];
    let _ = render(ctx, ev, &mut draw);
    let _ = render(
        ctx,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        &mut draw,
    );
}

fn boot() -> (egui::Context, Arc<Port>, WizApp) {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "cov-b2".into());
    app.studio_mode = super::filmcraft_dock::StudioMode::ImportTools;
    port.complete(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    port.complete(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);
    (ctx, port, app)
}

fn st(i: u32, kind: StreamKind, codec: &str, tags: &[(&str, &str)], disp: &[&str]) -> Stream {
    Stream {
        index: i,
        kind,
        codec: codec.into(),
        tags: tags
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect(),
        dispositions: disp.iter().map(|d| (*d).into()).collect(),
    }
}

fn media_asset(id: &str, format: &str, codec: &str, with_chapters: bool) -> Arc<Asset> {
    let ch = if with_chapters {
        json!([{"time_base":"1/1000","start":0,"end":6000,"tags":{"title":"Opening"}}])
    } else {
        json!([])
    };
    let v = json!({"width":1920,"height":1080,"pix_fmt":"yuv420p","color_range":"tv","sample_aspect_ratio":"1:1","r_frame_rate":"24000/1001","duration":"12.0"});
    let a =
        json!({"sample_fmt":"s16","channels":2,"channel_layout":"stereo","sample_rate":"48000"});
    let streams = [
        st(
            0,
            StreamKind::Video,
            codec,
            &[("language", "und")],
            &["default"],
        ),
        st(
            1,
            StreamKind::Audio,
            "pcm_s16le",
            &[("language", "eng"), ("title", "Main")],
            &["default"],
        ),
        st(
            2,
            StreamKind::Subtitle,
            "subrip",
            &[("language", "fas")],
            &[],
        ),
    ];
    Arc::new(serde_json::from_value(json!({"source_object":null,"id":id,"creator":"cov-b2","display_name":format!("{id}.mkv"),"identity":{"path":format!("/cov-b2/{id}.mkv"),"bytes":"2097152","sha256":sha("ab")},"probe":{"probe_timeout":{"mode":"finite","seconds":60},"stream_details":{"0":v,"1":a,"2":{"duration":"12.0"}},"streams":streams,"format":format,"container_duration":{"num":"12","den":"1"},"global_tags":{"encoder":"fixture"},"chapters":ch,"verification_scope":"Cov B2 fixture"}})).unwrap())
}

#[derive(Default)]
struct DocClient {
    waiting: Mutex<VecDeque<(Request, Reply)>>,
    doc: Mutex<Option<(InlineDocument, DocumentReply)>>,
}

impl CommandClient for DocClient {
    fn send(&self, request: Request, reply: Reply) {
        self.waiting.lock().unwrap().push_back((request, reply));
    }
    fn save_artifact(
        &self,
        _m: nw_domain::artifacts::ArtifactManifest,
        _d: Option<String>,
        _c: Arc<nw_domain::download::SaveControl>,
        reply: SaveReply,
    ) {
        reply(Err("unused".into()));
    }
    fn save_inline_document(&self, document: InlineDocument, reply: DocumentReply) {
        *self.doc.lock().unwrap() = Some((document, reply));
    }
    fn choose_media(&self, reply: Reply) {
        reply(Err("cancelled".into()));
    }
}

impl DocClient {
    fn complete(&self, result: Value) -> Request {
        let (req, reply) = self.waiting.lock().unwrap().pop_front().unwrap();
        reply(Ok(Response::success(&req.request_id, result)));
        req
    }
    fn complete_doc(&self, res: Result<String, String>) -> InlineDocument {
        let (doc, reply) = self.doc.lock().unwrap().take().unwrap();
        reply(res);
        doc
    }
}

fn base_plan(asset: &Asset) -> PlanReview {
    let mut map = serde_json::Map::new();
    let part_a = json!({
        "cover_add": {"image_asset_id":"cov-1","image_sha256":sha("22"),"output_index":3,"format":"png","filename":"poster.png","mime_type":"image/png"},
        "cover_edit": {"operation":"remove","stream_index":3},
        "video_signaling": {"source_range":"limited","patch":{"mode":"signal_only","stream_index":0,"range":"full"}},
        "video_sample_aspect_ratio": {"source_sample_aspect_ratio":{"num":"1","den":"1"},"patch":{"mode":"signal_sample_aspect_ratio","stream_index":0,"sample_aspect_ratio":{"num":"4","den":"3"}}},
        "avc_export": {"video_stream":0,"container":"matroska","codec":"h264","bitrate":{"average_kbps":2400,"mode":"strict_size"},"preset":"fast","audio":{"kind":"aac","stream_index":1,"bitrate_kbps":192},"picture":{"crop":{"width":1280,"height":720,"x":10,"y":20},"resize":{"width":640,"height":360,"aspect":"fit"}}},
        "video_retime": {"video_stream":0,"range":{"start":{"num":"1","den":"1"},"end":{"num":"5","den":"1"}},"tempo_hundredths":200,"reverse":true,"input_clock_ms":[0,40,80,120]},
        "media_join": [{"position":0,"asset_id":asset.id,"duration":{"num":"2","den":"1"},"offset":{"num":"0","den":"1"}},{"position":1,"asset_id":"missing-id","duration":{"num":"2","den":"1"},"offset":{"num":"2","den":"1"}}],
        "audio_edit": {"stream_index":1,"source_samples":96000,"sample_rate":48000,"channel_layout":"stereo","channels":2,"pieces":[{"start_sample":0,"end_sample":48000,"tempo_hundredths":150,"reverse":true}]},
        "subtitle_burn": {"video_stream":0,"embedded_subtitle_stream":2,"external_subtitle_asset":"ext-srt","audio":{"kind":"copy_all"},"color":{"kind":"tone_map_bt709","peak_nits":1200},"quality":"lossless_ffv1","font_sha256":sha("dd")},
        "audio_normalization": [{"request":{"stream_index":1,"settings":{"integrated_centi_lufs":-1400,"true_peak_centi_dbtp":-100,"range_centi_lu":1100}},"measurement":{"integrated_centi_lufs":-1900,"true_peak_centi_dbtp":-200,"range_centi_lu":600,"gate_centi_lufs":-2900}}],
        "added_tracks": [{"input_slot":1,"source_id":"trk-src","source_sha256":sha("ee"),"first_output_index":4,"streams":[asset.probe.streams[1]]}],
        "source_probe_timeout": {"mode":"finite","seconds":45},
        "execution_limits": CleanupLimits::default(),
        "file_times": {"mode":"new"}
    });
    let part_b = json!({
        "schema_version": 1, "output_collision_policy": "replace_reviewed", "required_rights": null, "rights_redacted": false,
        "id": "plan-b2-01", "hash": sha("12"), "source": AssetSummary::from(asset), "source_sha256": asset.identity.sha256,
        "ffmpeg": {"file_name":"ffmpeg.exe","bytes":"4096","sha256":sha("34")}, "ffprobe": {"file_name":"ffprobe.exe","bytes":"4096","sha256":sha("56")},
        "source_path": asset.identity.path, "output_name": "out.mkv", "output_path": "/cov-b2/out.mkv",
        "resolution": {
            "action": "remux",
            "streams": [st(0, StreamKind::Video, "h264", &[], &[]), st(1, StreamKind::Audio, "pcm_s16le", &[], &["default", "forced"]), st(2, StreamKind::Subtitle, "subrip", &[], &[])],
            "outcomes": [{"source_index":0,"output_index":0,"reason":"Keep"},{"source_index":2,"output_index":null,"reason":"Drop"}],
            "reasons": ["Encode requested"], "warnings": ["Check output overwrite"], "preservation": Preservation::default(),
            "metadata_patch": {"target":{"scope":"stream","index":1},"set":{"title":"Clean"},"remove":["encoder"]},
            "chapter_import": {"chapters":[{"time_base":{"num":"1","den":"1000"},"start_ticks":"0","end_ticks":"4000","tags":{"title":"Intro"}}],"global_tags":{"album":"Cov"}}
        },
        "argv_template": ["ffmpeg", "-i", "in.mkv", "out.mkv"], "created_at": "100", "expires_at": "900",
        "verification_scope": "B2 verification", "policy_revision": 1, "effective_actions": []
    });
    map.extend(part_a.as_object().unwrap().clone());
    map.extend(part_b.as_object().unwrap().clone());
    serde_json::from_value(Value::Object(map)).unwrap()
}

#[test]
fn avc_export_drives_codecs_rate_modes_presets_audio_and_submits_reviews() {
    let (ctx, port, mut app) = boot();
    let mut asset = media_asset("avc-1", "matroska,webm", "h264", false);
    Arc::make_mut(&mut asset)
        .probe
        .streams
        .push(st(3, StreamKind::Video, "h264", &[], &[]));
    app.select_asset(&asset, &ctx);
    app.output = "/cov-b2/out.mkv".into();

    let mut pic_only = asset.as_ref().clone();
    pic_only.probe.streams = vec![st(0, StreamKind::Video, "h264", &[], &["attached_pic"])];
    let shapes = render(&ctx, vec![], |ui| app.avc_export_panel(ui, &pic_only));
    assert!(find(&shapes, "Encode video", false).is_none());

    click_all(
        &ctx,
        &[
            ("Encode video", false),
            ("Picture 0", true),
            ("Picture 3", true),
            ("Quality CRF", true),
            ("Bitrate with peak cap", true),
            ("Balanced", true),
            ("Fast", true),
            ("No audio", true),
            ("Audio 1", true),
            ("Auto GPU (Fastest)", true),
            ("VP9", true),
        ],
        |ui| app.avc_export_panel(ui, &asset),
    );
    assert!(click(&ctx, "Review video export", true, |ui| {
        app.avc_export_panel(ui, &asset)
    }));
    let req = port.complete(json!({}));
    assert_eq!(req.command.id, "media.encode");
    assert_eq!(req.params["settings"]["codec"], "vp9");
    assert_eq!(req.params["settings"]["bitrate"]["mode"], "strict_size");
    assert_eq!(req.params["settings"]["compute"]["mode"], "gpu_auto");
    assert_eq!(req.params["settings"]["audio"]["kind"], "aac");
    app.receive(&ctx);

    app.output = "/cov-b2/out.mp4".into();
    click_all(
        &ctx,
        &[
            ("CPU only", true),
            ("MPEG-4", true),
            ("Bitrate with peak cap", true),
            ("Quantizer", true),
        ],
        |ui| app.avc_export_panel(ui, &asset),
    );
    assert!(click(&ctx, "Review video export", true, |ui| {
        app.avc_export_panel(ui, &asset)
    }));
    let req = port.complete(json!({}));
    assert_eq!(req.params["settings"]["container"], "mp4");
    assert_eq!(req.params["settings"]["codec"], "mpeg4");
    assert!(req.params["settings"]["quantizer"].is_u64());
    assert_eq!(req.params["settings"]["compute"]["mode"], "cpu_only");
    app.receive(&ctx);
}

#[test]
fn avc_export_drives_nvidia_profiles_av1_qindex_and_verified_mirrors() {
    let (ctx, port, mut app) = boot();
    let h264 = media_asset("nv-h264", "matroska", "h264", false);
    let av1 = media_asset("nv-av1", "matroska", "av1", false);
    app.select_asset(&h264, &ctx);
    app.output = "/cov-b2/nv.mkv".into();

    click_all(
        &ctx,
        &[
            ("Encode video", false),
            ("Require NVIDIA", true),
            ("Mirror horizontally", true),
        ],
        |ui| app.avc_export_panel(ui, &h264),
    );
    let _ = render(&ctx, vec![], |ui| app.avc_export_panel(ui, &h264));
    let shapes = render(&ctx, vec![], |ui| app.avc_export_panel(ui, &h264));
    if let Some(pos) = find(&shapes, "NVIDIA GPU UUID", false) {
        type_at(&ctx, pos + egui::vec2(140.0, 0.0), VALID_GPU_UUID, |ui| {
            app.avc_export_panel(ui, &h264)
        });
    }
    let shapes = render(&ctx, vec![], |ui| app.avc_export_panel(ui, &h264));
    if find(&shapes, VALID_GPU_UUID, false).is_some()
        && click(&ctx, "Review video export", true, |ui| {
            app.avc_export_panel(ui, &h264)
        })
    {
        assert_eq!(
            port.complete(json!({})).params["settings"]["compute"]["mode"],
            "gpu_required"
        );
        app.receive(&ctx);
    }

    app.select_asset(&av1, &ctx);
    click_all(
        &ctx,
        &[("Require NVIDIA", true), ("AV1 Main 8-bit", true)],
        |ui| app.avc_export_panel(ui, &av1),
    );
    let shapes = render(&ctx, vec![], |ui| app.avc_export_panel(ui, &av1));
    if let Some(pos) = find(&shapes, "AV1 qindex", false) {
        let mut target = pos + egui::vec2(130.0, 0.0);
        type_at(&ctx, target, "999", |ui| app.avc_export_panel(ui, &av1));
        if find(
            &render(&ctx, vec![], |ui| app.avc_export_panel(ui, &av1)),
            "0 through 255",
            false,
        )
        .is_none()
        {
            target = pos + egui::vec2(95.0, 0.0);
            type_at(&ctx, target, "999", |ui| app.avc_export_panel(ui, &av1));
        }
        assert!(
            find(
                &render(&ctx, vec![], |ui| app.avc_export_panel(ui, &av1)),
                "0 through 255",
                false
            )
            .is_some()
        );
        type_at(&ctx, target, "120", |ui| app.avc_export_panel(ui, &av1));
    }
    click_all(
        &ctx,
        &[
            ("AV1 Main 10-bit", true),
            ("HEVC Main 8-bit", true),
            ("HEVC Main 10-bit", true),
            ("H.264 with CUDA clockwise rotation", true),
        ],
        |ui| app.avc_export_panel(ui, &av1),
    );

    app.select_asset(&h264, &ctx);
    click_all(
        &ctx,
        &[
            ("Verified CPU mirror", true),
            ("Verified NVIDIA mirror", true),
        ],
        |ui| app.avc_export_panel(ui, &h264),
    );
    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        let _ = render(&ctx, vec![], |ui| app.avc_export_panel(ui, &h264));
    }
}

#[test]
fn avc_export_drives_crop_rotation_resize_look_denoise_and_detail() {
    let (ctx, _port, mut app) = boot();
    let asset = media_asset("avc-xf", "matroska", "h264", false);
    app.select_asset(&asset, &ctx);
    app.output = "/cov-b2/xf.mkv".into();

    click_all(
        &ctx,
        &[
            ("Encode video", false),
            ("Transform the picture", true),
            ("Crop", true),
            ("No rotation", true),
            ("90° clockwise", true),
            ("Flip horizontally", true),
            ("Flip vertically", true),
            ("Resize", true),
            ("Square pixels", true),
            ("Fit with padding", true),
            ("Adjust color and detail", true),
        ],
        |ui| app.avc_export_panel(ui, &asset),
    );
    let shapes = render(&ctx, vec![], |ui| app.avc_export_panel(ui, &asset));
    if let Some(pos) = find(&shapes, "Brightness", false) {
        type_at(&ctx, pos + egui::vec2(52.0, 0.0), "1/0", |ui| {
            app.avc_export_panel(ui, &asset)
        });
        type_at(&ctx, pos + egui::vec2(52.0, 0.0), "1/16", |ui| {
            app.avc_export_panel(ui, &asset)
        });
    }
    click_all(
        &ctx,
        &[
            ("Grayscale", true),
            ("Denoise off", true),
            ("Medium", true),
            ("Detail unchanged", true),
            ("Sharpen Light", true),
            ("Adjust color and detail", true),
            ("Transform the picture", true),
        ],
        |ui| app.avc_export_panel(ui, &asset),
    );
}

#[test]
fn cleanup_selectors_patches_pagination_metadata_wave_cues_and_deadlines() {
    let (ctx, port, mut app) = boot();
    let mut asset = media_asset("cln-1", "wav", "h264", false);
    for i in 3..68 {
        Arc::make_mut(&mut asset).probe.streams.push(st(
            i,
            StreamKind::Audio,
            "aac",
            &[("language", "eng")],
            &[],
        ));
    }
    app.select_asset(&asset, &ctx);
    app.output = "/cov-b2/clean.mkv".into();

    for mode in 0..=6 {
        app.audio_mode = mode;
        app.audio_values = match mode {
            2 | 6 => "eng, fas",
            3 | 5 => "0, 1",
            _ => "Commentary\nMain",
        }
        .into();
        assert!(app.normalized_intent().is_ok());
    }
    app.audio_mode = 3;
    app.audio_values = "bad".into();
    assert!(app.normalized_intent().is_err());
    app.review_cleanup(&ctx);
    assert!(app.error.take().is_some());
    app.audio_mode = 0;
    app.audio_values.clear();

    app.cleanup_collision = CollisionPolicy::ReplaceReviewed;
    app.review_cleanup(&ctx);
    let req = port.complete(json!({}));
    assert_eq!(req.command.id, "streams.clean");
    assert_eq!(req.params["overwrite"], "replace_reviewed");
    app.receive(&ctx);

    app.output.clear();
    app.review_cleanup(&ctx);
    assert!(app.request_idle());
    app.output = "/cov-b2/clean.mkv".into();
    app.batch.open = true;
    app.review_cleanup(&ctx);
    assert!(app.request_idle());
    app.batch.open = false;

    app.wave_cues = Some(nw_domain::chapters::WaveCueInventory {
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        sample_rate_hz: 48_000,
        cues: vec![WaveCue {
            id: 1,
            sample_offset: 100,
            sample_count: Some(200),
            label: Some("Cue A".into()),
        }],
    });
    assert!(click(&ctx, "Next streams", true, |ui| app.cleanup(ui, &asset)));
    assert_eq!(app.stream_page, 1);
    assert!(click(&ctx, "Previous streams", true, |ui| app.cleanup(ui, &asset)));
    assert_eq!(app.stream_page, 0);
    let _ = click(&ctx, "WAVE cues", false, |ui| app.cleanup(ui, &asset));
    assert!(click(&ctx, "Read cue metadata", true, |ui| app
        .cleanup(ui, &asset)));
    let _ = port.complete(
        json!({"asset_id":asset.id,"source_sha256":asset.identity.sha256,"sample_rate_hz":48000,"cues":[]}),
    );
    app.receive(&ctx);
    let _ = click(&ctx, "Language and title edits", false, |ui| {
        app.cleanup(ui, &asset)
    });
    let _ = click(&ctx, "Add tag rule", true, |ui| app.cleanup(ui, &asset));
    assert!(click(&ctx, "Selection report", true, |ui| app.cleanup(ui, &asset)));
    let _ = port.complete(
        json!({"files":[],"unique_streams":[],"original_index_streams":[],"resolved_files":0,"skipped_files":0,"rejected_files":0,"scope":"ok"}),
    );
    app.receive(&ctx);
    app.selection_report = None;
    click_all(
        &ctx,
        &[
            ("Remove", true),
            ("Execution limits", false),
            ("Disabled", true),
            ("Metadata changes", false),
            ("Add tag edit", true),
            ("Add tag edit", true),
            ("Delete edit", true),
            ("Import chapters", false),
        ],
        |ui| app.cleanup(ui, &asset),
    );
}

#[test]
fn cleanup_chapters_exchange_save_retime_and_rejections() {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let client = Arc::new(DocClient::default());
    let mut app = WizApp::with_context(&ctx, client.clone(), "chap-b2".into());
    app.studio_mode = super::filmcraft_dock::StudioMode::ImportTools;
    client.complete(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    client.complete(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);
    let asset = media_asset("chap-1", "matroska", "h264", true);
    app.select_asset(&asset, &ctx);
    app.output = "/cov-b2/no-chap.mkv".into();

    let _ = click(&ctx, "Chapters", false, |ui| app.cleanup(ui, &asset));
    assert!(click(&ctx, "Read chapters", true, |ui| app.cleanup(ui, &asset)));
    assert_eq!(
        client
            .complete(json!({"asset_id":asset.id,"source_sha256":asset.identity.sha256,"chapters":[{"time_base":{"num":"1","den":"1000"},"start_ticks":"0","end_ticks":"5000","tags":{"title":"Part 1"}}]}))
            .command
            .id,
        "chapters.inspect"
    );
    app.receive(&ctx);

    let ffmeta = ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=5000\n";
    let ffmeta_sha = nw_domain::projects::hash(ffmeta.as_bytes());
    let _ = click(&ctx, "Include container tags in export", true, |ui| {
        app.cleanup(ui, &asset)
    });
    app.request_chapter_export(&asset, None, &ctx);
    let export_req = client.complete(
        json!({"asset_id":asset.id,"source_sha256":asset.identity.sha256,"ffmetadata":ffmeta,"sha256":ffmeta_sha}),
    );
    assert_eq!(export_req.command.id, "chapters.export");
    app.receive(&ctx);
    assert!(click(&ctx, "Copy FFmetadata", true, |ui| {
        app.cleanup(ui, &asset)
    }));
    app.save_chapter_document(&ctx);
    assert_eq!(
        client
            .complete_doc(Ok("/cov-b2/chapters.ffmetadata".into()))
            .bytes,
        ffmeta.as_bytes()
    );
    app.receive_chapter_save();
    assert!(
        app.chapter_exchange
            .save_notice()
            .unwrap()
            .contains("Saved FFmetadata")
    );

    app.save_chapter_document(&ctx);
    let _ = client.complete_doc(Err("disk full".into()));
    app.receive_chapter_save();
    assert_eq!(app.chapter_exchange.save_notice(), Some("disk full"));
    assert!(
        app.accept_chapter_exchange(&export_req, json!({}), Some("rcpt-1"))
            .is_err()
    );
    let bad = Request::query("chapters.unknown", json!({}));
    assert!(app.accept_chapter_exchange(&bad, json!({}), None).is_err());
    app.chapter_exchange.reset_source();
    assert!(app.chapter_exchange.save_notice().is_none());

    assert!(click(&ctx, "Review chapter removal", true, |ui| {
        app.cleanup(ui, &asset)
    }));
    assert_eq!(client.complete(json!({})).command.id, "chapters.remove");
    app.receive(&ctx);
}

#[test]
fn plan_review_renders_empty_all_optional_branches_and_submits() {
    let (ctx, port, mut app) = boot();
    let asset = media_asset("plan-b2", "matroska", "h264", false);
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.select_asset(&asset, &ctx);
    assert!(
        find(
            &render(&ctx, vec![], |ui| app.plan_panel(ui)),
            "Pick streams",
            false
        )
        .is_some()
    );

    app.intent.disposition_patches.push(serde_json::from_value(json!({"stream":1,"add":["default"],"remove":[],"clear_all":false,"exclusive_default":false})).unwrap());
    let mut plan = base_plan(&asset);
    app.plan = Some(Arc::new(plan.clone()));
    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        assert!(
            find(
                &render(&ctx, vec![], |ui| app.plan_panel(ui)),
                "Run reviewed plan",
                false
            )
            .is_some()
        );
    }
    click_all(
        &ctx,
        &[
            ("Invocation and identity", false),
            ("Copy plan ID", true),
            ("Copy plan SHA-256", true),
        ],
        |ui| app.plan_panel(ui),
    );
    assert!(click(&ctx, "Run reviewed plan", true, |ui| app.plan_panel(ui)));
    if app.request_idle() {
        app.run_reviewed(&ctx);
    }
    assert_eq!(
        port.complete(json!({"replay_scope":VALID_SCOPE}))
            .command
            .id,
        "access.replay_scope.create"
    );
    app.receive(&ctx);
    assert_eq!(
        port.complete_with_receipt(json!({"job_id":"job-b2-1","state":"queued"}), "rcpt-1")
            .command
            .id,
        "jobs.submit"
    );
    app.receive(&ctx);
    if app.waiting {
        assert_eq!(
            port.complete(empty_page("jobs-after", "jobs.summary.v1"))
                .command
                .id,
            "jobs.list"
        );
        app.receive(&ctx);
    }

    plan.cover_edit = Some(serde_json::from_value(json!({"operation":"replace","stream_index":3,"replacement":{"image_asset_id":"c2","image_sha256":sha("88"),"output_index":3,"format":"png","filename":"","mime_type":"image/png"}})).unwrap());
    plan.resolution.metadata_patch = Some(
        serde_json::from_value(
            json!({"target":{"scope":"global"},"set":{"comment":"ok"},"remove":[]}),
        )
        .unwrap(),
    );
    plan.file_times = Some(
        serde_json::from_value(
            json!({"mode":"require_reviewed","times":{"accessed_ns":"10","modified_ns":"20"}}),
        )
        .unwrap(),
    );
    plan.video_sample_aspect_ratio = None;
    let retime = plan.video_retime.as_mut().unwrap();
    retime.tempo_hundredths = 100;
    retime.reverse = false;
    plan.audio_edit.as_mut().unwrap().pieces[0].reverse = false;
    app.plan = Some(Arc::new(plan));
    let _ = render(&ctx, vec![], |ui| app.plan_panel(ui));
}
