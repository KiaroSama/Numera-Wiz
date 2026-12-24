//! Headless coverage tests for batches, packet cut, track append, subtitle burn, preview, jobs, catalog, and observations.

use super::{
    Action, Asset, AssetSummary, WizApp,
    avc_cleanup_coverage_tests::{click, click_all, empty_page, find, render, sha, type_at},
    batches::FolderBatchKind,
    client::{CommandClient, DocumentReply, InlineDocument, Reply, SaveReply},
    jobs::{JobRow, State as JobStateRow},
    theme::{self, ThemeKind},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui;
use nw_domain::{
    artifacts::ArtifactManifest,
    audio_analysis::{AudioTrackReport, LoudnessMeasurement, VolumeMeasurement},
    avc_export::{FolderAudio, FolderContainer, FolderEncodeInput, Preset, VideoCodec},
    batches::{
        BatchPlanReview, BatchResult, FailurePolicy, FolderBatchExclusion, FolderBatchReview,
        FolderOutputLayout, UnresolvedPolicy,
    },
    commands::{Request, Response},
    download::{SaveControl, SaveReceipt},
    execution::{DeadlinePolicy, ProgressStage, RemuxProgress, StageProgress},
    ingest::{FolderEntryOutcome, FolderReview},
    media_execution::MediaJobState,
    mux::{Stream, StreamKind},
    packet_cut::{ChapterPolicy, SplitInput, SplitOutput},
    preview,
    records::{FileIdentity, JobState, MediaProbe},
    stream_observations::Report as ObsReport,
    time::{Rational, TimeRange},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};

const VALID_SCOPE: &str = "AAAA.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const VALID_GPU_UUID: &str = "GPU-8932f937-d72c-4106-c12f-20bd9faed9f6";

fn rat(n: i64, d: i64) -> Rational {
    Rational::new(n, d).unwrap()
}

#[derive(Default)]
struct StubClient {
    waiting: Mutex<VecDeque<(Request, Reply)>>,
    nvdec: bool,
    save_reply: Mutex<Option<SaveReply>>,
    preview_save: Mutex<Option<(Arc<SaveControl>, DocumentReply)>>,
    intake_reply: Mutex<Option<Reply>>,
}

impl CommandClient for StubClient {
    fn send(&self, req: Request, reply: Reply) {
        self.waiting.lock().unwrap().push_back((req, reply));
    }
    fn save_artifact(
        &self,
        _m: ArtifactManifest,
        _d: Option<String>,
        _c: Arc<SaveControl>,
        reply: SaveReply,
    ) {
        *self.save_reply.lock().unwrap() = Some(reply);
    }
    fn save_inline_document(&self, _doc: InlineDocument, reply: DocumentReply) {
        reply(Ok("/cov-b2/doc.txt".into()));
    }
    fn save_source_preview(
        &self,
        _cap: Request,
        _sha: String,
        ctl: Arc<SaveControl>,
        reply: DocumentReply,
    ) {
        *self.preview_save.lock().unwrap() = Some((ctl, reply));
    }
    fn can_select_owner_nvdec(&self) -> bool {
        self.nvdec
    }
    fn choose_media(&self, reply: Reply) {
        *self.intake_reply.lock().unwrap() = Some(reply);
    }
}

impl StubClient {
    #[track_caller]
    fn complete(&self, result: Value) -> Request {
        let (req, reply) = self
            .waiting
            .lock()
            .unwrap()
            .pop_front()
            .expect("Expected pending StubClient request");
        reply(Ok(Response::success(&req.request_id, result)));
        req
    }
    #[track_caller]
    fn complete_with_receipt(&self, result: Value, receipt: &str) -> Request {
        let (req, reply) = self
            .waiting
            .lock()
            .unwrap()
            .pop_front()
            .expect("Expected pending StubClient request");
        let mut resp = Response::success(&req.request_id, result);
        resp.receipt_id = Some(receipt.into());
        reply(Ok(resp));
        req
    }
}

fn boot(nvdec: bool) -> (egui::Context, Arc<StubClient>, WizApp) {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let client = Arc::new(StubClient {
        nvdec,
        ..Default::default()
    });
    let mut app = WizApp::with_context(&ctx, client.clone(), "cov-b2-tools".into());
    app.studio_mode = super::filmcraft_dock::StudioMode::ImportTools;
    client.complete(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    client.complete(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);
    (ctx, client, app)
}

fn st(i: u32, kind: StreamKind, codec: &str, lang: &str) -> Stream {
    Stream {
        index: i,
        kind,
        codec: codec.into(),
        tags: BTreeMap::from([("language".into(), lang.into())]),
        dispositions: Default::default(),
    }
}

fn tool_asset(id: &str, format: &str, codec: &str) -> Arc<Asset> {
    let a = json!({"channels":2,"channel_layout":"stereo","sample_rate":"48000"});
    let v = json!({"width":640,"height":360,"pix_fmt":"yuv420p","color_range":"tv","sample_aspect_ratio":"1:1","r_frame_rate":"25/1"});
    Arc::new(Asset {
        source_object: None,
        id: id.into(),
        creator: "cov-b2".into(),
        display_name: format!("{id}.mkv"),
        identity: FileIdentity {
            path: format!("/cov-b2/{id}.mkv"),
            bytes: "4096".into(),
            sha256: sha("ab"),
        },
        probe: MediaProbe {
            probe_timeout: Some(DeadlinePolicy::Finite { seconds: 60 }),
            stream_details: BTreeMap::from([(0, v), (1, a.clone()), (2, a)]),
            streams: vec![
                st(0, StreamKind::Video, codec, "und"),
                st(1, StreamKind::Audio, "pcm_s16le", "eng"),
                st(2, StreamKind::Audio, "aac", "jpn"),
                st(3, StreamKind::Subtitle, "subrip", "eng"),
            ],
            format: format.into(),
            container_duration: Some(rat(4, 1)),
            global_tags: BTreeMap::new(),
            chapters: json!([]),
            verification_scope: "B2 tools fixture".into(),
        },
    })
}

fn sample_folder() -> FolderReview {
    let input = json!({"path":"/in","recursive":false,"exclude_relative":[],"companion_policy":"inventory","probe_timeout":null});
    let entry = json!({"index":0,"relative_path":"bad.mkv","kind":"media","outcome":"probe_failed","identity":null,"source_object":null,"asset_id":null,"error":{"code":"PROBE_FAILED","message":"Bad","retryable":false}});
    serde_json::from_value(json!({"schema_version":1,"id":"snap-b2","hash":sha("33"),"created_at":"100","root":"/in","input":input,"limits":nw_domain::ingest::FolderIntakeLimits::default(),"complete":true,"visited_entries":1,"visited_directories":1,"scan_error":null,"entries":[entry]})).unwrap()
}

fn sample_plan(
    failure_policy: FailurePolicy,
    unresolved_policy: UnresolvedPolicy,
    split: bool,
) -> BatchPlanReview {
    let cut = split.then_some(json!({"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}}));
    let item = json!({"output_collision_policy":"replace_reviewed","index":0,"asset_id":"a1","source_sha256":sha("11"),"source_bytes":"1000","output_name":"a1.mkv","output_path":"/out/a1.mkv","plan":{"id":"p1","hash":sha("55")},"action":"remux","extraction":{"selector":{"kind":"audio","ordinal":1},"source_index":1},"packet_cut":cut,"companion":null,"error":{"code":"ITEM_ERR","message":null,"retryable":false}});
    serde_json::from_value(json!({"schema_version":1,"id":"bp-b2","hash":sha("44"),"created_at":"100","expires_at":"900","failure_policy":failure_policy,"unresolved_policy":unresolved_policy,"unresolved":[{"kind":"audio","source_index":9}],"items":[item],"folder_intake":null})).unwrap()
}

fn sample_result(id: &str, items: Value, folder_intake: Value) -> BatchResult {
    let media = json!({"remuxed":1,"copied_unchanged":0,"skipped_no_audio_match":0,"other_skipped":0,"failed":0});
    let companions = json!({"total":1,"copied":1,"skipped":0,"failed":0,"cancelled":0,"interrupted":0,"successful_input_bytes":"5","successful_output_bytes":"5"});
    serde_json::from_value(json!({"schema_version":1,"id":id,"plan_id":"bp-b2","plan_hash":sha("44"),"total":1,"finished":0,"succeeded":0,"skipped":0,"failed":0,"cancelled":0,"interrupted":0,"complete":false,"outcome":"in_progress","successful_video_input_bytes":"100","successful_video_output_bytes":"90","successful_video_size_delta_bytes":"-10","media":media,"companions":companions,"items":items,"folder_intake":folder_intake})).unwrap()
}

#[test]
fn batches_selection_schedule_submit_folder_split_and_receive_paths() {
    let (ctx, client, mut app) = boot(false);
    let asset = tool_asset("b-1", "matroska", "h264");
    let sum = AssetSummary::from(asset.as_ref());
    app.batch_select(&sum, true);
    app.batch_select(&sum, true);
    assert_eq!(app.batch.candidates.len(), 1);
    app.schedule_batch(&ctx);
    assert_eq!(
        client.complete(json!({"output":"/out/b-1.mkv"})).command.id,
        "assets.output_suggest"
    );
    app.receive(&ctx);
    app.batch_select(&sum, false);
    assert!(app.batch.candidates.is_empty());

    for i in 0..nw_domain::batches::MAX_BATCH_ITEMS {
        app.batch_select(
            &AssetSummary {
                id: format!("cap-{i}"),
                ..sum.clone()
            },
            true,
        );
    }
    app.batch_select(
        &AssetSummary {
            id: "cap-overflow".into(),
            ..sum
        },
        true,
    );
    assert!(app.error.take().is_some_and(|e| e.contains("64")));
    app.batch.candidates.truncate(1);

    let g = app.batch.generation;
    assert!(
        app.receive_batch(Action::BatchOutput(g, 0), json!({}))
            .is_err()
    );
    assert!(
        app.receive_batch(
            Action::BatchOutput(g.wrapping_add(1), 0),
            json!({"output":"/x.mkv"})
        )
        .is_ok()
    );
    assert!(
        app.receive_batch(Action::BatchSubmit, json!({"batch_id":" "}))
            .is_err()
    );
    assert!(app.receive_batch(Action::Assets, json!({})).is_err());

    let folder = sample_folder();
    app.review_folder_batch(
        &folder,
        "/out",
        FolderOutputLayout::PreserveTree,
        true,
        &ctx,
    );
    assert_eq!(
        client.complete(json!({})).command.id,
        "streams.clean.folder_batch_plan"
    );
    app.receive(&ctx);
    let enc = FolderEncodeInput {
        snapshot_id: folder.id.clone(),
        snapshot_hash: folder.hash.clone(),
        output_root: "/out".into(),
        container: FolderContainer::Matroska,
        codec: VideoCodec::H264,
        crf: Some(20),
        quantizer: None,
        preset: Preset::Balanced,
        audio: FolderAudio::Drop {},
        failure_policy: FailurePolicy::RejectAll,
    };
    app.review_folder_encoding(enc, &ctx);
    assert_eq!(
        client.complete(json!({})).command.id,
        "media.encode_folder_plan"
    );
    app.receive(&ctx);
    let split = SplitInput {
        asset_id: asset.id.clone(),
        outputs: vec![
            SplitOutput {
                output: "/out/p1.mkv".into(),
                range: TimeRange {
                    start: rat(0, 1),
                    end: rat(1, 1),
                },
            },
            SplitOutput {
                output: "/out/p2.mkv".into(),
                range: TimeRange {
                    start: rat(1, 1),
                    end: rat(2, 1),
                },
            },
        ],
        removed_ranges: None,
        chapters: ChapterPolicy::Drop,
    };
    app.review_packet_split(split, &ctx);
    let split_plan = sample_plan(
        FailurePolicy::ContinueWithRejected,
        UnresolvedPolicy::PerFileNoMatch,
        true,
    );
    assert_eq!(
        client.complete(json!(split_plan)).command.id,
        "media.split_plan"
    );
    app.receive(&ctx);
    assert!(app.batch.open);
    app.invalidate_packet_split();

    let sub = sample_plan(
        FailurePolicy::ContinueWithRejected,
        UnresolvedPolicy::PerFileNoMatch,
        false,
    );
    app.receive_batch(Action::BatchPlan(app.batch.generation), json!(sub))
        .unwrap();
    app.run_reviewed_batch(&ctx);
    let _ = client.complete(json!({"replay_scope":VALID_SCOPE}));
    app.receive(&ctx);
    assert_eq!(
        client
            .complete_with_receipt(
                json!({"batch_id":"batch-99"}),
                "00000000-0000-4000-8000-000000000099",
            )
            .command
            .id,
        "batches.submit"
    );
    app.receive(&ctx);
    app.batch.candidates.clear();
    app.batch.last_poll = std::time::Instant::now() - std::time::Duration::from_secs(2);
    app.schedule_batch(&ctx);
    assert_eq!(
        client
            .complete(json!(sample_result("batch-99", json!([]), json!(null))))
            .command
            .id,
        "batches.inspect"
    );
    app.receive(&ctx);
    app.receive_batch(Action::BatchCancel, json!({})).unwrap();
    app.batch_history_expired();
}

#[test]
fn batch_window_exercises_controls_buttons_policies_results_and_history() {
    let (ctx, client, mut app) = boot(false);
    let asset = tool_asset("bw-1", "matroska", "h264");
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.batch_select(&app.assets[0].clone(), true);
    app.batch.open = true;
    app.execution_limits.probe = DeadlinePolicy::Disabled;
    app.schedule_batch(&ctx);
    assert_eq!(
        client
            .complete(json!({"output":"/out/bw-1.mkv"}))
            .command
            .id,
        "assets.output_suggest"
    );
    app.receive(&ctx);

    click_all(
        &ctx,
        &[
            ("Keep rejected rows and run accepted files", true),
            ("Apply each file's explicit no-match policy", true),
        ],
        |ui| app.batch_window(ui.ctx()),
    );
    assert!(click(&ctx, "Review batch", true, |ui| app.batch_window(ui.ctx())));
    assert_eq!(
        client.complete(json!({})).command.id,
        "streams.clean.batch_plan"
    );
    app.receive(&ctx);

    click_all(
        &ctx,
        &[
            ("Extract streams", true),
            ("Audio", true),
            ("Subtitle", true),
            ("Add output for this file", true),
            ("Remove output", true),
        ],
        |ui| app.batch_window(ui.ctx()),
    );
    app.receive_batch(
        Action::BatchPlan(app.batch.generation),
        json!(sample_plan(
            FailurePolicy::ContinueWithRejected,
            UnresolvedPolicy::PerFileNoMatch,
            true
        )),
    )
    .unwrap();
    let item = json!([{"index":0,"asset_id":"a1","output_name":"a1.mkv","job_id":"job-1","state":"succeeded","action":"remux","artifact_id":"art-1","source_bytes":"100","output_bytes":"90","cleanup_outcome":"remuxed","error":{"code":"WARN","message":null,"retryable":false},"companion":null}]);
    let intake = json!({"snapshot_id":"snap-b2","snapshot_hash":sha("33"),"failures":[{"index":0,"outcome":"probe_failed","error_code":"PROBE_FAILED"}]});
    app.receive_batch(
        Action::BatchInspect,
        json!(sample_result("batch-res", item, intake)),
    )
    .unwrap();
    app.receive_batch(Action::BatchHistory, json!({"schema_version":1,"project_revision":null,"snapshot_id":"bh","snapshot_expires_at":"60","projection":"batches.summary.v1","items":[{"id":"h-1","plan_id":"bp-b2","total":1,"accepted_at":"100"}],"next_cursor":"next","event_cursor":null,"total_count":1,"count_accuracy":"exact"})).unwrap();
    let _ = click(&ctx, "Plan details", true, |ui| app.batch_window(ui.ctx()));
    assert_eq!(
        client.complete(json!({"ok":true})).command.id,
        "plans.inspect"
    );
    app.receive(&ctx);
    let _ = click(&ctx, "Return to explicit candidates", true, |ui| {
        app.batch_window(ui.ctx())
    });
    let _ = click(&ctx, "Refresh batch history", true, |ui| {
        app.batch_window(ui.ctx())
    });
    assert_eq!(
        client
            .complete(empty_page("bh2", "batches.summary.v1"))
            .command
            .id,
        "batches.list"
    );
    app.receive(&ctx);
    let folder = Arc::new(sample_folder());
    let review = FolderBatchReview {
        snapshot_id: folder.id.clone(),
        snapshot_hash: folder.hash.clone(),
        excluded: vec![FolderBatchExclusion {
            index: 0,
            outcome: FolderEntryOutcome::ProbeFailed,
        }],
        plan: sample_plan(FailurePolicy::RejectAll, UnresolvedPolicy::Reject, false),
    };
    app.open_folder_batch(
        app.batch.generation,
        folder,
        "/out".into(),
        review,
        FolderBatchKind::Cleanup,
    );
    let _ = render(&ctx, vec![], |ui| app.batch_window(ui.ctx()));
}

#[test]
fn packet_cut_track_append_and_subtitle_burn_panels_drive_requests() {
    let (ctx, client, mut app) = boot(false);
    let ffv1 = tool_asset("ffv1-1", "matroska", "ffv1");
    let h264 = tool_asset("h264-1", "matroska", "h264");
    let srt = AssetSummary {
        id: "srt-1".into(),
        display_name: "captions.srt".into(),
        bytes: "120".into(),
        stream_count: 1,
    };
    app.assets = vec![
        AssetSummary::from(ffv1.as_ref()),
        AssetSummary::from(h264.as_ref()),
        srt,
    ];
    app.select_asset(&ffv1, &ctx);
    app.output = "/cov-b2/cut.mkv".into();

    click_all(
        &ctx,
        &[
            ("Cut a Matroska source", false),
            ("Accurate FFV1 picture", true),
            ("Drop audio, subtitles, attachments and chapters", true),
        ],
        |ui| app.packet_cut_panel(ui, &ffv1),
    );
    assert!(click(&ctx, "Review accurate cut", true, |ui| app
        .packet_cut_panel(ui, &ffv1)));
    assert_eq!(client.complete(json!({})).command.id, "media.cut");
    app.receive(&ctx);
    click_all(
        &ctx,
        &[
            ("Packet copy", true),
            ("Split into separate packet-copy files", false),
            ("Add part", true),
            ("Remove", true),
            ("Enter intervals to remove", true),
        ],
        |ui| app.packet_cut_panel(ui, &ffv1),
    );

    click_all(
        &ctx,
        &[
            ("Add or replace audio and subtitles", false),
            ("Remove original tracks", false),
            ("Remove Audio stream 1", true),
            ("Strip global metadata", true),
        ],
        |ui| app.track_append_panel(ui, &ffv1),
    );
    assert!(click(&ctx, "Review track changes", true, |ui| app
        .track_append_panel(ui, &ffv1)));
    assert_eq!(client.complete(json!({})).command.id, "streams.replace");
    app.receive(&ctx);

    click_all(
        &ctx,
        &[
            ("Burn text subtitles into video", false),
            ("Select a SubRip track", true),
            ("Subtitle 3", true),
            ("Copy every original audio track", true),
            ("Copy audio 1", true),
            ("Convert PQ or HLG to BT.709 SDR", true),
        ],
        |ui| app.subtitle_burn_panel(ui, &ffv1),
    );
    assert!(click(&ctx, "Review subtitle burn", true, |ui| app
        .subtitle_burn_panel(ui, &ffv1)));
    assert_eq!(client.complete(json!({})).command.id, "subtitles.burn");
    app.receive(&ctx);

    app.select_asset(&h264, &ctx);
    app.output = "/cov-b2/burn.mkv".into();
    click_all(
        &ctx,
        &[
            ("Burn text subtitles into video", false),
            ("Select a registered SRT file", true),
            ("captions.srt", true),
            ("NVIDIA H.264 · CQP 18", true),
        ],
        |ui| app.subtitle_burn_panel(ui, &h264),
    );
    let shapes = render(&ctx, vec![], |ui| app.subtitle_burn_panel(ui, &h264));
    if let Some(pos) = find(&shapes, "NVIDIA GPU UUID", false) {
        type_at(&ctx, pos + egui::vec2(140.0, 0.0), VALID_GPU_UUID, |ui| {
            app.subtitle_burn_panel(ui, &h264)
        });
    }
    let _ = click(&ctx, "Review subtitle burn", true, |ui| {
        app.subtitle_burn_panel(ui, &h264)
    });
    if client.waiting.lock().unwrap().front().is_some() {
        assert_eq!(client.complete(json!({})).command.id, "subtitles.burn");
        app.receive(&ctx);
    }
}

#[test]
fn preview_jobs_catalog_and_observations_cover_panels_and_error_paths() {
    let (ctx, client, mut app) = boot(true);
    let asset = tool_asset("pv-1", "matroska", "h264");
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.select_asset(&asset, &ctx);
    app.fixture_project_source_frame(&asset.id, 0, 3, &ctx);
    assert_eq!(app.displayed_source_frame(&asset.id, 0), Some(3));
    assert!(app.intake_allowed(&ctx));
    app.choose_media(&ctx);
    assert!(client.intake_reply.lock().unwrap().take().is_some());
    app.waiting = false;

    click_all(
        &ctx,
        &[("Source frame preview", false), ("NVIDIA decode", false)],
        |ui| app.preview_source_panel(ui, &asset),
    );
    assert!(click(&ctx, "Decode frame", true, |ui| app
        .preview_source_panel(ui, &asset)));
    let frame_json = json!({"asset_id":asset.id,"source_sha256":asset.identity.sha256,"stream_index":0,"frame":0,"width":preview::WIDTH,"height":preview::HEIGHT,"rgba_base64":STANDARD.encode(vec![128u8; preview::RGBA_BYTES])});
    let req = client.complete(frame_json.clone());
    app.receive(&ctx);
    assert!(
        app.accept_matched_source_preview(&req, frame_json, &asset, 0, 0, &ctx)
            .is_ok()
    );
    assert!(
        app.accept_source_preview(&req, json!({"bad":true}), &ctx)
            .is_err()
    );
    app.start_source_preview_save(&asset, 0, Some(1), &ctx);
    assert!(app.source_preview.save.active());
    let _ = render(&ctx, vec![], |ui| app.preview_source_panel(ui, &asset));
    assert!(
        app.accept_matched_source_preview(&req, json!({}), &asset, 0, 0, &ctx)
            .is_err()
    );

    let remux = RemuxProgress {
        reported_out_time_us: None,
        output_bytes: Some("bad".into()),
        reported_frame_count: None,
        elapsed_ms: "100".into(),
        coalesced_updates: "0".into(),
        process_progress_ended: false,
    };
    let prog = |stage| StageProgress {
        stage,
        completed_bytes: "1".into(),
        total_bytes: "2".into(),
        elapsed_ms: "1".into(),
        coalesced_updates: "0".into(),
    };
    app.jobs = vec![
        JobRow {
            id: "job-run".into(),
            state: JobStateRow::Legacy(JobState::Running),
            output_name: "run.mkv".into(),
            artifact_id: "art-run".into(),
            remux_progress: Some(remux),
            progress: Some(prog(ProgressStage::VerifyStagingBytes)),
            warning_count: 1,
            error_code: None,
        },
        JobRow {
            id: "job-done".into(),
            state: JobStateRow::Media(MediaJobState::Succeeded),
            output_name: "done.mkv".into(),
            artifact_id: "art-done".into(),
            remux_progress: None,
            progress: Some(prog(ProgressStage::VerifySourceBytes)),
            warning_count: 0,
            error_code: Some("INFO".into()),
        },
    ];
    app.artifact_manifest = Some(serde_json::from_value(json!({"schema_version":1,"suggested_name":"done.mkv","artifact_id":"art-done","manifest_uri":"nw://artifacts/art-done","job_id":"job-done","plan_id":"p1","mime_type":"video/x-matroska","encoded_byte_count":"2048","sha256":sha("aa"),"availability":"available","expires_at":null,"retrieval_methods":["chunked"],"bytes_route":"/bytes","max_chunk_bytes":65536})).unwrap());
    let _ = click(&ctx, "Save verified copy…", true, |ui| app.jobs(ui));
    assert!(app.save_control.is_some());
    let _ = click(&ctx, "Cancel client copy", true, |ui| app.jobs(ui));
    if let Some(reply) = client.save_reply.lock().unwrap().take() {
        reply(Ok(SaveReceipt {
            artifact_id: "art-done".into(),
            encoded_byte_count: "2048".into(),
            sha256: sha("aa"),
            destination: "/cov-b2/saved.mkv".into(),
            warnings: vec![],
        }));
    }
    app.save_control = None;

    app.volume_measurement = Some(serde_json::from_value::<VolumeMeasurement>(json!({"asset_id":asset.id,"source_sha256":asset.identity.sha256,"stream_index":1,"peak":{"kind":"silence"},"rms":{"kind":"finite","micro_db":-3000000},"samples_per_channel":"100"})).unwrap());
    app.loudness_measurement = Some(serde_json::from_value::<LoudnessMeasurement>(json!({"asset_id":asset.id,"source_sha256":asset.identity.sha256,"stream_index":1,"integrated_centi_lufs":null,"true_peak_centi_dbtp":null,"range_centi_lu":100,"gate_centi_lufs":-3000})).unwrap());
    app.audio_track_report = Some(serde_json::from_value::<AudioTrackReport>(json!({"asset_id":asset.id,"source_sha256":asset.identity.sha256,"tracks":[{"stream_index":1,"sample_rate":48000,"channels":2,"channel_layout":"stereo","decoded_pcm_sha256":sha("99")}],"duplicate_groups":[]})).unwrap());
    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        let _ = render(&ctx, vec![], |ui| {
            app.catalog(ui);
            app.volume_panel(ui, &asset);
            app.observations_panel(ui, &asset);
        });
    }
    click_all(
        &ctx,
        &[("Packets and decoded frames", false), ("Frames", true)],
        |ui| app.observations_panel(ui, &asset),
    );
    assert!(click(&ctx, "Scan stream", true, |ui| app
        .observations_panel(ui, &asset)));
    let obs: ObsReport = serde_json::from_value(json!({"selection":{"asset_id":asset.id,"stream_index":0,"kind":"frames","first":0,"limit":16},"source_sha256":asset.identity.sha256,"ffprobe_sha256":sha("56"),"time_base":{"num":"1","den":"25"},"observed":"1","rows":[{"ordinal":"0","pts":null,"dts":null,"duration":{"num":"1","den":"25"},"detail":{"kind":"frame","key_frame":true,"picture_type":"I","width":640,"height":360,"samples_per_channel":1024}}]})).unwrap();
    assert_eq!(
        client.complete(json!(obs)).command.id,
        "media.analyze.stream"
    );
    app.receive(&ctx);
    let _ = render(&ctx, vec![], |ui| app.observations_panel(ui, &asset));
}
