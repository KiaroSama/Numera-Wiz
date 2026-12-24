//! Headless rendering and response-handler tests for Studio overlays, batches, and folders.

use super::{
    Action, Asset, AssetSummary, WizApp,
    batches::FolderBatchKind,
    root_test_cases::Port,
    theme::{self, ThemeKind},
};
use eframe::egui;
use nw_domain::{
    batches::{
        BatchPlanReview, BatchResult, BatchSummary, CleanupOutcome, CompanionResultCounts,
        ExtractKind, ExtractSelector, FailurePolicy, FolderBatchExclusion, FolderBatchReview,
        FolderIntakeFailure, FolderIntakeFailures, ItemResult, MediaResultCounts, PlanReference,
        PlannedItemView, ReviewedExtraction, UnresolvedIndex, UnresolvedPolicy,
    },
    events,
    ingest::{
        CompanionIntakePolicy, FolderCompanionSource, FolderEntryKind, FolderEntryOutcome,
        FolderEntryReview, FolderIntakeLimits, FolderReview, RegisterFolderInput,
    },
    mux::{CleanAction, Stream, StreamKind},
    plans::CollisionPolicy,
    records::{FileIdentity, JobState, MediaProbe},
    time::{Rational, TimeRange},
    views::ErrorView,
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

fn send_escape(ctx: &egui::Context, app: &mut WizApp) {
    let ev = vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }];
    ctx.run_ui(raw_input(1440.0, 900.0, ev), |ui| app.draw_ui(ui))
        .drop_without_applying_deltas();
}

fn sample_asset(id: &str) -> Arc<Asset> {
    Arc::new(Asset {
        source_object: None,
        id: id.into(),
        creator: "studio-overlays-test".into(),
        display_name: format!("{id}.mkv"),
        identity: FileIdentity {
            path: format!("/studio-test/{id}.mkv"),
            bytes: "1048576".into(),
            sha256: sha("ab"),
        },
        probe: MediaProbe {
            probe_timeout: None,
            stream_details: BTreeMap::new(),
            streams: vec![
                Stream {
                    index: 0,
                    kind: StreamKind::Video,
                    codec: "h264".into(),
                    tags: BTreeMap::new(),
                    dispositions: BTreeSet::new(),
                },
                Stream {
                    index: 1,
                    kind: StreamKind::Audio,
                    codec: "flac".into(),
                    tags: BTreeMap::from([("language".into(), "eng".into())]),
                    dispositions: BTreeSet::new(),
                },
            ],
            format: "matroska,webm".into(),
            container_duration: None,
            global_tags: BTreeMap::new(),
            chapters: json!([]),
            verification_scope: "Overlay fixture".into(),
        },
    })
}

fn boot_app() -> (egui::Context, Arc<Port>, WizApp) {
    let ctx = egui::Context::default();
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "studio-overlays-test".into());
    app.studio_mode = super::filmcraft_dock::StudioMode::ImportTools;
    port.complete(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    port.complete(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);
    (ctx, port, app)
}

fn render_expanded(ctx: &egui::Context, app: &mut WizApp) -> Vec<egui::epaint::ClippedShape> {
    ctx.memory_mut(|m| m.set_everything_is_visible(true));
    let out = ctx.run_ui(raw_input(1440.0, 1200.0, vec![]), |ui| {
        app.draw_ui(ui);
        app.batch_window(ui.ctx());
        app.folder_window(ui.ctx());
    });
    assert!(!out.shapes.is_empty());
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    shapes
}

fn render_window(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    f: impl FnOnce(&mut egui::Ui),
) -> Vec<egui::epaint::ClippedShape> {
    ctx.memory_mut(|m| m.set_everything_is_visible(true));
    let mut f = Some(f);
    let out = ctx.run_ui(raw_input(1280.0, 1400.0, events), |ui| {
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

fn folder_review(complete: bool, with_failures: bool) -> FolderReview {
    let mk = |index, rel: &str, kind, outcome, identity, asset_id: Option<&str>, error| {
        FolderEntryReview {
            index,
            relative_path: rel.into(),
            kind,
            outcome,
            identity,
            source_object: None,
            asset_id: asset_id.map(str::to_owned),
            error,
        }
    };
    let mut entries = vec![
        mk(
            0,
            "ep01.mkv",
            FolderEntryKind::Media,
            FolderEntryOutcome::Registered,
            Some(FileIdentity {
                path: "/intake/ep01.mkv".into(),
                bytes: "1024".into(),
                sha256: sha("11"),
            }),
            Some("asset-ep01"),
            None,
        ),
        mk(
            1,
            "notes.txt",
            FolderEntryKind::Companion,
            FolderEntryOutcome::CompanionInventoried,
            Some(FileIdentity {
                path: "/intake/notes.txt".into(),
                bytes: "64".into(),
                sha256: sha("22"),
            }),
            None,
            None,
        ),
        mk(
            2,
            "extra.srt",
            FolderEntryKind::Companion,
            FolderEntryOutcome::CompanionExcluded,
            None,
            None,
            None,
        ),
        mk(
            3,
            "sub",
            FolderEntryKind::Directory,
            FolderEntryOutcome::Excluded,
            None,
            None,
            None,
        ),
    ];
    if with_failures {
        entries.push(mk(
            4,
            "broken.mkv",
            FolderEntryKind::Media,
            FolderEntryOutcome::ProbeFailed,
            None,
            None,
            Some(ErrorView {
                code: "PROBE_FAILED".into(),
                message: Some("Corrupt header".into()),
                retryable: false,
            }),
        ));
        entries.push(mk(
            5,
            "link.bin",
            FolderEntryKind::Other,
            FolderEntryOutcome::Rejected,
            None,
            None,
            Some(ErrorView {
                code: "REJECTED".into(),
                message: None,
                retryable: false,
            }),
        ));
    }
    FolderReview {
        schema_version: 1,
        id: "snap-01".into(),
        hash: sha("33"),
        created_at: "1700000000".into(),
        root: "/intake".into(),
        input: RegisterFolderInput {
            path: "/intake".into(),
            recursive: true,
            exclude_relative: vec!["sub".into()],
            companion_policy: CompanionIntakePolicy::Inventory,
            probe_timeout: Some(nw_domain::execution::DeadlinePolicy::Finite { seconds: 30 }),
        },
        limits: FolderIntakeLimits::default(),
        complete,
        visited_entries: entries.len() as u32,
        visited_directories: 2,
        scan_error: (!complete).then(|| ErrorView {
            code: "LIMIT_REACHED".into(),
            message: Some("Scan stopped early".into()),
            retryable: true,
        }),
        entries: if complete || with_failures {
            entries
        } else {
            vec![]
        },
    }
}

fn batch_plan(snapshot: Option<&FolderReview>, failure_policy: FailurePolicy) -> BatchPlanReview {
    let range = TimeRange {
        start: Rational::new(0, 1).unwrap(),
        end: Rational::new(10, 1).unwrap(),
    };
    let folder_intake = snapshot.map(|s| FolderIntakeFailures {
        snapshot_id: s.id.clone(),
        snapshot_hash: s.hash.clone(),
        failures: vec![FolderIntakeFailure {
            index: 4,
            outcome: FolderEntryOutcome::ProbeFailed,
            error_code: "PROBE_FAILED".into(),
        }],
    });
    BatchPlanReview {
        schema_version: 1,
        id: "bplan-01".into(),
        hash: sha("44"),
        created_at: "100".into(),
        expires_at: "900".into(),
        failure_policy,
        unresolved_policy: UnresolvedPolicy::Reject,
        unresolved: vec![UnresolvedIndex {
            kind: StreamKind::Audio,
            source_index: 9,
        }],
        items: vec![
            PlannedItemView {
                output_collision_policy: Some(CollisionPolicy::ReplaceReviewed),
                index: 0,
                asset_id: "asset-ep01".into(),
                source_sha256: sha("11"),
                source_bytes: "1024".into(),
                output_name: "ep01-out.mkv".into(),
                output_path: Some("/out/ep01-out.mkv".into()),
                plan: Some(PlanReference {
                    id: "plan-01".into(),
                    hash: sha("55"),
                }),
                action: Some(CleanAction::Remux),
                error: None,
                companion: None,
                extraction: Some(ReviewedExtraction {
                    selector: ExtractSelector {
                        kind: ExtractKind::Audio,
                        ordinal: 1,
                    },
                    source_index: Some(1),
                }),
                packet_cut: Some(range),
            },
            PlannedItemView {
                output_collision_policy: None,
                index: 1,
                asset_id: "asset-bad".into(),
                source_sha256: sha("66"),
                source_bytes: "256".into(),
                output_name: "bad.mkv".into(),
                output_path: None,
                plan: None,
                action: None,
                error: Some(ErrorView {
                    code: "STREAM_NOT_FOUND".into(),
                    message: Some("Track absent".into()),
                    retryable: false,
                }),
                companion: Some(FolderCompanionSource {
                    snapshot_id: "snap-01".into(),
                    index: 1,
                    snapshot_creator: None,
                }),
                extraction: None,
                packet_cut: None,
            },
        ],
        folder_intake,
    }
}

fn batch_result() -> BatchResult {
    let states = [
        (Some(JobState::Queued), None, None),
        (Some(JobState::Running), None, None),
        (Some(JobState::Verifying), None, None),
        (Some(JobState::Publishing), None, None),
        (
            Some(JobState::Succeeded),
            Some(CleanupOutcome::Remuxed),
            Some("art-1"),
        ),
        (
            Some(JobState::Succeeded),
            Some(CleanupOutcome::CopiedUnchanged),
            Some("art-2"),
        ),
        (
            Some(JobState::Skipped),
            Some(CleanupOutcome::SkippedNoAudioMatch),
            None,
        ),
        (Some(JobState::Failed), None, None),
        (Some(JobState::Cancelled), None, None),
        (Some(JobState::Interrupted), None, None),
        (None, None, None),
    ];
    let items = states
        .into_iter()
        .enumerate()
        .map(|(i, (state, cleanup_outcome, art))| {
            let is_failed = matches!(state, Some(JobState::Failed));
            let job_id = state.as_ref().map(|_| format!("job-{i}"));
            let action = state.as_ref().map(|_| CleanAction::Remux);
            ItemResult {
                index: i as u32,
                asset_id: format!("asset-{i}"),
                output_name: format!("out-{i}.mkv"),
                job_id,
                state,
                action,
                artifact_id: art.map(str::to_owned),
                source_bytes: "1000".into(),
                output_bytes: art.map(|_| "900".into()),
                cleanup_outcome,
                error: is_failed.then(|| ErrorView {
                    code: "MUX_FAILED".into(),
                    message: Some("Mux exited non-zero".into()),
                    retryable: false,
                }),
                companion: (i == 5).then(|| FolderCompanionSource {
                    snapshot_id: "snap-01".into(),
                    index: 1,
                    snapshot_creator: None,
                }),
            }
        })
        .collect();
    BatchResult {
        schema_version: 1,
        id: "batch-01".into(),
        plan_id: "bplan-01".into(),
        plan_hash: sha("44"),
        total: 11,
        finished: 7,
        succeeded: 2,
        skipped: 1,
        failed: 1,
        cancelled: 1,
        interrupted: 1,
        complete: false,
        outcome: "in_progress".into(),
        successful_video_input_bytes: "2000".into(),
        successful_video_output_bytes: "1800".into(),
        successful_video_size_delta_bytes: "-200".into(),
        media: MediaResultCounts::default(),
        companions: CompanionResultCounts::default(),
        items,
        folder_intake: Some(FolderIntakeFailures {
            snapshot_id: "snap-01".into(),
            snapshot_hash: sha("33"),
            failures: vec![FolderIntakeFailure {
                index: 4,
                outcome: FolderEntryOutcome::ProbeFailed,
                error_code: "PROBE_FAILED".into(),
            }],
        }),
    }
}

#[test]
fn folder_window_renders_complete_and_incomplete_snapshots_with_batch_controls() {
    let (ctx, port, mut app) = boot_app();
    app.folder.open = true;
    assert!(
        find_text(
            &render_window(&ctx, vec![], |ui| app.folder_controls(ui)),
            "Folder",
        )
        .is_some()
    );

    send_json(
        &ctx,
        &port,
        &mut app,
        "assets.register_folder",
        json!({}),
        Action::FolderRegister,
        json!(folder_review(true, false)),
    );
    port.complete(empty_page("assets-after-folder", "assets.summary.v1"));
    app.receive(&ctx);
    let _ = render_expanded(&ctx, &mut app);

    send_json(
        &ctx,
        &port,
        &mut app,
        "assets.folder_inspect",
        json!({"id":"snap-01"}),
        Action::FolderInspect,
        json!(folder_review(true, true)),
    );
    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        let shapes = render_window(&ctx, vec![], |ui| app.folder_window(ui.ctx()));
        assert!(find_text(&shapes, "snap-01").is_some());
        if let Some(pos) = find_text(&shapes, "Preserve source tree") {
            let _ = render_window(&ctx, click_event(pos), |ui| app.folder_window(ui.ctx()));
        }
    }

    let asset = sample_asset("asset-ep01");
    send_json(
        &ctx,
        &port,
        &mut app,
        "assets.inspect",
        json!({"id":"asset-ep01"}),
        Action::FolderBatchAsset,
        json!(asset.as_ref()),
    );
    assert!(app.batch.contains("asset-ep01"));
    send_json(
        &ctx,
        &port,
        &mut app,
        "assets.inspect",
        json!({"id":"asset-ep01"}),
        Action::FolderOpenAsset,
        json!(asset.as_ref()),
    );
    assert!(!app.folder.open);

    app.folder.open = true;
    send_json(
        &ctx,
        &port,
        &mut app,
        "assets.folder_inspect",
        json!({"id":"snap-01"}),
        Action::FolderInspect,
        json!(folder_review(false, false)),
    );
    let _ = render_window(&ctx, vec![], |ui| app.folder_window(ui.ctx()));
    send_escape(&ctx, &mut app);
    assert!(!app.folder.open);
}

#[test]
fn folder_batch_plan_acceptance_and_mismatch_paths() {
    let (ctx, port, mut app) = boot_app();
    let snapshot = folder_review(true, false);
    send_json(
        &ctx,
        &port,
        &mut app,
        "assets.folder_inspect",
        json!({"id":"snap-01"}),
        Action::FolderInspect,
        json!(snapshot),
    );
    let mut plan = batch_plan(None, FailurePolicy::RejectAll);
    plan.items.truncate(1);
    let review = FolderBatchReview {
        snapshot_id: snapshot.id.clone(),
        snapshot_hash: snapshot.hash.clone(),
        excluded: snapshot
            .entries
            .iter()
            .filter(|e| e.outcome != FolderEntryOutcome::Registered)
            .map(|e| FolderBatchExclusion {
                index: e.index,
                outcome: e.outcome,
            })
            .collect(),
        plan,
    };
    let mut req = nw_domain::commands::Request::query(
        "streams.clean.folder_batch_plan",
        json!({"snapshot_id":snapshot.id,"snapshot_hash":snapshot.hash,"output_root":"/out","intent":{"audio_selection":{"selector":{"mode":"all"},"no_match":"skip_file"},"subtitle_selection":{"selector":{"mode":"all"},"no_match":"allow_empty"},"audio_order":[],"subtitle_order":[],"stream_tag_patches":[],"disposition_patches":[],"preservation":{"additional_video":true,"attached_pictures":true,"attachments":true,"data":true,"unknown":true,"global_tags":true,"stream_tags":true,"chapters":true,"dispositions":true}},"file_times":"preserve_best_effort","execution_limits":{"probe":{"mode":"finite","seconds":120},"operation":{"mode":"finite","seconds":10800}},"failure_policy":"reject_all","unresolved_policy":"reject"}),
    );
    req.request_id = "f-plan-1".into();
    app.receive_folder_batch_plan(app.batch.generation, &req, json!(review))
        .unwrap();
    assert!(app.batch.open && app.batch.is_folder_review());
    assert!(find_text(&render_expanded(&ctx, &mut app), "Folder cleanup batch").is_some());

    let snap_arc = Arc::new(snapshot);
    for (kind, expected) in [
        (FolderBatchKind::Encode, "Folder H.264 export"),
        (FolderBatchKind::Extract, "Folder stream extraction"),
    ] {
        app.open_folder_batch(
            app.batch.generation,
            snap_arc.clone(),
            "/out".into(),
            review.clone(),
            kind,
        );
        assert!(find_text(&render_expanded(&ctx, &mut app), expected).is_some());
    }
    let mut bad = review;
    bad.snapshot_hash = sha("ff");
    assert!(
        app.receive_folder_batch_plan(app.batch.generation, &req, json!(bad))
            .is_err()
    );
}

#[test]
fn batch_window_exercises_explicit_extract_plan_results_and_history() {
    let (ctx, _port, mut app) = boot_app();
    let asset = sample_asset("batch-01");
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.batch_select(&app.assets[0].clone(), true);
    app.batch.open = true;

    app.receive_batch(
        Action::BatchOutput(app.batch.generation, 0),
        json!({"output":"/out/batch-01.mkv"}),
    )
    .unwrap();
    app.receive_batch(
        Action::BatchOutput(app.batch.generation.wrapping_add(1), 0),
        json!({"output":"/out/stale.mkv"}),
    )
    .unwrap();
    app.receive_batch(
        Action::BatchPlan(app.batch.generation),
        json!(batch_plan(
            Some(&folder_review(true, true)),
            FailurePolicy::ContinueWithRejected
        )),
    )
    .unwrap();
    app.receive_batch(Action::BatchInspect, json!(batch_result()))
        .unwrap();
    app.receive_batch(
        Action::BatchHistory,
        json!({"schema_version":1,"project_revision":null,"snapshot_id":"bh-1","snapshot_expires_at":"60","projection":"batches.summary.v1","items":[BatchSummary { id:"batch-01".into(), plan_id:"bplan-01".into(), total:11, accepted_at:"100".into() }],"next_cursor":"bh-next","event_cursor":null,"total_count":1,"count_accuracy":"exact"}),
    )
    .unwrap();
    app.inspect = "selected plan diagnostic".into();
    app.error = Some("batch warning".into());

    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        assert!(find_text(&render_expanded(&ctx, &mut app), "Reviewed proposal").is_some());
    }
    if let Some(pos) = find_text(&render_expanded(&ctx, &mut app), "Extract streams") {
        ctx.run_ui(raw_input(1440.0, 1200.0, click_event(pos)), |ui| {
            app.batch_window(ui.ctx())
        })
        .drop_without_applying_deltas();
        let _ = render_expanded(&ctx, &mut app);
    }
    app.receive_batch(Action::BatchCancel, json!({})).unwrap();
    app.receive_batch(Action::BatchSubmit, json!({"batch_id":"batch-02"}))
        .unwrap();
    app.batch_history_expired();
}

#[test]
fn command_workspace_and_events_overlays_render_populated_states() {
    let (ctx, port, mut app) = boot_app();
    app.command_workspace.open = true;
    app.command_workspace.accept_catalog(json!({"commands":[{"id":"assets.list","label":"List assets"},{"id":"commands.list","label":"List commands"}]})).unwrap();
    let _ = render_expanded(&ctx, &mut app);
    app.command_workspace.open = false;

    app.event_window.open = true;
    send_json(
        &ctx,
        &port,
        &mut app,
        events::LIST,
        json!({"filter":{},"limit":64}),
        Action::PresentationEvents,
        json!({"owner_epoch":"00000000-0000-0000-0000-000000000001","through":"2","filter":{},"entries":[{"sequence":"2","command":"assets.list","outcome":"completed","code":"OK"},{"sequence":"1","command":"plans.create","outcome":"failed","code":"VALIDATION_ERROR"}]}),
    );
    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        assert!(find_text(&render_expanded(&ctx, &mut app), "Events").is_some());
    }

    send_json(
        &ctx,
        &port,
        &mut app,
        "capabilities.inspect",
        json!({}),
        Action::Capabilities,
        json!({"fingerprint":sha("77"),"ffmpeg":{"sha256":sha("88"),"bytes":"1024"},"ffprobe":{"sha256":sha("99"),"bytes":"512"},"advertised":{"license":"LGPL-2.1-or-later","encoders":["libx264","aac"],"decoders":["h264"],"filters":["scale"],"demuxers":["matroska"],"muxers":["matroska"],"pixel_formats":["yuv420p"],"sample_formats":["s16"],"hardware_accelerators":["cuda"]},"cpu_round_trip":"exercised","hardware":"unknown","nvenc":{"h264_nvenc":"unavailable","hevc_nvenc":"unavailable"}}),
    );
    assert!(app.capability_report.is_some());
    app.studio_tool = super::studio_shell::MediaToolTab::System;
    app.event_window.open = false;
    let _ = render_expanded(&ctx, &mut app);
}
