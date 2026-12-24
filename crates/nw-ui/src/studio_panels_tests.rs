//! Headless rendering and response-handler tests for Studio media panels and plan review.

use super::{
    Action, Asset, AssetSummary, WizApp,
    jobs::{JobRow, State as JobStateRow},
    root_test_cases::Port,
    studio_shell::MediaToolTab,
    theme::{self, ThemeKind},
};
use eframe::egui;
use nw_domain::{
    artifacts::ArtifactManifest,
    audio_analysis::{
        AudioSignature, AudioTrackReport, Decibels, LoudnessMeasurement, VolumeMeasurement,
    },
    avc_export::VideoCodec,
    chapters::{WaveCue, WaveCueInventory},
    cover_add, cover_edit,
    cover_extract::ImageFormat,
    dispositions::Patch as DispositionPatch,
    execution::{CleanupLimits, DeadlinePolicy, ProgressStage, RemuxProgress, StageProgress},
    file_times::{FileTimePlan, FileTimeRequest, FileTimesSnapshot},
    media_execution::MediaJobState,
    metadata::{Patch as MetadataPatch, Target as MetadataTarget},
    mux::{CleanAction, Preservation, Stream, StreamKind},
    plans::CollisionPolicy,
    records::{FileIdentity, JobState, MediaProbe},
    reports::{FileSelection, SelectionReport, StreamSummary},
    stream_observations::{
        Detail, Input as ObsInput, Kind as ObsKind, Report as ObsReport, Row as ObsRow,
    },
    subtitle_burn::Quality as BurnQuality,
    time::Rational,
    views::PlanReview,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn raw_input(width: f32, height: f32, events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, height),
        )),
        events,
        ..egui::RawInput::default()
    }
}

fn empty_page(snapshot: &str, projection: &str) -> Value {
    json!({"schema_version":1,"project_revision":null,"snapshot_id":snapshot,"snapshot_expires_at":"30","projection":projection,"items":[],"next_cursor":null,"event_cursor":null,"total_count":0,"count_accuracy":"exact"})
}

fn sha(b: &str) -> String {
    b.repeat(32)
}

fn rat(n: i64, d: i64) -> Rational {
    Rational::new(n, d).unwrap()
}

fn send_json(
    ctx: &egui::Context,
    port: &Port,
    app: &mut WizApp,
    cmd: &str,
    params: Value,
    action: Action,
    reply: Value,
) {
    app.query(cmd, params, action, ctx);
    port.complete(reply);
    app.receive(ctx);
}

fn rich_asset(id: &str) -> Arc<Asset> {
    let details = BTreeMap::from([
        (
            0,
            json!({"width":1920,"height":1080,"pix_fmt":"yuv420p","color_range":"tv","sample_aspect_ratio":"1:1","r_frame_rate":"24000/1001","duration":"12.0"}),
        ),
        (
            1,
            json!({"sample_fmt":"s16","bits_per_raw_sample":"16","channels":2,"channel_layout":"stereo","sample_rate":"48000","duration":"12.0"}),
        ),
        (
            2,
            json!({"channels":2,"channel_layout":"stereo","sample_rate":"48000"}),
        ),
        (3, json!({"duration":"12.0"})),
        (4, json!({"width":300,"height":300,"pix_fmt":"rgb24"})),
    ]);
    let def = BTreeSet::from(["default".into()]);
    let pic = BTreeSet::from(["attached_pic".into()]);
    let st = |index, kind, codec: &str, tags: &[(&str, &str)], dispositions| Stream {
        index,
        kind,
        codec: codec.into(),
        tags: tags
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect(),
        dispositions,
    };
    Arc::new(Asset {
        source_object: None,
        id: id.into(),
        creator: "studio-panels-test".into(),
        display_name: format!("{id}.mkv"),
        identity: FileIdentity {
            path: format!("/studio-test/{id}.mkv"),
            bytes: "2097152".into(),
            sha256: sha("ab"),
        },
        probe: MediaProbe {
            probe_timeout: Some(DeadlinePolicy::Finite { seconds: 60 }),
            stream_details: details,
            streams: vec![
                st(
                    0,
                    StreamKind::Video,
                    "h264",
                    &[("language", "und")],
                    def.clone(),
                ),
                st(
                    1,
                    StreamKind::Audio,
                    "pcm_s16le",
                    &[("language", "eng"), ("title", "Main PCM")],
                    def,
                ),
                st(
                    2,
                    StreamKind::Audio,
                    "aac",
                    &[("language", "jpn"), ("title", "Stereo AAC")],
                    BTreeSet::new(),
                ),
                st(
                    3,
                    StreamKind::Subtitle,
                    "ass",
                    &[("language", "eng")],
                    BTreeSet::new(),
                ),
                st(
                    4,
                    StreamKind::Video,
                    "png",
                    &[("filename", "cover.png")],
                    pic,
                ),
            ],
            format: "matroska,webm".into(),
            container_duration: Some(rat(12, 1)),
            global_tags: BTreeMap::from([("title".into(), "Studio Fixture".into())]),
            chapters: json!([{"start_time":"0.0","end_time":"6.0","tags":{"title":"Intro"}}]),
            verification_scope: "Headless panel fixture".into(),
        },
    })
}

fn boot_app() -> (egui::Context, Arc<Port>, WizApp) {
    let ctx = egui::Context::default();
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "studio-panels-test".into());
    app.studio_mode = super::filmcraft_dock::StudioMode::ImportTools;
    port.complete(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    port.complete(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);
    (ctx, port, app)
}

fn render_expanded(ctx: &egui::Context, app: &mut WizApp) -> Vec<egui::epaint::ClippedShape> {
    ctx.memory_mut(|m| m.set_everything_is_visible(true));
    let out = ctx.run_ui(raw_input(1440.0, 1200.0, vec![]), |ui| app.draw_ui(ui));
    assert!(!out.shapes.is_empty());
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    shapes
}

fn render_panel(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    f: impl FnOnce(&mut egui::Ui),
) -> Vec<egui::epaint::ClippedShape> {
    ctx.memory_mut(|m| m.set_everything_is_visible(true));
    let mut f = Some(f);
    let out = ctx.run_ui(raw_input(1280.0, 2200.0, events), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(cb) = f.take() {
                cb(ui);
            }
        });
    });
    assert!(!out.shapes.is_empty());
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    shapes
}

fn search_shape(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(t) if t.galley.text().contains(needle) => {
            Some(t.pos + t.galley.size() * 0.5)
        }
        egui::Shape::Vec(children) => children.iter().find_map(|c| search_shape(c, needle)),
        _ => None,
    }
}

fn find_text(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<egui::Pos2> {
    shapes.iter().find_map(|c| search_shape(&c.shape, needle))
}

fn click_event(pos: egui::Pos2) -> Vec<egui::Event> {
    let btn = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(pos), btn(true), btn(false)]
}

fn full_plan(asset: &Asset) -> PlanReview {
    let mut map = serde_json::Map::new();
    let part_a = json!({
        "cover_add": {"image_asset_id":"cover-asset","image_sha256":sha("cc"),"output_index":4,"format":"png","filename":"poster.png","mime_type":"image/png"},
        "cover_edit": {"operation":"remove","stream_index":4},
        "video_signaling": {"source_range":"limited","patch":{"mode":"signal_only","stream_index":0,"range":"full"}},
        "video_sample_aspect_ratio": {"source_sample_aspect_ratio":{"num":"1","den":"1"},"patch":{"mode":"signal_sample_aspect_ratio","stream_index":0,"sample_aspect_ratio":{"num":"4","den":"3"}}},
        "avc_export": {"video_stream":0,"container":"matroska","codec":"hevc","crf":20,"bitrate":{"average_kbps":2400,"mode":"strict_size"},"preset":"balanced","audio":{"kind":"aac","stream_index":1,"bitrate_kbps":160},"picture":{"crop":{"width":1280,"height":720,"x":16,"y":8},"resize":{"width":640,"height":360,"aspect":"fit"}}},
        "video_retime": {"video_stream":0,"range":{"start":{"num":"1","den":"1"},"end":{"num":"5","den":"1"}},"tempo_hundredths":125,"reverse":true,"input_clock_ms":[0,40,80,120]},
        "media_join": [{"position":0,"asset_id":asset.id,"duration":{"num":"12","den":"1"},"offset":{"num":"0","den":"1"}}],
        "audio_edit": {"stream_index":1,"source_samples":96000,"sample_rate":48000,"channel_layout":"stereo","channels":2,"pieces":[{"start_sample":0,"end_sample":48000,"reverse":true,"tempo_hundredths":110}]},
        "subtitle_burn": {"video_stream":0,"embedded_subtitle_stream":3,"external_subtitle_asset":"sub-ext-01","audio":{"kind":"copy_all"},"color":{"kind":"tone_map_bt709","peak_nits":1000},"quality":"lossless_ffv1","font_sha256":sha("dd")},
        "audio_normalization": [{"request":{"stream_index":1,"settings":{"integrated_centi_lufs":-1400,"true_peak_centi_dbtp":-100,"range_centi_lu":1100}},"measurement":{"integrated_centi_lufs":-1850,"true_peak_centi_dbtp":-250,"range_centi_lu":650,"gate_centi_lufs":-2850}}],
        "packet_cut": {"start":{"num":"1","den":"1"},"end":{"num":"5","den":"1"}},
        "added_tracks": [{"input_slot":1,"source_id":"track-src","source_sha256":sha("ee"),"first_output_index":5,"streams":[asset.probe.streams[1]]}],
        "source_probe_timeout": {"mode":"finite","seconds":60},
        "execution_limits": CleanupLimits::default(),
        "file_times": {"mode":"preserve_best_effort"}
    });
    let part_b = json!({
        "schema_version": 1,
        "output_collision_policy": "replace_reviewed",
        "required_rights": null,
        "rights_redacted": false,
        "id": "plan-full-01",
        "hash": sha("12"),
        "source": AssetSummary::from(asset),
        "source_sha256": asset.identity.sha256,
        "ffmpeg": {"file_name":"ffmpeg.exe","bytes":"4096","sha256":sha("34")},
        "ffprobe": {"file_name":"ffprobe.exe","bytes":"4096","sha256":sha("56")},
        "source_path": asset.identity.path,
        "output_name": "clip-out.mkv",
        "output_path": "/studio-test/clip-out.mkv",
        "resolution": {
            "action": "remux",
            "streams": asset.probe.streams,
            "outcomes": [{"source_index":0,"output_index":0,"reason":"Retained video"},{"source_index":2,"output_index":null,"reason":"Excluded audio"}],
            "reasons": ["Stream selection changed"],
            "warnings": ["Replacing existing output file"],
            "preservation": Preservation::default(),
            "metadata_patch": {"target":{"scope":"global"},"set":{"comment":"cleaned"},"remove":["encoder"]},
            "chapter_import": {"chapters":[{"time_base":{"num":"1","den":"1000"},"start_ticks":"0","end_ticks":"6000","tags":{"title":"Opening"}}],"global_tags":{"album":"Suite"}}
        },
        "argv_template": ["ffmpeg","-i","in.mkv"],
        "created_at": "100",
        "expires_at": "900",
        "verification_scope": "Full review fixture",
        "policy_revision": 1,
        "effective_actions": []
    });
    map.extend(part_a.as_object().unwrap().clone());
    map.extend(part_b.as_object().unwrap().clone());
    serde_json::from_value(serde_json::Value::Object(map)).expect("valid PlanReview fixture")
}

fn populated_jobs() -> Vec<JobRow> {
    let basic = |id: &str, state, error_code: Option<&str>| JobRow {
        id: id.into(),
        state,
        output_name: format!("{id}.mkv"),
        artifact_id: format!("job-{id}"),
        remux_progress: None,
        progress: None,
        warning_count: usize::from(error_code.is_some()),
        error_code: error_code.map(str::to_owned),
    };
    let mut running = basic("j-run", JobStateRow::Legacy(JobState::Running), None);
    running.warning_count = 2;
    running.progress = Some(StageProgress {
        stage: ProgressStage::CopyBytes,
        completed_bytes: "512000".into(),
        total_bytes: "1024000".into(),
        elapsed_ms: "1200".into(),
        coalesced_updates: "3".into(),
    });
    running.remux_progress = Some(RemuxProgress {
        reported_out_time_us: Some("4500000".into()),
        output_bytes: Some("786432".into()),
        reported_frame_count: Some("108".into()),
        elapsed_ms: "1500".into(),
        coalesced_updates: "2".into(),
        process_progress_ended: false,
    });
    vec![
        running,
        basic("j-ok", JobStateRow::Legacy(JobState::Succeeded), None),
        basic("j-ver", JobStateRow::Legacy(JobState::Verifying), None),
        basic("j-pub", JobStateRow::Legacy(JobState::Publishing), None),
        basic(
            "j-fail",
            JobStateRow::Legacy(JobState::Failed),
            Some("MUX_ERROR"),
        ),
        basic("j-prep", JobStateRow::Media(MediaJobState::Preparing), None),
        basic(
            "j-canc",
            JobStateRow::Media(MediaJobState::Cancelling),
            None,
        ),
        basic("j-q", JobStateRow::Media(MediaJobState::Queued), None),
    ]
}

#[test]
fn avc_export_panel_exercises_compute_modes_codecs_and_transforms() {
    let (ctx, _port, mut app) = boot_app();
    let asset = rich_asset("encode-01");
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.select_asset(&asset, &ctx);
    app.output = "/studio-test/encode-out.mkv".into();

    let mut non_mkv = asset.as_ref().clone();
    non_mkv.probe.format = "wav".into();
    assert!(
        find_text(
            &render_panel(&ctx, vec![], |ui| app.avc_export_panel(ui, &non_mkv)),
            "Encode video"
        )
        .is_none()
    );

    let shapes = render_panel(&ctx, vec![], |ui| app.avc_export_panel(ui, &asset));
    assert!(find_text(&shapes, "Review video export").is_some());

    for label in [
        "MPEG-4",
        "HEVC",
        "AV1",
        "VP9",
        "Variable bitrate",
        "Bitrate with peak cap",
        "Transform the picture",
        "Adjust color and detail",
        "Grayscale",
        "Auto GPU (Fastest)",
        "CPU only",
        "Verified CPU mirror",
        "Verified NVIDIA mirror",
        "Require NVIDIA",
        "H.264 with CUDA clockwise rotation",
        "HEVC Main 8-bit",
        "HEVC Main 10-bit",
        "AV1 Main 8-bit",
        "AV1 Main 10-bit",
    ] {
        let s = render_panel(&ctx, vec![], |ui| app.avc_export_panel(ui, &asset));
        if let Some(pos) = find_text(&s, label) {
            let _ = render_panel(&ctx, click_event(pos), |ui| {
                app.avc_export_panel(ui, &asset)
            });
        }
    }

    for ext in ["avi", "mp4"] {
        app.output = format!("/studio-test/encode-out.{ext}");
        let _ = render_panel(&ctx, vec![], |ui| app.avc_export_panel(ui, &asset));
    }
}

#[test]
fn cleanup_plan_review_renders_all_sections_across_themes() {
    let (ctx, _port, mut app) = boot_app();
    let asset = rich_asset("plan-01");
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.select_asset(&asset, &ctx);
    app.intent.disposition_patches.push(DispositionPatch {
        stream: 1,
        add: vec!["default".into()],
        remove: vec![],
        clear_all: false,
        exclusive_default: false,
    });

    app.plan = Some(Arc::new(full_plan(&asset)));
    for kind in ThemeKind::ALL {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        let shapes = render_panel(&ctx, vec![], |ui| app.plan_panel(ui));
        assert!(find_text(&shapes, "Run reviewed plan").is_some());
    }

    let mut alt = full_plan(&asset);
    alt.cover_edit = Some(cover_edit::Review::Replace {
        stream_index: 4,
        replacement: Some(cover_add::Review {
            image_asset_id: "cover-2".into(),
            image_sha256: sha("77"),
            output_index: 4,
            format: ImageFormat::Jpeg,
            filename: String::new(),
            mime_type: "image/jpeg".into(),
        }),
    });
    alt.resolution.metadata_patch = Some(MetadataPatch {
        target: MetadataTarget::Stream { index: 1 },
        set: BTreeMap::from([("title".into(), "Remastered".into())]),
        remove: vec![],
    });
    if let Some(burn) = alt.subtitle_burn.as_mut() {
        burn.quality = BurnQuality::H264CpuCrf18;
    }
    if let Some(enc) = alt.avc_export.as_mut() {
        enc.codec = VideoCodec::Mpeg4;
        enc.crf = None;
        enc.quantizer = Some(5);
    }
    alt.file_times = Some(FileTimePlan::New);
    app.plan = Some(Arc::new(alt.clone()));
    let _ = render_panel(&ctx, vec![], |ui| app.plan_panel(ui));

    if let Some(burn) = alt.subtitle_burn.as_mut() {
        burn.quality = BurnQuality::H264NvencCqp18;
    }
    alt.file_times = Some(FileTimePlan::RequireReviewed {
        times: FileTimesSnapshot {
            accessed_ns: "1000".into(),
            modified_ns: "2000".into(),
        },
    });
    app.plan = Some(Arc::new(alt));
    let _ = render_panel(&ctx, vec![], |ui| app.plan_panel(ui));
}

#[test]
fn cleanup_and_all_tool_tabs_render_fully_expanded_with_populated_state() {
    let (ctx, _port, mut app) = boot_app();
    let asset = rich_asset("studio-full");
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.assets_cursor = Some("next-assets".into());
    app.select_asset(&asset, &ctx);
    app.output = "/studio-test/studio-full-out.mkv".into();
    app.file_times = FileTimeRequest::RequireReviewed;
    app.cleanup_collision = CollisionPolicy::ReplaceReviewed;
    app.chapter_document = ";FFMETADATA1\n[CHAPTER]\nSTART=0\nEND=1000\n".into();
    app.chapter_global_tags = true;
    app.patches.push(super::cleanup::PatchForm::default());
    app.jobs = populated_jobs();
    app.jobs_cursor = Some("next-jobs".into());
    app.plan = Some(Arc::new(full_plan(&asset)));
    app.save_status = "Saved copy verified".into();
    app.save_control = Some(Arc::new(nw_domain::download::SaveControl::default()));
    app.config_import.report = Some(json!({"warnings":["skipped unknown option"]}));
    app.volume_measurement = Some(VolumeMeasurement {
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        stream_index: 1,
        peak: Decibels::Finite {
            micro_db: -1_500_000,
        },
        rms: Decibels::Silence,
        samples_per_channel: "576000".into(),
    });
    app.loudness_measurement = Some(LoudnessMeasurement {
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        stream_index: 1,
        integrated_centi_lufs: Some(-1620),
        true_peak_centi_dbtp: Some(-140),
        range_centi_lu: 520,
        gate_centi_lufs: -2620,
    });
    app.audio_track_report = Some(AudioTrackReport {
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        tracks: vec![AudioSignature {
            stream_index: 1,
            sample_rate: 48_000,
            channels: 2,
            channel_layout: Some("stereo".into()),
            decoded_pcm_sha256: sha("99"),
        }],
        duplicate_groups: vec![vec![1, 2]],
    });
    app.wave_cues = Some(WaveCueInventory {
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        sample_rate_hz: 48_000,
        cues: vec![WaveCue {
            id: 1,
            sample_offset: 0,
            sample_count: Some(48_000),
            label: Some("Marker 1".into()),
        }],
    });
    app.selection_report = Some(Arc::new(SelectionReport {
        files: vec![FileSelection {
            asset_id: asset.id.clone(),
            display_name: asset.display_name.clone(),
            action: Some(CleanAction::Remux),
            selected_original_indices: vec![0, 1],
            matched_audio_count: Some(1),
            matched_subtitle_count: Some(1),
            warnings: vec!["Check subtitle language".into()],
            error: None,
        }],
        unique_streams: vec![StreamSummary {
            kind: StreamKind::Audio,
            source_index: Some(1),
            attached_picture: false,
            language: "eng".into(),
            title: "Main PCM".into(),
            codec: "pcm_s16le".into(),
            source_count: 1,
            retained_count: 1,
        }],
        original_index_streams: vec![],
        resolved_files: 1,
        skipped_files: 0,
        rejected_files: 0,
        scope: "Headless selection report".into(),
    }));
    for tab in MediaToolTab::ALL {
        app.studio_tool = tab;
        let _ = render_expanded(&ctx, &mut app);
    }
    app.theme_kind = ThemeKind::Light;
    theme::apply_theme(&ctx, ThemeKind::Light);
    for tab in [
        MediaToolTab::StreamCleanup,
        MediaToolTab::VideoAndEncode,
        MediaToolTab::Audio,
    ] {
        app.studio_tool = tab;
        let _ = render_expanded(&ctx, &mut app);
    }
}

#[test]
fn response_handlers_decode_jobs_measurements_observations_and_reject_stale_plans() {
    let (ctx, port, mut app) = boot_app();
    let asset = rich_asset("resp-01");
    app.select_asset(&asset, &ctx);

    let stale = app.generation.wrapping_add(99);
    send_json(
        &ctx,
        &port,
        &mut app,
        "assets.output_suggest",
        json!({"id":asset.id}),
        Action::Output(stale),
        json!({"output":"/studio-test/stale.mkv"}),
    );
    assert!(app.output.is_empty());
    let generation = app.generation;
    send_json(
        &ctx,
        &port,
        &mut app,
        "assets.output_suggest",
        json!({"id":asset.id}),
        Action::Output(generation),
        json!({"output":"/studio-test/fresh.mkv"}),
    );
    assert_eq!(app.output, "/studio-test/fresh.mkv");

    send_json(
        &ctx,
        &port,
        &mut app,
        "jobs.list",
        json!({}),
        Action::Jobs,
        json!({"schema_version":1,"project_revision":null,"snapshot_id":"jobs-2","snapshot_expires_at":"60","projection":"jobs.summary.v1","next_cursor":"cursor-2","event_cursor":null,"total_count":3,"count_accuracy":"exact","items":[
            {"id":"legacy-1","state":"succeeded","output_name":"a.mkv","error_code":null},
            {"envelope_version":1,"payload_kind":"media_job_v1","id":"00000000-0000-0000-0000-000000000001","state":"running","output_name":"media-00000000-0000-0000-0000-000000000001.mkv","progress":null,"error_code":null},
            {"envelope_version":2,"payload_kind":"media_job_v2","id":"00000000-0000-0000-0000-000000000002","state":"failed","output_name":"media-00000000-0000-0000-0000-000000000002.mkv","progress":null,"error_code":"ENCODE_FAIL"}
        ]}),
    );
    assert_eq!(app.jobs.len(), 3);
    assert_eq!(app.jobs_cursor.as_deref(), Some("cursor-2"));

    let obs = ObsReport {
        selection: ObsInput {
            asset_id: asset.id.clone(),
            stream_index: 0,
            kind: ObsKind::Packets,
            first: 0,
            limit: 4,
        },
        source_sha256: asset.identity.sha256.clone(),
        ffprobe_sha256: sha("56"),
        time_base: rat(1, 1000),
        observed: "1".into(),
        rows: vec![ObsRow {
            ordinal: "0".into(),
            pts: Some(rat(0, 1)),
            dts: Some(rat(0, 1)),
            duration: Some(rat(42, 1000)),
            detail: Detail::Packet {
                bytes: "1024".into(),
                flags: "K__".into(),
                data_sha256: sha("88"),
            },
        }],
    };
    send_json(
        &ctx,
        &port,
        &mut app,
        "media.analyze.stream",
        json!({}),
        Action::StreamObservations,
        json!(obs),
    );

    let manifest = ArtifactManifest {
        schema_version: 1,
        suggested_name: Some("out.mkv".into()),
        artifact_id: "job-legacy-1".into(),
        manifest_uri: "nw://artifacts/job-legacy-1".into(),
        job_id: "legacy-1".into(),
        plan_id: "plan-full-01".into(),
        mime_type: "video/x-matroska".into(),
        encoded_byte_count: "4096".into(),
        sha256: sha("aa"),
        availability: "available".into(),
        expires_at: None,
        retrieval_methods: vec!["chunked".into()],
        bytes_route: Some("/bytes".into()),
        max_chunk_bytes: 65_536,
    };
    send_json(
        &ctx,
        &port,
        &mut app,
        "artifacts.manifest",
        json!({"artifact_id":"job-legacy-1"}),
        Action::ArtifactManifest,
        json!(manifest),
    );
    assert!(app.artifact_manifest.is_some());
    let _ = render_expanded(&ctx, &mut app);
    let esc = vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }];
    ctx.run_ui(raw_input(1440.0, 900.0, esc), |ui| app.draw_ui(ui))
        .drop_without_applying_deltas();
    assert!(app.artifact_manifest.is_none());

    let cfg_gen = app.config_import.generation;
    send_json(
        &ctx,
        &port,
        &mut app,
        "config.import.ffmwiz",
        json!({}),
        Action::ImportConfig(cfg_gen.wrapping_add(1)),
        json!({"stale":true}),
    );
    assert!(app.config_import.report.is_none());
    send_json(
        &ctx,
        &port,
        &mut app,
        "config.import.ffmwiz",
        json!({}),
        Action::ImportConfig(cfg_gen),
        json!({"imported":2}),
    );
    assert!(app.config_import.report.is_some());

    send_json(
        &ctx,
        &port,
        &mut app,
        "jobs.inspect",
        json!({"id":"legacy-1"}),
        Action::Inspect,
        json!({"state":"succeeded"}),
    );
    assert!(app.inspect.contains("succeeded"));
    send_json(
        &ctx,
        &port,
        &mut app,
        "jobs.cancel",
        json!({"id":"mjob1"}),
        Action::Cancel,
        json!({"ok":true}),
    );
    assert!(!app.status.is_empty());
}
