//! Headless egui rendering and state-transition tests for Numera Wiz Studio.

use super::{
    Action, Asset, AssetSummary, WizApp,
    effects_panel::EffectCategory,
    jobs::{JobRow, State as JobStateRow},
    root_test_cases::Port,
    studio_shell::MediaToolTab,
    theme::{self, ThemeKind},
};
use eframe::egui;
use nw_domain::{
    media_execution::MediaJobState,
    mux::{Stream, StreamKind},
    records::{FileIdentity, JobState, MediaProbe},
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn raw_input(width: f32, height: f32) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, height),
        )),
        ..egui::RawInput::default()
    }
}

fn empty_page(snapshot: &str, projection: &str) -> serde_json::Value {
    json!({
        "schema_version": 1,
        "project_revision": null,
        "snapshot_id": snapshot,
        "snapshot_expires_at": "30",
        "projection": projection,
        "items": [],
        "next_cursor": null,
        "event_cursor": null,
        "total_count": 0,
        "count_accuracy": "exact"
    })
}

fn sample_asset(id: &str) -> Arc<Asset> {
    let mut stream_details = BTreeMap::new();
    stream_details.insert(
        0,
        json!({"width": 1920, "height": 1080, "pix_fmt": "yuv420p", "r_frame_rate": "24000/1001"}),
    );
    stream_details.insert(
        1,
        json!({"sample_fmt": "s16", "bits_per_raw_sample": "16", "channels": 2, "channel_layout": "stereo", "sample_rate": "48000"}),
    );
    stream_details.insert(2, json!({"duration": "12.0"}));

    let mut video_tags = BTreeMap::new();
    video_tags.insert("language".into(), "und".into());
    let mut audio_tags = BTreeMap::new();
    audio_tags.insert("language".into(), "eng".into());
    audio_tags.insert("title".into(), "Stereo Mix".into());
    let mut sub_tags = BTreeMap::new();
    sub_tags.insert("language".into(), "eng".into());
    let mut default_disp = BTreeSet::new();
    default_disp.insert("default".into());

    Arc::new(Asset {
        source_object: None,
        id: id.into(),
        creator: "studio-ui-test".into(),
        display_name: format!("{id}.mkv"),
        identity: FileIdentity {
            path: format!("/studio-test/{id}.mkv"),
            bytes: "1048576".into(),
            sha256: "ab".repeat(32),
        },
        probe: MediaProbe {
            probe_timeout: None,
            stream_details,
            streams: vec![
                Stream {
                    index: 0,
                    kind: StreamKind::Video,
                    codec: "h264".into(),
                    tags: video_tags,
                    dispositions: default_disp.clone(),
                },
                Stream {
                    index: 1,
                    kind: StreamKind::Audio,
                    codec: "flac".into(),
                    tags: audio_tags,
                    dispositions: default_disp,
                },
                Stream {
                    index: 2,
                    kind: StreamKind::Subtitle,
                    codec: "ass".into(),
                    tags: sub_tags,
                    dispositions: BTreeSet::new(),
                },
            ],
            format: "matroska,webm".into(),
            container_duration: None,
            global_tags: BTreeMap::from([("title".into(), "Studio Fixture".into())]),
            chapters: json!([]),
            verification_scope: "Headless UI rendering fixture".into(),
        },
    })
}

fn boot_app() -> (egui::Context, Arc<Port>, WizApp) {
    let ctx = egui::Context::default();
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "studio-ui-test".into());
    app.studio_mode = super::filmcraft_dock::StudioMode::ImportTools;
    port.complete(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    port.complete(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);
    (ctx, port, app)
}

fn render_frame(ctx: &egui::Context, app: &mut WizApp) {
    let output = ctx.run_ui(raw_input(1440.0, 900.0), |ui| {
        app.draw_ui(ui);
    });
    assert!(!output.shapes.is_empty(), "Studio frame must emit shapes");
    output.drop_without_applying_deltas();
}

#[test]
fn renders_all_themes_and_empty_tool_tabs_headlessly() {
    let (ctx, _port, mut app) = boot_app();
    for kind in ThemeKind::ALL {
        app.theme_kind = kind;
        app.cached_tokens = theme::apply_theme(&ctx, kind);
        let tokens = app.current_tokens();
        assert_eq!(tokens.kind, kind);
        for tab in MediaToolTab::ALL {
            app.studio_tool = tab;
            render_frame(&ctx, &mut app);
        }
    }
}

#[test]
fn renders_all_tool_tabs_with_populated_media_jobs_and_status() {
    let (ctx, _port, mut app) = boot_app();
    let asset = sample_asset("clip-01");
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.select_asset(&asset, &ctx);
    app.source = asset.identity.path.clone();
    app.output = "/studio-test/clip-01-clean.mkv".into();
    app.error = Some("Synthetic warning banner".into());
    app.status = "Preview ready".into();
    app.jobs = vec![
        JobRow {
            id: "job-1".into(),
            state: JobStateRow::Legacy(JobState::Succeeded),
            output_name: "clip-01-clean.mkv".into(),
            artifact_id: "job-job-1".into(),
            remux_progress: None,
            progress: None,
            warning_count: 1,
            error_code: None,
        },
        JobRow {
            id: "job-2".into(),
            state: JobStateRow::Media(MediaJobState::Failed),
            output_name: "media-job-2.mkv".into(),
            artifact_id: "media-job-2-output".into(),
            remux_progress: None,
            progress: None,
            warning_count: 0,
            error_code: Some("CODEC_UNAVAILABLE".into()),
        },
    ];
    app.inspect = "commands.list preview".into();

    for tab in MediaToolTab::ALL {
        app.studio_tool = tab;
        render_frame(&ctx, &mut app);
    }
}

#[test]
fn renders_effects_catalog_across_categories_and_search_states() {
    let (ctx, _port, mut app) = boot_app();
    app.effects_ui.open = true;

    for category in [
        EffectCategory::All,
        EffectCategory::ColorAndGrade,
        EffectCategory::VideoTools,
        EffectCategory::AudioAndLoudness,
        EffectCategory::CaptionsAndArt,
        EffectCategory::DeliveryPresets,
    ] {
        app.effects_ui.category = category;
        app.effects_ui.query.clear();
        render_frame(&ctx, &mut app);
    }

    app.effects_ui.category = EffectCategory::All;
    app.effects_ui.query = "LUFS".into();
    render_frame(&ctx, &mut app);

    app.effects_ui.query = "nonexistent-filter-xyz".into();
    render_frame(&ctx, &mut app);

    let asset = sample_asset("clip-fx");
    app.assets = vec![AssetSummary::from(asset.as_ref())];
    app.select_asset(&asset, &ctx);
    app.effects_ui.query.clear();
    render_frame(&ctx, &mut app);
}

#[test]
fn renders_command_project_event_folder_and_batch_overlays() {
    let (ctx, port, mut app) = boot_app();

    // Command workspace
    app.command_workspace.open = true;
    render_frame(&ctx, &mut app);
    app.command_workspace.open = false;

    // Projects workspace
    app.projects.active = true;
    render_frame(&ctx, &mut app);
    app.projects.active = false;

    // Events window
    app.event_window.open = true;
    render_frame(&ctx, &mut app);
    app.event_window.open = false;

    // Batch window with candidate
    let asset = sample_asset("batch-01");
    let summary = AssetSummary::from(asset.as_ref());
    app.assets = vec![summary.clone()];
    app.batch_select(&summary, true);
    app.batch.open = true;
    render_frame(&ctx, &mut app);
    app.batch.open = false;

    // Folder window (disables background shell)
    app.folder.open = true;
    render_frame(&ctx, &mut app);
    app.folder.open = false;

    // Retry-needed state header pill & button
    app.query("commands.list", json!({}), Action::Inspect, &ctx);
    app.waiting = false;
    render_frame(&ctx, &mut app);
    let _ = port.complete(json!({"commands": []}));
    app.receive(&ctx);
}

#[test]
fn studio_header_theme_tokens_have_distinct_surfaces() {
    let dark = theme::Tokens::for_kind(ThemeKind::Dark);
    let medium = theme::Tokens::for_kind(ThemeKind::Medium);
    let light = theme::Tokens::for_kind(ThemeKind::Light);

    assert_ne!(dark.app_bg, light.app_bg);
    assert_ne!(dark.app_bg, medium.app_bg);
    assert_ne!(medium.app_bg, light.app_bg);
    assert_ne!(dark.panel_bg, dark.card_bg);
    assert_ne!(light.text, light.app_bg);
}

#[test]
fn renders_gpu_panel_in_active_and_fallback_states() {
    use nw_domain::gpu_accel::{
        GpuBackend, GpuBackendProbe, GpuBenchmarkCodec, GpuBenchmarkReport, GpuBenchmarkRun,
        GpuPolicy, GpuStatusReport,
    };

    let (ctx, _port, mut app) = boot_app();
    app.studio_tool = MediaToolTab::System;

    // Fallback state
    app.gpu_ui.accept_status(GpuStatusReport {
        policy: GpuPolicy::default(),
        active_backend: GpuBackend::CpuFallback,
        zero_copy_active: false,
        ui_renderer: "egui Glow (OpenGL Hardware Preferred)".into(),
        hardware_accelerators: vec!["cuda".into(), "vulkan".into()],
        backends: vec![],
        gpu_filters: vec!["scale_cuda".into()],
        fallback_reason: Some("No GPU verified on headless host".into()),
    });
    assert_eq!(app.gpu_ui.header_badge().0, "GPU: CPU");
    render_frame(&ctx, &mut app);

    // Active CUDA state with benchmark metrics across all themes
    app.gpu_ui.accept_status(GpuStatusReport {
        policy: GpuPolicy::default(),
        active_backend: GpuBackend::Cuda,
        zero_copy_active: true,
        ui_renderer: "egui Glow (OpenGL Hardware Preferred)".into(),
        hardware_accelerators: vec!["cuda".into(), "vulkan".into()],
        backends: vec![GpuBackendProbe {
            backend: GpuBackend::Cuda,
            available: true,
            verified_encode: true,
            verified_decode: true,
            encoders: vec!["h264_nvenc".into(), "hevc_nvenc".into()],
            decoders: vec!["h264".into()],
            filters: vec!["scale_cuda".into(), "pad_cuda".into()],
            zero_copy_supported: true,
            reason: None,
        }],
        gpu_filters: vec!["scale_cuda".into(), "pad_cuda".into()],
        fallback_reason: None,
    });
    app.gpu_ui.benchmark = Some(GpuBenchmarkReport {
        codec: GpuBenchmarkCodec::H264,
        width: 1280,
        height: 720,
        frames: 60,
        gpu: Some(GpuBenchmarkRun {
            path: "gpu".into(),
            backend: GpuBackend::Cuda,
            encoder: "h264_nvenc".into(),
            zero_copy: true,
            frames: 60,
            elapsed_ms: 120,
            fps: 500.0,
            output_bytes: 0,
        }),
        cpu: GpuBenchmarkRun {
            path: "cpu".into(),
            backend: GpuBackend::CpuFallback,
            encoder: "libx264".into(),
            zero_copy: false,
            frames: 60,
            elapsed_ms: 600,
            fps: 100.0,
            output_bytes: 0,
        },
        speedup_factor: Some(5.0),
        fallback_reason: None,
    });
    assert_eq!(app.gpu_ui.header_badge().0, "GPU: CUDA");
    for kind in ThemeKind::ALL {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        render_frame(&ctx, &mut app);
    }
}

#[test]
fn effects_workspace_renders_quick_tools_and_full_481_catalog() {
    use super::effects_panel::{CatalogSection, CatalogViewState};
    use nw_domain::effect_catalog::{self, EffectDisposition, EffectDomain};

    let (ctx, _port, mut app) = boot_app();
    app.effects_ui.open = true;
    render_frame(&ctx, &mut app);

    let state_id = egui::Id::unique("nw_effect_catalog_state");
    let unsupported_id = effect_catalog::catalog()
        .iter()
        .find(|e| e.disposition == EffectDisposition::Unsupported)
        .expect("at least one unsupported effect")
        .capability_id
        .to_owned();

    // Full catalog with admitted effect selected
    ctx.data_mut(|d| {
        d.insert_temp(
            state_id,
            CatalogViewState {
                section: CatalogSection::FullCatalog,
                search: "blur".into(),
                domain: Some(EffectDomain::Video),
                gpu_only: true,
                runnable_only: true,
                page: 0,
                selected_id: Some("nw.video.blur.bilateral".into()),
            },
        );
    });
    for kind in ThemeKind::ALL {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        render_frame(&ctx, &mut app);
    }

    // Full catalog with unsupported effect selected and no search filter
    ctx.data_mut(|d| {
        d.insert_temp(
            state_id,
            CatalogViewState {
                section: CatalogSection::FullCatalog,
                search: String::new(),
                domain: None,
                gpu_only: false,
                runnable_only: false,
                page: 0,
                selected_id: Some(unsupported_id),
            },
        );
    });
    render_frame(&ctx, &mut app);
}
