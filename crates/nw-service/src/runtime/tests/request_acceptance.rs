//! Exercise request admission, limits and races at the durable owner boundary.
use super::super::*;
use super::{mutate, preflight_fixture};

mod review_launches;

pub(super) async fn disabled_deadlines_require_owner_at_review_and_submission() {
    use nw_domain::execution::{CleanupLimits, DeadlinePolicy};
    let (_root, service, context, request, _source) = preflight_fixture().await;
    let limits = CleanupLimits {
        operation: DeadlinePolicy::Disabled,
        ..CleanupLimits::default()
    };
    assert_eq!(
        service
            .admit_execution_limits(&context, &limits)
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );
    service
        .admit_execution_limits(&service.owner(), &limits)
        .unwrap();
    let id = request.params["plan_id"].as_str().unwrap();
    let mut plan: Plan = service
        .store
        .get(&named("plan", id).unwrap())
        .unwrap()
        .unwrap();
    plan.execution_limits = Some(limits);
    plan.hash = nw_engine::plan_digest(&plan).unwrap();
    service
        .store
        .put(&named("plan", id).unwrap(), &plan)
        .unwrap();
    let mut request = request;
    request.params["plan_hash"] = json!(plan.hash);
    let response = service.dispatch(context, request).await;
    assert!(!response.ok);
    assert_eq!(response.error.unwrap().code, "PERMISSION_DENIED");
    assert!(service.store.list::<Job>("job/", 8).unwrap().is_empty());
}

pub(super) async fn parameter_errors_obey_the_result_budget_as_well_as_successful_queries() {
    let root = tempfile::tempdir().unwrap();
    let service = Service::open(root.path().join("data"), None).await.unwrap();
    let request = Request::query("logs.status", json!({("x".repeat(600 * 1024)):true}));
    let encoded = serde_json::to_vec(&request).unwrap();
    assert!(encoded.len() < commands::MAX_COMMAND_BYTES);
    commands::decode_json(&encoded).unwrap();
    let response = service.dispatch(service.owner(), request).await;
    assert!(!response.ok);
    assert_eq!(response.error.as_ref().unwrap().code, "RESOURCE_LIMIT");
    assert!(serde_json::to_vec(&response).unwrap().len() <= commands::MAX_RESULT_BYTES);
}

#[cfg(unix)]
pub(super) async fn output_directory_replacement_during_preflight_cannot_accept_a_job() {
    let (root, service, context, mut request, _) = preflight_fixture().await;
    let parent = root.path().join("reviewed-exports");
    std::fs::create_dir(&parent).unwrap();
    let parent = std::fs::canonicalize(parent).unwrap();
    let output = parent.join("output.mkv");
    let mut plan = service
        .store
        .get_plan(request.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    plan.output = files::path_text(&output).unwrap();
    let rights = plan.required_rights.as_mut().unwrap();
    rights.output_create.path = plan.output.clone();
    rights.output_create.parent_object = Some(
        files::DirectoryStamp::capture_resolved(&parent)
            .unwrap()
            .object_identity()
            .unwrap(),
    );
    plan.hash = nw_engine::plan_digest(&plan).unwrap();
    request.params["plan_hash"] = json!(plan.hash);
    service
        .store
        .put(&named("plan", &plan.id).unwrap(), &plan)
        .unwrap();
    let (started, ready) = std::sync::mpsc::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    let waiting = Mutex::new(waiting);
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        started.send(()).unwrap();
        waiting
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }));
    let worker = service.clone();
    let task = tokio::spawn(async move { worker.dispatch(context, request).await });
    tokio::task::spawn_blocking(move || {
        ready
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap()
    })
    .await
    .unwrap();
    std::fs::rename(&parent, parent.with_file_name("retained-exports")).unwrap();
    std::fs::create_dir(&parent).unwrap();
    resume.send(()).unwrap();
    let rejected = task.await.unwrap();
    assert!(!rejected.ok);
    assert_eq!(rejected.error.unwrap().code, "TARGET_CHANGED");
    assert!(service.store.list::<Job>("job/", 4096).unwrap().is_empty());
    assert!(!output.exists());
}

pub(super) async fn policy_revocation_is_not_held_behind_expensive_preflight() {
    let (_root, service, context, request, output) = preflight_fixture().await;
    let (started, ready) = std::sync::mpsc::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    let waiting = Mutex::new(waiting);
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        started.send(()).unwrap();
        waiting
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }));
    let worker = service.clone();
    let task = tokio::spawn(async move { worker.dispatch(context, request).await });
    tokio::task::spawn_blocking(move || {
        ready
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap()
    })
    .await
    .unwrap();
    let owner = service.owner();
    let scope = service
        .store
        .issue_scope(&owner.principal, service.clock.now().unwrap())
        .unwrap();
    let changed = tokio::time::timeout(std::time::Duration::from_secs(5), mutate(&service, &owner, &scope, "access.profiles.update", json!({"name":"preflight","expected_revision":1,"enabled":false,"mode":"operate","owned_object_access":true,"allowed_command_ids":[],"object_grants":[],"read_roots":[],"write_roots":[]}))).await;
    resume.send(()).unwrap();
    let response = task.await.unwrap();
    assert!(changed.expect("Revocation was blocked by preflight").ok);
    assert_eq!(response.error.unwrap().code, "PERMISSION_DENIED");
    assert!(service.store.list::<Job>("job/", 4096).unwrap().is_empty());
    assert!(!output.exists());
}

pub(super) async fn a_receipt_accepted_during_preflight_wins_over_its_later_source_failure() {
    let (root, service, context, request, _output) = Box::pin(preflight_fixture()).await;
    let (started, ready) = std::sync::mpsc::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    let waiting = Mutex::new(waiting);
    let entered = AtomicUsize::new(0);
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        if entered.fetch_add(1, Ordering::AcqRel) == 0 {
            started.send(()).unwrap();
            waiting
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(30))
                .unwrap();
        }
    }));
    let worker = service.clone();
    let effective = context.clone();
    let original = request.clone();
    let first = tokio::spawn(async move { worker.dispatch(effective, original).await });
    tokio::task::spawn_blocking(move || {
        ready
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap()
    })
    .await
    .unwrap();
    let accepted = service.dispatch(context, request).await;
    assert!(accepted.ok, "{accepted:?}");
    let id = accepted.result.as_ref().unwrap()["job_id"]
        .as_str()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(25), async {
        while !service.store.inspect_job(id).unwrap().state.terminal() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    service.quarantine_execution_async().await;
    std::fs::remove_file(root.path().join("source.mkv")).unwrap();
    resume.send(()).unwrap();
    let repeated = first.await.unwrap();
    assert!(repeated.ok, "{repeated:?}");
    assert_eq!(accepted.receipt_id, repeated.receipt_id);
    assert_eq!(accepted.result, repeated.result);
    assert_eq!(service.store.list::<Job>("job/", 4096).unwrap().len(), 1);
    Box::pin(quarantine_refuses_fresh_legacy_preflight()).await;
    Box::pin(quarantine_refuses_fresh_batch_preflight()).await;
    Box::pin(quarantine_refuses_registered_source_launch_on_blocking_worker()).await;
    Box::pin(quarantine_fences_standalone_media_workers()).await;
    Box::pin(review_launches::exercise()).await;
    Box::pin(quarantine_fences_registration_after_initial_acceptance()).await;
}

async fn quarantine_refuses_registered_source_launch_on_blocking_worker() {
    use nw_domain::audio_analysis::VolumeInput;

    let (root, service, _, request, _) = preflight_fixture().await;
    let source = root.path().join("source.wav");
    let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\x02\0\0\0\0\0";
    std::fs::write(&source, wav).unwrap();
    let mut asset = service
        .store
        .get_plan(request.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap()
        .source;
    asset.display_name = "source.wav".into();
    asset.identity = files::identity(&source, &CancellationToken::new()).unwrap();
    asset.source_object = Some(files::source_object(&source).unwrap());
    let mut audio = asset.probe.streams.pop().unwrap();
    audio.index = 0;
    asset.probe.streams = vec![audio];
    asset.probe.format = "wav".into();
    service
        .store
        .put(&named("asset", &asset.id).unwrap(), &asset)
        .unwrap();

    let launch = || {
        let worker = service.clone();
        let asset_id = asset.id.clone();
        tokio::task::spawn_blocking(move || {
            // Enter the production worker directly so request preflight cannot mask a missing launch gate.
            worker.source_volume(
                &worker.owner(),
                VolumeInput {
                    asset_id,
                    stream_index: 0,
                },
                CancellationToken::new(),
            )
        })
    };
    // The fixture component is an ordinary nonexecutable file. This failure identifies the OS launch.
    let admitted = launch().await.unwrap().unwrap_err();
    assert_eq!(admitted.code, "PROCESS_LAUNCH_FAILED", "{admitted:?}");

    service.quarantine_execution_async().await;
    let blocked = launch().await.unwrap().unwrap_err();
    let expected = scheduler::execution_quarantined_error();
    assert_eq!(blocked.code, expected.code);
    assert_eq!(blocked.message, expected.message);
}

async fn quarantine_refuses_fresh_legacy_preflight() {
    let (_root, service, context, request, output) = preflight_fixture().await;
    let (started, ready) = tokio::sync::oneshot::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    let preflight = Mutex::new(Some((started, waiting)));
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        let (started, waiting) = preflight.lock().unwrap().take().unwrap();
        started.send(()).unwrap();
        waiting
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }));
    let worker = service.clone();
    let submission = request.clone();
    let effective = context.clone();
    let task = tokio::spawn(async move { worker.dispatch(effective, submission).await });
    tokio::time::timeout(std::time::Duration::from_secs(5), ready)
        .await
        .unwrap()
        .unwrap();
    let missing = service.root.join("absent-launch-probe");
    assert!(!missing.exists());
    let admission = service.execution_admission.lock().await;
    let mut quarantine = std::pin::pin!(service.quarantine_execution_async());
    let deadline = std::time::Duration::from_secs(3);
    let caller = CancellationToken::new();
    let mut launch = std::pin::pin!(service.with_dispatch_launch_admission(
        nw_platform::process::run(&missing, &[], deadline, 0, CancellationToken::new())
    ));
    let mut cancelled = std::pin::pin!(service.with_dispatch_launch_admission(
        nw_platform::process::run(&missing, &[], deadline, 0, caller.child_token())
    ));
    {
        let mut poll = std::task::Context::from_waker(std::task::Waker::noop());
        // Queue quarantine first under the same gate the real OS spawn must use.
        assert!(std::future::Future::poll(quarantine.as_mut(), &mut poll).is_pending());
        assert!(std::future::Future::poll(launch.as_mut(), &mut poll).is_pending());
        assert!(std::future::Future::poll(cancelled.as_mut(), &mut poll).is_pending());
    }
    caller.cancel();
    assert_eq!(
        tokio::time::timeout(deadline, cancelled.as_mut())
            .await
            .unwrap()
            .unwrap_err()
            .code,
        "CANCELLED"
    );
    assert!(!service.execution_quarantined.load(Ordering::Acquire));
    drop(admission);
    quarantine.await;
    let blocked = tokio::time::timeout(deadline, launch.as_mut())
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(blocked.code, "RESOURCE_LIMIT");
    assert_eq!(
        blocked.message,
        scheduler::execution_quarantined_error().message
    );
    resume.send(()).unwrap();
    let refused = task.await.unwrap();
    assert_eq!(refused.error.unwrap().code, "RESOURCE_LIMIT");
    let unstarted = service
        .run_mixed_job("unstarted-mixed", CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(unstarted, scheduler::MediaDispatch::Deferred));
    let unstarted = service
        .run_media_job("unstarted-media-v1", CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(unstarted, scheduler::MediaDispatch::Deferred));
    assert!(service.store.list::<Job>("job/", 8).unwrap().is_empty());
    assert!(
        service
            .store
            .list::<ExecutionAuthorization>("job-auth/", 8)
            .unwrap()
            .is_empty()
    );
    assert!(
        service
            .store
            .replay_with_clock(&context.principal, &request, || service.clock.now())
            .unwrap()
            .is_none()
    );
    assert!(!output.exists());
}

async fn quarantine_refuses_fresh_batch_preflight() {
    use nw_domain::batches::{
        Batch, BatchPlan, FailurePolicy, PlanReference, PlannedItem, UnresolvedPolicy,
    };

    let (_root, service, context, original, output) = preflight_fixture().await;
    let mut profile: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
    profile.allowed_command_ids.insert("batches.submit".into());
    service.store.put("profile/preflight", &profile).unwrap();
    let plan_id = original.params["plan_id"].as_str().unwrap();
    let plan: Plan = service
        .store
        .get(&format!("plan/{plan_id}"))
        .unwrap()
        .unwrap();
    let mut batch = BatchPlan {
        schema_version: 1,
        id: "quarantined-batch-plan".into(),
        creator: context.principal.clone(),
        data_root: service.store.root_id().into(),
        hash: String::new(),
        created_at: plan.created_at.clone(),
        expires_at: plan.expires_at.clone(),
        failure_policy: FailurePolicy::RejectAll,
        unresolved_policy: UnresolvedPolicy::Reject,
        unresolved: Vec::new(),
        items: vec![PlannedItem {
            index: 0,
            asset_id: plan.source.id.clone(),
            source_sha256: plan.source.identity.sha256.clone(),
            source_bytes: plan.source.identity.bytes.clone(),
            output_name: output.file_name().unwrap().to_str().unwrap().into(),
            requested_output: plan.output.clone(),
            plan: Some(PlanReference {
                id: plan.id.clone(),
                hash: plan.hash.clone(),
            }),
            action: Some(plan.resolution.action.clone()),
            error: None,
            companion: None,
            extraction: None,
            packet_cut: None,
        }],
        folder_intake: None,
    };
    batch.hash = batch.digest().unwrap();
    service
        .store
        .put(&format!("batch-plan/{}", batch.id), &batch)
        .unwrap();
    let mut request = Request::query(
        "batches.submit",
        json!({"plan_id":batch.id,"plan_hash":batch.hash}),
    );
    request.replay_scope = original.replay_scope;
    request.idempotency_key = Some("batch-preflight-quarantine".into());

    let (started, ready) = tokio::sync::oneshot::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    let preflight = Mutex::new(Some((started, waiting)));
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        let (started, waiting) = preflight.lock().unwrap().take().unwrap();
        started.send(()).unwrap();
        waiting
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }));
    let worker = service.clone();
    let submission = request.clone();
    let effective = context.clone();
    let task = tokio::spawn(async move { worker.dispatch(effective, submission).await });
    tokio::time::timeout(std::time::Duration::from_secs(5), ready)
        .await
        .unwrap()
        .unwrap();
    service.quarantine_execution_async().await;
    resume.send(()).unwrap();
    let refused = task.await.unwrap().error.unwrap();
    let expected = scheduler::execution_quarantined_error();
    assert_eq!(refused.code, expected.code);
    assert_eq!(refused.message, expected.message);
    assert!(service.store.list::<Batch>("batch/", 8).unwrap().is_empty());
    assert!(service.store.list::<Job>("job/", 8).unwrap().is_empty());
    assert!(
        service
            .store
            .list::<ExecutionAuthorization>("job-auth/", 8)
            .unwrap()
            .is_empty()
    );
    assert!(
        service
            .store
            .replay_with_clock(&context.principal, &request, || service.clock.now())
            .unwrap()
            .is_none()
    );
    assert!(!output.exists());
}

pub(super) async fn an_oversized_plan_response_does_not_fill_retained_plan_history() {
    use nw_domain::mux::*;
    let root = tempfile::tempdir().unwrap();
    let component = std::env::current_exe().unwrap();
    // This fixture only plans; neither synthetic executable is launched as media software.
    let service = Service::open(
        root.path().join("data"),
        Some((component.clone(), component)),
    )
    .await
    .unwrap();
    let owner = service.owner();
    let source = root.path().join("source.mkv");
    std::fs::write(&source, b"Plan response budget fixture").unwrap();
    let mut streams = vec![Stream {
        index: 0,
        kind: StreamKind::Video,
        codec: "ffv1".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    }];
    streams.extend((1..=64).map(|index| Stream {
        index,
        kind: StreamKind::Audio,
        codec: "pcm_s16le".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    }));
    let asset = Asset {
        source_object: Some(files::source_object(&source).unwrap()),
        id: "plan-budget-asset".into(),
        creator: owner.principal.clone(),
        display_name: "source.mkv".into(),
        identity: files::identity(&source, &CancellationToken::new()).unwrap(),
        probe: nw_domain::records::MediaProbe {
            probe_timeout: None,
            streams,
            stream_details: Default::default(),
            format: "matroska,webm".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: "Synthetic planner-only fixture".into(),
        },
    };
    service
        .store
        .put("asset/plan-budget-asset", &asset)
        .unwrap();
    let intent = CleanIntent {
        audio_selection: Selection {
            selector: Selector::All,
            no_match: NoMatch::SkipFile,
        },
        subtitle_selection: Selection {
            selector: Selector::All,
            no_match: NoMatch::AllowEmpty,
        },
        audio_order: Vec::new(),
        subtitle_order: Vec::new(),
        preservation: Preservation::default(),
        disposition_patches: Vec::new(),
        metadata_patch: None,
        chapter_import: None,
        stream_tag_patches: (1..=64)
            .map(|index| StreamTagPatch {
                kind: StreamKind::Audio,
                source_indices: vec![index],
                original_languages: Vec::new(),
                language: TagPatch::Keep,
                title: TagPatch::Set {
                    value: "x".repeat(4000),
                },
            })
            .collect(),
    };
    let request = Request::query(
        "streams.clean",
        json!({"asset_id":asset.id,"output":root.path().join("output.mkv"),"intent":intent}),
    );
    assert!(serde_json::to_vec(&request).unwrap().len() < commands::MAX_COMMAND_BYTES);
    let response = service.dispatch(owner, request).await;
    assert_eq!(response.error.unwrap().code, "RESOURCE_LIMIT");
    assert!(service.store.list::<Plan>("plan/", 512).unwrap().is_empty());
    assert!(!root.path().join("output.mkv").exists());
}

pub(super) async fn a_waiting_request_cannot_accept_a_profile_snapshot_from_before_revocation() {
    let directory = tempfile::tempdir().unwrap();
    let service = Service::open(directory.path().to_owned(), None)
        .await
        .unwrap();
    let mut profile = AccessProfile {
        schema_version: 2,
        id: "waiting-reader".into(),
        name: "waiting-reader".into(),
        principal: "waiting-principal".into(),
        revision: 1,
        enabled: true,
        client_sessions: false,
        mode: ProfileMode::Operate,
        owned_object_access: true,
        allowed_command_ids: ["access.replay_scope.create".into()].into(),
        object_grants: Default::default(),
        read_roots: Vec::new(),
        write_roots: Vec::new(),
    };
    service
        .store
        .put("profile/waiting-reader", &profile)
        .unwrap();
    let context = service.profile_context("waiting-reader").unwrap();
    let guard = service.mutation.lock().unwrap();
    let (waiting, ready) = std::sync::mpsc::channel();
    *service.request_mutation_wait_hook.lock().unwrap() =
        Some(Arc::new(move || waiting.send(()).unwrap()));
    let request_service = service.clone();
    let runtime = tokio::runtime::Handle::current();
    let worker = std::thread::spawn(move || {
        let _entered = runtime.enter();
        request_service.dispatch_sync(
            context,
            Request::query("access.replay_scope.create", json!({})),
            CancellationToken::new(),
        )
    });
    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    profile.enabled = false;
    profile.revision = 2;
    service
        .store
        .put("profile/waiting-reader", &profile)
        .unwrap();
    drop(guard);
    assert_eq!(
        worker.join().unwrap().unwrap_err().code,
        "PERMISSION_DENIED"
    );
}

async fn quarantine_fences_standalone_media_workers() {
    use nw_domain::{
        packet_cut::{ChapterPolicy, SplitInput, SplitOutput},
        time::{Rational, TimeRange},
    };

    let (root, service, _, request, _) = preflight_fixture().await;
    let source = root.path().join("source.mkv");
    std::fs::write(&source, b"\x1a\x45\xdf\xa3").unwrap();
    let mut asset = service
        .store
        .get_plan(request.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap()
        .source;
    asset.creator = service.owner().principal;
    asset.identity = files::identity(&source, &CancellationToken::new()).unwrap();
    asset.source_object = Some(files::source_object(&source).unwrap());
    asset.probe.format = "matroska".into();
    for stream in &asset.probe.streams {
        asset
            .probe
            .stream_details
            .insert(stream.index, json!({"time_base":"1/1000"}));
    }
    service
        .store
        .put(&named("asset", &asset.id).unwrap(), &asset)
        .unwrap();

    let split = SplitInput {
        asset_id: asset.id,
        outputs: (0..2)
            .map(|index| SplitOutput {
                output: files::path_text(&root.path().join(format!("split-{index}.mkv"))).unwrap(),
                range: TimeRange {
                    start: Rational::new(index, 1).unwrap(),
                    end: Rational::new(index + 1, 1).unwrap(),
                },
            })
            .collect(),
        removed_ranges: None,
        chapters: ChapterPolicy::Drop,
    };
    let launch_split = || {
        let worker = service.clone();
        let split = split.clone();
        tokio::task::spawn_blocking(move || {
            worker.prepare_packet_split(
                &worker.owner(),
                split,
                &CancellationToken::new(),
                &tokio::runtime::Handle::current(),
            )
        })
    };
    let error = launch_split()
        .await
        .unwrap()
        .expect_err("packet inspection reached launch");
    assert_eq!(error.code, "PROCESS_LAUNCH_FAILED", "{error:?}");
    service.quarantine_execution_async().await;
    let blocked = launch_split()
        .await
        .unwrap()
        .expect_err("packet inspection was quarantined");
    let expected = scheduler::execution_quarantined_error();
    assert_eq!(blocked.code, expected.code);
    assert_eq!(blocked.message, expected.message);

    let (_root, service, _, _, _) = preflight_fixture().await;
    let launch_refresh = || {
        let worker = service.clone();
        tokio::task::spawn_blocking(move || {
            worker.component_capabilities(
                "capabilities.refresh",
                json!({"components":true,"devices":false,"force":true}),
                &worker.owner(),
                CancellationToken::new(),
            )
        })
    };
    let worker = service.clone();
    let (conflicting, scoped, missing_witness) = tokio::task::spawn_blocking(move || {
        let owner = worker.owner();
        let mut scoped = owner.clone();
        scoped.profile = Some("absent-mirror-profile".into());
        let attempt = |context: &Context, devices: bool| {
            worker.component_capabilities(
                "capabilities.refresh",
                json!({"h264_mirror_job":"completed-mirror","devices":devices}),
                context,
                CancellationToken::new(),
            )
        };
        let missing_witness = worker.component_capabilities(
            "capabilities.refresh",
            json!({"h264_mirror_pair":{
                "cpu":{"id":"0f7a2652-bcbe-4fa9-afbf-1a87524d85a4","sha256":"a".repeat(64)},
                "nvidia":{"id":"44884fd8-00fc-44fe-bc8c-8c0844c26657","sha256":"b".repeat(64)}
            }}),
            &owner,
            CancellationToken::new(),
        );
        (
            attempt(&owner, true),
            attempt(&scoped, false),
            missing_witness,
        )
    })
    .await
    .unwrap();
    assert_eq!(conflicting.unwrap_err().code, "VALIDATION_ERROR");
    assert_eq!(scoped.unwrap_err().code, "PERMISSION_DENIED");
    assert_eq!(missing_witness.unwrap_err().code, "VALIDATION_ERROR");

    let error = launch_refresh().await.unwrap().unwrap_err();
    assert_eq!(error.code, "PROCESS_LAUNCH_FAILED", "{error:?}");
    service.quarantine_execution_async().await;
    let blocked = launch_refresh().await.unwrap().unwrap_err();
    assert_eq!(blocked.code, expected.code);
    assert_eq!(blocked.message, expected.message);
}

async fn quarantine_fences_registration_after_initial_acceptance() {
    use std::time::Duration;

    let (root, service, _, _, _) = preflight_fixture().await;
    let source = root.path().join("register.wav");
    let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\x02\0\0\0\0\0";
    std::fs::write(&source, wav).unwrap();
    let owner = service.owner();
    let mut request = Request::query(
        "assets.register",
        json!({"path":files::path_text(&source).unwrap()}),
    );
    request.replay_scope = Some(
        service
            .store
            .issue_scope(&owner.principal, service.clock.now().unwrap())
            .unwrap(),
    );
    request.idempotency_key = Some("registered-launch-quarantine".into());
    let admitted = service.dispatch(owner.clone(), request.clone()).await;
    assert_eq!(admitted.error.unwrap().code, "PROCESS_LAUNCH_FAILED");

    let (started, ready) = tokio::sync::oneshot::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    let preflight = Mutex::new(Some((started, waiting)));
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        let (started, waiting) = preflight.lock().unwrap().take().unwrap();
        started.send(()).unwrap();
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    }));
    let worker = service.clone();
    let submission = request.clone();
    let effective = owner.clone();
    let launched = tokio::spawn(async move { worker.dispatch(effective, submission).await });
    tokio::time::timeout(Duration::from_secs(5), ready)
        .await
        .unwrap()
        .unwrap();
    service.quarantine_execution_async().await;
    resume.send(()).unwrap();
    let result = launched.await.unwrap();
    let error = result.error.unwrap();
    let expected = scheduler::execution_quarantined_error();
    assert_eq!(error.code, expected.code);
    assert_eq!(error.message, expected.message);
    assert!(result.receipt_id.is_none());
    assert!(
        service
            .store
            .replay_with_clock(&owner.principal, &request, || service.clock.now())
            .unwrap()
            .is_none()
    );
}
