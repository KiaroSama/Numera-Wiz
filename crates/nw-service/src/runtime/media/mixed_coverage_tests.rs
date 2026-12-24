//! Focused offline coverage tests for mixed media, browser segments, effects, GPU, and mandate routes.
use super::*;
use crate::runtime::{media::mixed::MixedInputs, projects::HeldSource, scheduler::MediaDispatch};
use nw_domain::{
    commands::ProjectRef,
    effect_catalog, gpu_accel,
    media::{CapturedOccurrence, OccurrenceSource, RenderContractV2, capture_mixed},
    media_execution::MediaJobState,
    media_v2_execution::{MediaJobV2, MixedJobKind, MixedReservation},
    preview::{ProgramPreviewResolution, ProgramSegmentInput},
    projects::TrackKind,
    time::{Rational, TimeRange},
};
use std::{collections::BTreeMap, sync::Arc};
async fn open_service() -> (tempfile::TempDir, Arc<Service>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = Service::open(dir.path().join("data"), None)
        .await
        .expect("open service");
    (dir, service)
}

async fn write_cmd(
    service: &Arc<Service>,
    context: &Context,
    scope: &str,
    project: Option<(&str, &str)>,
    command: &str,
    key: &str,
    params: Value,
) -> Response {
    let mut request = Request::query(command, params);
    request.replay_scope = Some(scope.into());
    request.idempotency_key = Some(key.into());
    request.project = project.map(|(id, revision)| ProjectRef {
        id: id.into(),
        expected_revision: Some(revision.into()),
    });
    service.dispatch(context.clone(), request).await
}

async fn create_solid_project(service: &Arc<Service>) -> (Context, String, String, String) {
    let actor = service.profile_context("browser").expect("browser context");
    let scope = service
        .store
        .issue_scope_with_clock(&actor.principal, || service.clock.now())
        .expect("issue replay scope");
    let created = write_cmd(
        service,
        &actor,
        &scope,
        None,
        "projects.create",
        "c4-create-project",
        json!({"name": "C4 Coverage Fixture"}),
    )
    .await;
    assert!(created.ok, "{:?}", created.error);
    let project_id = created.result.unwrap()["project_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let seq = write_cmd(
        service,
        &actor,
        &scope,
        Some((&project_id, "0")),
        "sequences.create",
        "c4-create-sequence",
        json!({"name": "Main", "settings": {"width": 64, "height": 48, "frame_rate": {"num": "24", "den": "1"}, "sample_rate": 48000, "audio_layout": "stereo"}, "tracks": [{"kind": "video", "name": "V1"}]}),
    ).await;
    assert!(seq.ok, "{:?}", seq.error);
    let seq_val = seq.result.unwrap();
    let sequence_id = seq_val["created"]["sequence_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let track_id = seq_val["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let placed = write_cmd(
        service,
        &actor,
        &scope,
        Some((&project_id, "1")),
        "clips.place",
        "c4-place-solid",
        json!({"sequence_id": sequence_id, "track_id": track_id, "source": {"kind": "solid_color", "rgba": [0, 0, 0, 1], "duration": {"num": "2", "den": "1"}}, "source_range": {"start": {"num": "0", "den": "1"}, "end": {"num": "2", "den": "1"}}, "sequence_start": {"num": "0", "den": "1"}, "collision": "reject"}),
    ).await;
    assert!(placed.ok, "{:?}", placed.error);
    let revision = placed.result.unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    (actor, project_id, sequence_id, revision)
}

fn make_media_job_v2(id: &str, state: MediaJobState, error: Option<DomainError>) -> MediaJobV2 {
    MediaJobV2 {
        envelope_version: 2,
        payload_kind: MixedJobKind::MediaJobV2,
        id: id.into(),
        creator: "local-owner".into(),
        plan_id: Uuid::new_v4().to_string(),
        state,
        accepted_at: "100".into(),
        queue_ticket: format!("{:020}/{id}", 100),
        revision: "1".into(),
        output: format!("exports/media-{id}.mkv"),
        raw_plan_sha256: "1".repeat(64),
        plan_hash: "2".repeat(64),
        original_bindings_sha256: "3".repeat(64),
        reservation: MixedReservation {
            schema_version: 2,
            decoded_output_bytes: "4096".into(),
            retained_buffer_bytes: "8192".into(),
            source_count: 0,
        },
        owned_staging: None,
        artifact: None,
        error,
    }
}

fn registered_occurrence(
    asset: &Asset,
    stream_index: u32,
    probe_sha256: String,
    content_sha256: String,
) -> CapturedOccurrence {
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1, 1).unwrap(),
    };
    CapturedOccurrence {
        id: nw_domain::projects::EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
        occurrence_id: nw_domain::projects::EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
        source_id: nw_domain::projects::EntityId::parse(&asset.id).unwrap(),
        sequence_range: range,
        source_range: range,
        rate: Rational::new(24, 1).unwrap(),
        source: OccurrenceSource::Registered {
            asset_id: asset.id.clone(),
            content_sha256,
            probe_sha256,
            stream_index,
            media_kind: TrackKind::Video,
            source_clock: None,
        },
        picture_effects: Vec::new(),
        straight_alpha: None,
        gain_centidb: 0,
    }
}

fn store_registered_asset(
    service: &Service,
    root: &Path,
    context: &Context,
) -> (Asset, std::path::PathBuf, String) {
    let raw_path = root.join("registered-mixed-fixture.mkv");
    std::fs::write(&raw_path, b"mixed original fixture bytes").expect("write fixture");
    let file_path = files::source_path(&raw_path).expect("canonical source path");
    let cancel = CancellationToken::new();
    let identity = files::identity(&file_path, &cancel).expect("identity");
    let source_object = files::source_object(&file_path).expect("source object");
    let probe: nw_domain::records::MediaProbe = serde_json::from_value(json!({
        "streams": [],
        "format": "matroska",
        "global_tags": {},
        "chapters": [],
        "verification_scope": "unit-fixture"
    }))
    .expect("probe");
    let asset = Asset {
        id: Uuid::new_v4().to_string(),
        creator: context.principal.clone(),
        source_object: Some(source_object),
        display_name: "registered-mixed-fixture.mkv".into(),
        identity,
        probe,
    };
    let key = named("asset", &asset.id).expect("asset key");
    service.store.put(&key, &asset).expect("put asset");
    let record_hash = service
        .store
        .project_fact_hash(&key)
        .expect("asset fact hash");
    (asset, file_path, record_hash)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn effect_catalog_command_covers_list_inspect_plan_apply_and_errors() {
    let (_dir, service) = open_service().await;
    let listed = service
        .effect_catalog_command(
            effect_catalog::LIST_COMMAND,
            json!({
                "domain": "video",
                "search": "brightness",
                "gpu_only": true,
                "runnable_only": true,
                "limit": 10,
                "offset": 0
            }),
        )
        .expect("list effects");
    assert!(listed["total"].as_u64().unwrap() >= 1);
    assert!(
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| { item["capability_id"] == "nw.video.color.brightness_contrast" })
    );
    let bad_list = service
        .effect_catalog_command(effect_catalog::LIST_COMMAND, json!({"unknown_field": 1}))
        .expect_err("reject unknown list field");
    assert_eq!(bad_list.code, "VALIDATION_ERROR");
    let inspected = service
        .effect_catalog_command(
            effect_catalog::INSPECT_COMMAND,
            json!({"capability_id": "nw.video.color.brightness_contrast"}),
        )
        .expect("inspect effect");
    assert_eq!(
        inspected["capability_id"],
        "nw.video.color.brightness_contrast"
    );
    let missing = service
        .effect_catalog_command(
            effect_catalog::INSPECT_COMMAND,
            json!({"capability_id": "nw.video.does_not_exist"}),
        )
        .expect_err("missing capability");
    assert_eq!(missing.code, "OBJECT_NOT_FOUND");
    assert_eq!(missing.field.as_deref(), Some("capability_id"));
    for prefer_gpu in [Value::Null, json!(true), json!(false)] {
        let mut params = json!({
            "capability_id": "nw.video.color.brightness_contrast",
            "params": {"brightness": 0.1},
            "width": 1280,
            "height": 720
        });
        if !prefer_gpu.is_null() {
            params["prefer_gpu"] = prefer_gpu.clone();
        }
        let planned = service
            .effect_catalog_command(effect_catalog::PLAN_COMMAND, params)
            .expect("plan effect");
        assert_eq!(
            planned["capability_id"],
            "nw.video.color.brightness_contrast"
        );
        assert!(
            planned["filter_chain"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
        if prefer_gpu == json!(false) {
            assert_eq!(planned["gpu_accelerated"], json!(false));
        }
    }
    let plan_unknown = service
        .effect_catalog_command(
            effect_catalog::PLAN_COMMAND,
            json!({"capability_id": "nw.video.unknown"}),
        )
        .expect_err("plan unknown");
    assert_eq!(plan_unknown.code, "UNKNOWN_COMMAND");
    for prefer_gpu in [Value::Null, json!(true), json!(false)] {
        let mut params = json!({
            "project_id": "proj-1",
            "clip_id": "clip-1",
            "capability_id": "nw.video.color.brightness_contrast",
            "params": {"contrast": 1.2}
        });
        if !prefer_gpu.is_null() {
            params["prefer_gpu"] = prefer_gpu.clone();
        }
        let applied = service
            .effect_catalog_command(effect_catalog::APPLY_COMMAND, params)
            .expect("apply effect");
        assert_eq!(applied["project_id"], "proj-1");
        assert_eq!(applied["clip_id"], "clip-1");
        assert_eq!(applied["status"], "planned_for_clip");
        assert!(applied["lowered"]["filter_chain"].is_string());
        if prefer_gpu == json!(false) {
            assert_eq!(applied["lowered"]["gpu_accelerated"], json!(false));
        }
    }
    let apply_bad = service
        .effect_catalog_command(
            effect_catalog::APPLY_COMMAND,
            json!({"project_id": "p1", "clip_id": "c1", "capability_id": "nw.video.missing"}),
        )
        .expect_err("apply unknown");
    assert_eq!(apply_bad.code, "UNKNOWN_COMMAND");
    let unknown_cmd = service
        .effect_catalog_command("effects.catalog.nope", json!({}))
        .expect_err("unknown command");
    assert_eq!(unknown_cmd.code, "UNKNOWN_COMMAND");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gpu_command_validates_inputs_and_reports_missing_engine() {
    let (_dir, service) = open_service().await;
    let cancel = CancellationToken::new();
    for probe in [false, true] {
        let err = service
            .gpu_command(
                gpu_accel::STATUS_COMMAND,
                json!({"probe": probe}),
                cancel.clone(),
            )
            .expect_err("status without engine");
        assert_eq!(err.code, "COMPONENT_UNAVAILABLE");
    }
    let err = service
        .gpu_command(
            gpu_accel::CONFIGURE_COMMAND,
            json!({"mode": "balanced", "extra_hw_frames": 16}),
            cancel.clone(),
        )
        .expect_err("configure without engine");
    assert_eq!(err.code, "COMPONENT_UNAVAILABLE");
    let bad_cfg = service
        .gpu_command(
            gpu_accel::CONFIGURE_COMMAND,
            json!({"bogus": true}),
            cancel.clone(),
        )
        .expect_err("invalid configure payload");
    assert_eq!(bad_cfg.code, "VALIDATION_ERROR");
    let err = service
        .gpu_command(
            gpu_accel::BENCHMARK_COMMAND,
            json!({"codec": "h264", "frames": 24}),
            cancel.clone(),
        )
        .expect_err("benchmark without engine");
    assert_eq!(err.code, "COMPONENT_UNAVAILABLE");
    let unknown = service
        .gpu_command("gpu.unsupported", json!({}), cancel)
        .expect_err("unknown gpu command");
    assert_eq!(unknown.code, "UNKNOWN_COMMAND");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mandate_command_dispatches_all_three_slices_and_persists_state() {
    let (dir, service) = open_service().await;
    let owner = service.owner();
    let scope = service
        .store
        .issue_scope_with_clock(&owner.principal, || service.clock.now())
        .expect("issue owner scope");
    let about = service
        .dispatch(owner.clone(), Request::query("app.about", json!({})))
        .await;
    assert!(about.ok, "{:?}", about.error);
    assert!(about.result.unwrap().is_object());
    let updated = write_cmd(
        &service,
        &owner,
        &scope,
        None,
        "settings.update",
        "c4-mandate-settings",
        json!({"changes": {"timeline.snap": false}}),
    )
    .await;
    assert!(updated.ok, "{:?}", updated.error);
    let read_setting = service
        .dispatch(
            owner.clone(),
            Request::query("settings.get", json!({"keys": ["timeline.snap"]})),
        )
        .await;
    assert!(read_setting.ok, "{:?}", read_setting.error);
    assert_eq!(
        read_setting.result.unwrap()["values"]["timeline.snap"],
        json!(false)
    );
    let audio_profile = write_cmd(
        &service,
        &owner,
        &scope,
        None,
        "audio.profiles.save",
        "c4-mandate-audio-profile",
        json!({"name": "Podcast Warm", "role": "dialogue", "typed_settings": {"high_pass_hz": 90}}),
    )
    .await;
    assert!(audio_profile.ok, "{:?}", audio_profile.error);
    let lut = write_cmd(
        &service,
        &owner,
        &scope,
        None,
        "assets.luts.import",
        "c4-mandate-lut",
        json!({"input_asset_id": "a1", "name": "Warm", "format": "cube"}),
    )
    .await;
    assert!(lut.ok, "{:?}", lut.error);
    let data_dir = dir.path().join("data");
    let mut reloaded = crate::runtime::mandate::MandateRuntime::open(&data_dir);
    let snap = reloaded
        .dispatch("settings.get", json!({"keys": ["timeline.snap"]}), false)
        .expect("reloaded setting");
    assert_eq!(snap["values"]["timeline.snap"], json!(false));
    let unknown = reloaded
        .dispatch("mandate.unknown.slice", json!({}), false)
        .expect_err("unknown mandate command");
    assert_eq!(unknown.code, "UNKNOWN_COMMAND");
    let bad_params = reloaded
        .dispatch("app.about", json!(["not", "object"]), false)
        .expect_err("non-object params");
    assert_eq!(bad_params.code, "VALIDATION_ERROR");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mixed_inputs_revalidate_and_bind_detect_cancellation_and_drift() {
    let (dir, service) = open_service().await;
    let (_actor, project_id, sequence_id, revision) = create_solid_project(&service).await;
    let owner = service.owner();
    let empty = MixedInputs {
        originals: BTreeMap::new(),
        bindings: Vec::new(),
    };
    empty
        .revalidate(&service, &owner)
        .expect("empty revalidate");
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1, 1).unwrap(),
    };
    let read = service
        .read_project(&owner, &project_id, ObjectAction::Read)
        .expect("read project");
    let capture = capture_mixed(
        &read,
        &nw_domain::projects::EntityId::parse(&sequence_id).unwrap(),
        nw_domain::projects::Revision::parse(&revision).unwrap(),
        range,
    )
    .expect("capture solid");
    drop(read);
    let bound_solid = service
        .bind_mixed_inputs(
            &owner,
            capture.tracks.iter().flat_map(|track| &track.clips),
            &CancellationToken::new(),
        )
        .expect("solid clips skip registration");
    assert!(bound_solid.originals.is_empty());
    assert!(bound_solid.bindings.is_empty());
    let (asset, file_path, record_hash) = store_registered_asset(&service, dir.path(), &owner);
    let probe_sha = nw_domain::projects::hash(&serde_json::to_vec(&asset.probe).unwrap());
    let occ = registered_occurrence(&asset, 0, probe_sha.clone(), asset.identity.sha256.clone());
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let cancel_err = match service.bind_mixed_inputs(&owner, std::iter::once(&occ), &cancelled) {
        Ok(_) => panic!("cancelled bind must fail"),
        Err(error) => error,
    };
    assert_eq!(cancel_err.code, "CANCELLED");
    let stamp = files::SourceStamp::capture_resolved(&file_path).expect("capture stamp");
    let mut originals = BTreeMap::new();
    originals.insert(
        asset.id.clone(),
        HeldSource {
            asset: asset.clone(),
            stamp,
            record_hash,
        },
    );
    let inputs = MixedInputs {
        originals,
        bindings: Vec::new(),
    };
    inputs
        .revalidate(&service, &owner)
        .expect("valid held source");
    let mut mutated = asset.clone();
    mutated.display_name = "renamed.mkv".into();
    service
        .store
        .put(&named("asset", &asset.id).unwrap(), &mutated)
        .expect("update asset");
    let changed_err = inputs
        .revalidate(&service, &owner)
        .expect_err("changed asset row hash");
    assert_eq!(changed_err.code, "SOURCE_CHANGED");
    service
        .store
        .put(&named("asset", &asset.id).unwrap(), &asset)
        .expect("restore asset");
    std::fs::write(&file_path, b"different bytes on disk").expect("rewrite fixture");
    let stamp_err = inputs
        .revalidate(&service, &owner)
        .expect_err("changed file bytes");
    assert_eq!(stamp_err.code, "SOURCE_CHANGED");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mixed_review_job_view_reconcile_and_recover_cover_lifecycle_states() {
    let (_dir, service) = open_service().await;
    let (_actor, project_id, sequence_id, revision) = create_solid_project(&service).await;
    let owner = service.owner();
    let contract: RenderContractV2 = commands::parse(json!({
        "contract_kind": "media_v2",
        "sequence_id": sequence_id,
        "revision": revision,
        "range": {
            "start": {"num": "0", "den": "1"},
            "end": {"num": "1", "den": "1"}
        },
        "output": {
            "container": "matroska",
            "video_codec": "ffv1",
            "audio_codec": "pcm_s16le",
            "destination": {"kind": "download"}
        }
    }))
    .expect("render contract");
    let no_project = Request::query("media.review", json!({}));
    let err = match service.prepare_mixed_review(
        &owner,
        &no_project,
        &contract,
        &CancellationToken::new(),
    ) {
        Ok(_) => panic!("missing project must fail"),
        Err(error) => error,
    };
    assert_eq!(err.code, "VALIDATION_ERROR");
    let mut with_project = Request::query("media.review", json!({}));
    with_project.project = Some(ProjectRef {
        id: project_id,
        expected_revision: None,
    });
    let err = match service.prepare_mixed_review(
        &owner,
        &with_project,
        &contract,
        &CancellationToken::new(),
    ) {
        Ok(_) => panic!("review without engine must fail"),
        Err(error) => error,
    };
    assert_eq!(err.code, "STORE_VERSION_UNSUPPORTED");
    let mut job = make_media_job_v2(&Uuid::new_v4().to_string(), MediaJobState::Queued, None);
    let view_plain = service.mixed_job_view(&job);
    assert_eq!(view_plain["envelope_version"], 2);
    assert_eq!(view_plain["payload_kind"], "media_job_v2");
    assert_eq!(view_plain["artifact"]["bytes"], Value::Null);
    assert_eq!(view_plain["error"], Value::Null);
    job.artifact = Some(nw_domain::records::FileIdentity {
        path: "exports/out.mkv".into(),
        bytes: "2048".into(),
        sha256: "a".repeat(64),
    });
    job.error = Some(DomainError::new("PROCESS_TIMEOUT", "Timed out"));
    let view_full = service.mixed_job_view(&job);
    assert_eq!(view_full["artifact"]["bytes"], "2048");
    assert_eq!(view_full["artifact"]["sha256"], "a".repeat(64));
    assert_eq!(view_full["error"]["code"], "PROCESS_TIMEOUT");
    let terminal = make_media_job_v2(&Uuid::new_v4().to_string(), MediaJobState::Failed, None);
    service
        .recover_mixed_job(&terminal)
        .expect("terminal no-op");
    let queued = make_media_job_v2(&Uuid::new_v4().to_string(), MediaJobState::Queued, None);
    service.recover_mixed_job(&queued).expect("queued no-op");
    assert!(!service.execution_quarantined.load(Ordering::Acquire));
    let missing_publishing =
        make_media_job_v2(&Uuid::new_v4().to_string(), MediaJobState::Publishing, None);
    assert!(service.reconcile_mixed_job(&missing_publishing).is_err());
    let preparing = make_media_job_v2(&Uuid::new_v4().to_string(), MediaJobState::Preparing, None);
    assert!(service.recover_mixed_job(&preparing).is_err());
    assert!(!service.execution_quarantined.load(Ordering::Acquire));
    let running = make_media_job_v2(&Uuid::new_v4().to_string(), MediaJobState::Running, None);
    let running_service = Arc::clone(&service);
    assert!(
        tokio::task::spawn_blocking(move || running_service.recover_mixed_job(&running))
            .await
            .unwrap()
            .is_err()
    );
    assert!(service.execution_quarantined.load(Ordering::Acquire));
    let dispatch = service
        .run_mixed_job(&Uuid::new_v4().to_string(), CancellationToken::new())
        .await
        .expect("quarantined mixed run defers");
    assert!(matches!(dispatch, MediaDispatch::Deferred));
    let uncertain = make_media_job_v2(
        &Uuid::new_v4().to_string(),
        MediaJobState::Queued,
        Some(DomainError::new(
            "PROCESS_WAIT_FAILED",
            "Reap not confirmed",
        )),
    );
    assert!(uncertain.has_uncertain_process_lifetime());
    let uncertain_service = Arc::clone(&service);
    tokio::task::spawn_blocking(move || uncertain_service.recover_mixed_job(&uncertain))
        .await
        .unwrap()
        .expect("uncertain job quarantines cleanly");
    assert!(service.execution_quarantined.load(Ordering::Acquire));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_segment_guards_manifest_and_mutation_lock_behave_accurately() {
    let (_dir, service) = open_service().await;
    let (actor, project_id, sequence_id, revision) = create_solid_project(&service).await;
    let valid_selection = ProgramSegmentInput {
        sequence_id: nw_domain::projects::EntityId::parse(&sequence_id).unwrap(),
        revision: nw_domain::projects::Revision::parse(&revision).unwrap(),
        range: TimeRange {
            start: Rational::ZERO,
            end: Rational::new(1, 1).unwrap(),
        },
        resolution: ProgramPreviewResolution::Compact,
    };
    let manifest = service
        .browser_playback_manifest(&actor, &project_id, valid_selection.clone())
        .expect("manifest");
    assert_eq!(manifest.path, "/api/v1/previews/program");
    assert_eq!(manifest.method, "POST");
    assert_eq!(manifest.request.project_id.to_string(), project_id);
    let mut too_long = valid_selection.clone();
    too_long.range.end = Rational::new(601, 1).unwrap();
    let long_err = service
        .browser_playback_manifest(&actor, &project_id, too_long)
        .expect_err("over ten minutes rejected");
    assert_eq!(long_err.code, "RESOURCE_LIMIT");
    let mut over_two = valid_selection.clone();
    over_two.range.end = Rational::new(3, 1).unwrap();
    let seg_err = service
        .prepare_browser_program_segment(&actor, &project_id, over_two, CancellationToken::new())
        .expect_err("segment over two seconds rejected");
    assert_eq!(seg_err.code, "RESOURCE_LIMIT");
    let seg_no_engine = service
        .prepare_browser_program_segment(
            &actor,
            &project_id,
            valid_selection.clone(),
            CancellationToken::new(),
        )
        .expect_err("segment requires engine");
    assert_eq!(seg_no_engine.code, "COMPONENT_UNAVAILABLE");
    let open_err = match service
        .open_browser_program(
            actor.clone(),
            manifest.request.clone(),
            CancellationToken::new(),
        )
        .await
    {
        Ok(_) => panic!("open requires engine"),
        Err(error) => error,
    };
    assert_eq!(open_err.code, "COMPONENT_UNAVAILABLE");
    let unknown_monitor = Uuid::new_v4();
    assert_eq!(
        service
            .refresh_program_monitor(unknown_monitor, &actor, [1; 32])
            .unwrap_err()
            .code,
        "OBJECT_NOT_FOUND"
    );
    assert_eq!(
        service
            .close_program_monitor(unknown_monitor, &actor, [1; 32])
            .unwrap_err()
            .code,
        "OBJECT_NOT_FOUND"
    );
    let start = Instant::now();
    assert!(browser_segment::program_time_left(start, Duration::from_secs(5)).is_ok());
    assert_eq!(
        browser_segment::program_time_left(start, Duration::ZERO)
            .unwrap_err()
            .code,
        "PROCESS_TIMEOUT"
    );
    let read = service
        .read_project(&actor, &project_id, ObjectAction::Read)
        .expect("read");
    let capture = capture_mixed(
        &read,
        &valid_selection.sequence_id,
        valid_selection.revision,
        valid_selection.range,
    )
    .expect("capture");
    let fp1 = browser_segment::capture_fingerprint(&capture).expect("fp1");
    let fp2 = browser_segment::capture_fingerprint(&capture).expect("fp2");
    assert_eq!(fp1.len(), 64);
    assert_eq!(fp1, fp2);
    let before_gen = service.program_project_generation.load(Ordering::Relaxed);
    {
        let guard = service.mutation.lock().unwrap();
        service
            .advance_program_project_generation(&guard)
            .expect("advance generation");
    }
    assert_eq!(
        service.program_project_generation.load(Ordering::Relaxed),
        before_gen + 1
    );
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        browser_segment::lock_media_mutation(&service.mutation, &cancel, || Ok(()))
            .unwrap_err()
            .code,
        "CANCELLED"
    );
    service.quarantine_execution_async().await;
    let quarantined_err = service
        .browser_playback_manifest(&actor, &project_id, valid_selection)
        .expect_err("quarantined blocks manifest");
    assert_eq!(quarantined_err.code, "RESOURCE_LIMIT");
}
