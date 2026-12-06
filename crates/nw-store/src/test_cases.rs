//! Durable acceptance, restart and storage policy regression fixtures.
use super::*;

mod legacy_publication;
mod queue_admission;
mod timed_credential_grant;
pub(super) use legacy_publication::additive_policy_revisions_preserve_accepted_work_but_revocation_blocks_the_atomic_fence;
use nw_domain::{
    commands::CommandRef,
    mux::{CleanAction, CleanResolution, Preservation},
    records::{Asset, FileIdentity, MediaProbe, Plan},
};
pub(super) fn scope_issuance_samples_time_after_waiting_for_the_writer() {
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    };
    use std::time::{Duration, Instant};
    let directory = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(directory.path()).unwrap());
    let writer = store.db.begin_write().unwrap();
    let wall = Arc::new(AtomicU64::new(40));
    let source = wall.clone();
    let issuer = store.clone();
    let (sampled, observed) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        issuer.issue_scope_with_clock("writer-time-fixture", || {
            let time = source.load(Ordering::SeqCst);
            sampled.send(time).unwrap();
            Ok(time)
        })
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while store.db.active_transactions() != 2 {
        assert!(
            Instant::now() < deadline,
            "The second writer never entered real transaction admission"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(observed.try_recv(), Err(mpsc::TryRecvError::Empty));
    wall.store(80, Ordering::SeqCst);
    drop(writer);
    assert_eq!(observed.recv_timeout(Duration::from_secs(5)).unwrap(), 80);
    let token = worker.join().unwrap().unwrap();
    assert_eq!(
        store
            .verify_scope(&token, "writer-time-fixture", 80)
            .unwrap()
            .issued_at,
        "80"
    );
    timed_credential_grant::exercise(&store);
    assert!(
        store
            .verify_scope(&token, "writer-time-fixture", 79)
            .is_err()
    );
}
pub(crate) fn job() -> Job {
    let identity = FileIdentity {
        path: "synthetic-unit-fixture".into(),
        bytes: "1".into(),
        sha256: "00".repeat(32),
    };
    let asset = Asset {
        source_object: None,
        display_name: String::new(),
        id: "test-asset".into(),
        creator: "alice".into(),
        identity: identity.clone(),
        probe: MediaProbe {
            probe_timeout: None,
            stream_details: Default::default(),
            streams: vec![],
            format: "unit-fixture".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: serde_json::json!([]),
            verification_scope: "unit-only".into(),
        },
    };
    let resolution = CleanResolution {
        action: CleanAction::CopyUnchanged,
        streams: vec![],
        outcomes: vec![],
        reasons: vec![],
        warnings: vec![],
        preservation: Preservation::default(),
        metadata_patch: None,
        chapter_import: None,
    };
    let mut plan = Plan {
        cover_add: None,
        cover_edit: None,
        video_signaling: None,
        video_sample_aspect_ratio: None,
        audio_normalization: Vec::new(),
        packet_cut: None,
        subtitle_burn: None,
        audio_edit: None,
        media_join: None,
        video_retime: None,
        avc_export: None,
        nvidia_binding: None,
        added_tracks: Vec::new(),
        execution_limits: None,
        file_times: None,
        schema_version: 1,
        required_rights: None,
        creation_audit: None,
        id: "test-plan".into(),
        creator: "alice".into(),
        hash: String::new(),
        source: asset,
        output: "unit-output".into(),
        ffmpeg: identity.clone(),
        ffprobe: identity,
        resolution,
        argv_template: vec![],
        created_at: "100".into(),
        expires_at: "1000".into(),
        verification_scope: "unit-only".into(),
    };
    plan.hash = nw_domain::plans::digest(&plan).unwrap();
    Job {
        native_nvidia_closure: None,
        remux_progress: None,
        progress: None,
        file_times: None,
        id: "test-job".into(),
        creator: "alice".into(),
        plan,
        state: JobState::Queued,
        prepared_argv: None,
        prepared_stages: Vec::new(),
        owned_staging: None,
        artifact: None,
        verification: None,
        error: None,
    }
}
fn request(scope: String) -> Request {
    Request {
        api_version: 1,
        request_id: "first".into(),
        command: CommandRef {
            id: "jobs.submit".into(),
            version: 1,
        },
        project: None,
        replay_scope: Some(scope),
        idempotency_key: Some("unit-key".into()),
        params: serde_json::json!({"plan_id":"test-plan","plan_hash":job().plan.hash}),
    }
}
// Synthetic queue facts exercise storage only; these are never media/runtime evidence.
pub(crate) fn batch_plan_fixture(
    store: &Store,
    count: usize,
    persist: usize,
) -> (
    nw_domain::batches::BatchPlan,
    nw_domain::batches::Batch,
    Vec<Plan>,
) {
    use nw_domain::batches::*;
    let mut children = Vec::new();
    let mut items = Vec::new();
    for index in 0..count {
        let mut plan = job().plan;
        plan.schema_version = 2;
        plan.id = format!("child-{index}");
        plan.source.id = format!("asset-{index}");
        plan.source.identity.path = format!("/synthetic/source-{index}.mkv");
        plan.source.identity.sha256 = format!("{index:064x}");
        plan.output = format!("/synthetic/output-{index}.mkv");
        let mut rights = nw_domain::plans::RequiredRights::native(
            plan.source.identity.clone(),
            plan.output.clone(),
        );
        rights.data_root = store.root_id().into();
        plan.required_rights = Some(rights);
        plan.creation_audit = Some(nw_domain::plans::CreationAudit {
            principal: "alice".into(),
            policy_revision: 0,
        });
        plan.hash = nw_domain::plans::digest(&plan).unwrap();
        if index < persist {
            store.put(&format!("plan/{}", plan.id), &plan).unwrap();
        }
        items.push(PlannedItem {
            companion: None,
            index: index as u32,
            asset_id: plan.source.id.clone(),
            source_sha256: plan.source.identity.sha256.clone(),
            source_bytes: plan.source.identity.bytes.clone(),
            output_name: format!("output-{index}.mkv"),
            requested_output: plan.output.clone(),
            plan: Some(PlanReference {
                id: plan.id.clone(),
                hash: plan.hash.clone(),
            }),
            action: Some(plan.resolution.action.clone()),
            error: None,
            extraction: None,
            packet_cut: None,
        });
        children.push(plan);
    }
    let mut plan = BatchPlan {
        schema_version: 1,
        id: "batch-plan".into(),
        creator: "alice".into(),
        data_root: store.root_id().into(),
        hash: String::new(),
        created_at: "100".into(),
        expires_at: "1000".into(),
        failure_policy: FailurePolicy::RejectAll,
        unresolved_policy: UnresolvedPolicy::Reject,
        unresolved: Vec::new(),
        items,
        folder_intake: None,
    };
    plan.hash = plan.digest().unwrap();
    store.put("batch-plan/batch-plan", &plan).unwrap();
    let batch = Batch {
        schema_version: 1,
        id: "batch".into(),
        creator: "alice".into(),
        plan_id: plan.id.clone(),
        plan_hash: plan.hash.clone(),
        accepted_at: "99999".into(),
        members: (0..count)
            .map(|index| BatchMember {
                index: index as u32,
                job_id: Some(format!("batch-job-{index}")),
            })
            .collect(),
    };
    (plan, batch, children)
}
fn batch_fixture(
    store: &Store,
    count: usize,
    persist: usize,
) -> (
    nw_domain::batches::BatchPlan,
    nw_domain::batches::Batch,
    Vec<Plan>,
    Request,
    nw_domain::access::ExecutionAuthorization,
) {
    let (plan, batch, children) = batch_plan_fixture(store, count, persist);
    let mut request = Request::query(
        "batches.submit",
        serde_json::json!({"plan_id":plan.id,"plan_hash":plan.hash}),
    );
    request.replay_scope = Some(store.issue_scope("alice", 100).unwrap());
    request.idempotency_key = Some("accept-batch".into());
    let auth = nw_domain::access::ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    };
    (plan, batch, children, request, auth)
}
pub(super) fn full_bounded_batch_and_receipt_commit_together_and_replay_ignores_new_targets() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let (plan, batch, _children, request, auth) = batch_fixture(&store, 64, 64);
    let accepted = store
        .accept_batch_with_clock("alice", &request, &plan, &batch, &auth, || Ok(102))
        .unwrap();
    assert_eq!(accepted.result.as_ref().unwrap()["accepted_jobs"], 64);
    assert_eq!(accepted.result.as_ref().unwrap()["accepted_at"], "102");
    let stored: nw_domain::batches::Batch = store.get("batch/batch").unwrap().unwrap();
    assert_eq!(
        stored.accepted_at, "102",
        "The writer admission clock replaces caller audit time"
    );
    assert_eq!(store.list::<Job>("job/", 128).unwrap().len(), 64);
    for index in 0..64 {
        assert_eq!(
            store
                .inspect_job(&format!("batch-job-{index}"))
                .unwrap()
                .state,
            JobState::Queued
        );
        assert!(
            store
                .get::<nw_domain::access::ExecutionAuthorization>(&format!(
                    "job-auth/batch-job-{index}"
                ))
                .unwrap()
                .is_some()
        );
    }
    drop(store);
    let store = Store::open(root.path()).unwrap();
    let mut invalid = plan.clone();
    invalid.hash = "not-a-valid-new-plan".into();
    let mut retry = request.clone();
    retry.request_id = "separate-process-retry".into();
    let replay = store
        .accept_batch_with_clock("alice", &retry, &invalid, &batch, &auth, || Ok(103))
        .unwrap();
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.request_id, "separate-process-retry");
    assert_eq!(store.list::<Job>("job/", 128).unwrap().len(), 64);
    retry.params["plan_hash"] = "changed".into();
    assert_eq!(
        store
            .accept_batch_with_clock("alice", &retry, &plan, &batch, &auth, || Ok(103))
            .unwrap_err()
            .code,
        "IDEMPOTENCY_CONFLICT"
    );
    let mut ordinary = Request::query(
        "assets.register",
        serde_json::json!({"path":"/synthetic/source"}),
    );
    ordinary.replay_scope = request.replay_scope.clone();
    ordinary.idempotency_key = Some("ordinary-budget".into());
    let records = (0..65)
        .map(|index| (format!("unit/budget-{index}"), serde_json::json!(true)))
        .collect::<Vec<_>>();
    assert_eq!(
        store
            .commit_with_clock(
                "alice",
                &ordinary,
                || Ok(104),
                serde_json::json!({}),
                &records
            )
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    queue_admission::batch_reserves_exact_child_count();
}
pub(super) fn late_child_failure_rolls_back_every_job_group_and_receipt_before_a_safe_retry() {
    use nw_domain::access::ExecutionAuthorization;

    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let (plan, batch, children, request, auth) = batch_fixture(&store, 2, 1);
    assert_eq!(
        store
            .accept_batch_with_clock("alice", &request, &plan, &batch, &auth, || Ok(101))
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );
    assert!(
        store
            .get::<nw_domain::batches::Batch>("batch/batch")
            .unwrap()
            .is_none()
    );
    assert!(store.list::<Job>("job/", 8).unwrap().is_empty());
    assert!(
        store
            .list::<ExecutionAuthorization>("job-auth/", 8)
            .unwrap()
            .is_empty()
    );
    assert!(store.replay("alice", &request, 101).unwrap().is_none());
    store
        .put(&format!("plan/{}", children[1].id), &children[1])
        .unwrap();
    let accepted = store
        .accept_batch_with_clock("alice", &request, &plan, &batch, &auth, || Ok(102))
        .unwrap();
    assert!(accepted.ok);
    assert_eq!(store.list::<Job>("job/", 8).unwrap().len(), 2);
    assert_eq!(
        store
            .list::<ExecutionAuthorization>("job-auth/", 8)
            .unwrap()
            .len(),
        2
    );
    projects::exercise_atomic_projects();
}
pub(super) fn batch_cancellation_journals_requests_without_claiming_a_running_writer_stopped() {
    use nw_domain::batches::CancelMember;
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let (plan, batch, _children, accepted, auth) = batch_fixture(&store, 2, 2);
    store
        .accept_batch_with_clock("alice", &accepted, &plan, &batch, &auth, || Ok(101))
        .unwrap();
    store
        .transition_job("batch-job-0", JobState::Queued, JobState::Running)
        .unwrap();
    let mut request = Request::query("batches.cancel", serde_json::json!({"id":batch.id}));
    request.replay_scope = accepted.replay_scope.clone();
    request.idempotency_key = Some("cancel-batch".into());
    let patches = [
        CancelMember {
            job_id: "batch-job-0".into(),
            expected_state: JobState::Running,
        },
        CancelMember {
            job_id: "batch-job-1".into(),
            expected_state: JobState::Queued,
        },
    ];
    let result = serde_json::json!({"batch_id":batch.id,"members":[
        {"job_id":"batch-job-0","state":"running","cancel_requested":true},
        {"job_id":"batch-job-1","state":"cancelled","cancel_requested":true}
    ]});
    let response = store
        .cancel_batch_with_clock("alice", &request, &batch, &patches, result.clone(), || {
            Ok(102)
        })
        .unwrap();
    assert_eq!(
        store.inspect_job("batch-job-0").unwrap().state,
        JobState::Running
    );
    assert_eq!(
        store.inspect_job("batch-job-1").unwrap().state,
        JobState::Cancelled
    );
    let receipt_key = store.replay_key("alice", &request, 102).unwrap().0;
    for id in ["batch-job-0", "batch-job-1"] {
        let active: serde_json::Value = store.get(&format!("cancel/{id}")).unwrap().unwrap();
        assert_eq!(active["receipt"]["key"], receipt_key);
    }
    let replay = store
        .cancel_batch_with_clock("alice", &request, &batch, &patches, result.clone(), || {
            Ok(103)
        })
        .unwrap();
    assert_eq!(replay.receipt_id, response.receipt_id);
    request.idempotency_key = Some("stale-patch".into());
    let wrong = [CancelMember {
        job_id: "batch-job-1".into(),
        expected_state: JobState::Queued,
    }];
    assert_eq!(
        store
            .cancel_batch_with_clock("alice", &request, &batch, &wrong, result, || Ok(103))
            .unwrap_err()
            .code,
        "STALE_JOB_STATE"
    );
    assert!(store.replay("alice", &request, 103).unwrap().is_none());
}
fn submit_legacy(
    store: &Store,
    principal: &str,
    request: &Request,
    job: &Job,
    now: u64,
) -> Result<Response> {
    store.accept_legacy_job_with_clock(
        request,
        job,
        &nw_domain::access::ExecutionAuthorization {
            principal: principal.into(),
            profile: None,
            revision: 0,
        },
        &tokio_util::sync::CancellationToken::new(),
        || Ok(now),
    )
}

pub(super) fn receipt_and_queued_job_survive_restart_and_replay_precedes_target_validation() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let identity = store.root_id().to_owned();
    let req = request(store.issue_scope("alice", 100).unwrap());
    let accepted = submit_legacy(&store, "alice", &req, &job(), 100).unwrap();
    drop(store);
    let store = Store::open(root.path()).unwrap();
    assert_eq!(store.root_id(), identity);
    assert_eq!(
        store.inspect_job("test-job").unwrap().state,
        JobState::Queued
    );
    for key in [
        "job-auth/test-job",
        "publication/test-job",
        "cancel/test-job",
    ] {
        assert!(store.get::<serde_json::Value>(key).unwrap().is_some());
    }
    let mut obsolete = job();
    obsolete.creator = "invalid-new-target".into();
    let mut retry = req.clone();
    retry.request_id = "lost-response-retry".into();
    let replay = submit_legacy(&store, "alice", &retry, &obsolete, 101).unwrap();
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.request_id, "lost-response-retry");
    retry.params["plan_hash"] = "different-meaning".into();
    assert_eq!(
        submit_legacy(&store, "alice", &retry, &job(), 101)
            .unwrap_err()
            .code,
        "IDEMPOTENCY_CONFLICT"
    );
    legacy_acceptance_uses_transaction_time_and_keeps_exact_receipts();
    queue_admission::legacy_reserves_one_slot_and_replays_while_full();
    queue_admission::media_v1_replays_before_proposal_validation();
}

fn legacy_acceptance_uses_transaction_time_and_keeps_exact_receipts() {
    use nw_domain::access::ExecutionAuthorization;
    use tokio_util::sync::CancellationToken;

    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let mut request = request(store.issue_scope("alice", 100).unwrap());
    let mut candidate = job();
    candidate.plan.expires_at = "102".into();
    candidate.plan.hash = nw_domain::plans::digest(&candidate.plan).unwrap();
    request.params["plan_hash"] = candidate.plan.hash.clone().into();
    let authorization = ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    };
    let cancel = CancellationToken::new();
    let submit = |request: &Request, candidate: &Job, now| {
        store.accept_legacy_job_with_clock(request, candidate, &authorization, &cancel, || Ok(now))
    };
    assert_eq!(
        submit(&request, &candidate, 102).unwrap_err().code,
        "INVALID_PLAN"
    );
    assert!(store.get::<Job>("job/test-job").unwrap().is_none());
    assert!(
        store
            .get::<ExecutionAuthorization>("job-auth/test-job")
            .unwrap()
            .is_none()
    );
    assert!(store.replay("alice", &request, 102).unwrap().is_none());

    candidate.plan.expires_at = "104".into();
    candidate.plan.hash = nw_domain::plans::digest(&candidate.plan).unwrap();
    request.params["plan_hash"] = candidate.plan.hash.clone().into();
    let accepted = submit(&request, &candidate, 103).unwrap();
    assert_eq!(
        store.inspect_job("test-job").unwrap().state,
        JobState::Queued
    );
    assert_eq!(
        store
            .get::<ExecutionAuthorization>("job-auth/test-job")
            .unwrap()
            .unwrap()
            .principal,
        "alice"
    );

    cancel.cancel();
    let mut retry = request.clone();
    retry.request_id = "expired-cancelled-retry".into();
    candidate.id = "proposed-job".into();
    let replay = submit(&retry, &candidate, 105).unwrap();
    assert_eq!(replay.request_id, retry.request_id);
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result, accepted.result);

    retry.idempotency_key = Some("cancelled-fresh-acceptance".into());
    candidate.plan.expires_at = "200".into();
    candidate.plan.hash = nw_domain::plans::digest(&candidate.plan).unwrap();
    retry.params["plan_hash"] = candidate.plan.hash.clone().into();
    assert_eq!(
        submit(&retry, &candidate, 105).unwrap_err().code,
        "CANCELLED"
    );
    assert!(store.get::<Job>("job/proposed-job").unwrap().is_none());
    assert!(store.replay("alice", &retry, 105).unwrap().is_none());
}
pub(super) fn scope_is_bound_to_principal_root_expiry_and_monotonic_clock() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let req = request(store.issue_scope("alice", 100).unwrap());
    assert_eq!(
        submit_legacy(&store, "bob", &req, &job(), 100)
            .unwrap_err()
            .code,
        "REPLAY_SCOPE_INVALID"
    );
    assert_eq!(
        submit_legacy(&store, "alice", &req, &job(), 100 + SCOPE_TTL)
            .unwrap_err()
            .code,
        "REPLAY_SCOPE_EXPIRED"
    );
    let _new = store.issue_scope("alice", 200).unwrap();
    assert_eq!(
        submit_legacy(&store, "alice", &req, &job(), 150)
            .unwrap_err()
            .code,
        "REPLAY_SCOPE_INVALID"
    );
    let other = tempfile::tempdir().unwrap();
    let other = Store::open(other.path()).unwrap();
    assert_eq!(
        submit_legacy(&other, "alice", &req, &job(), 200)
            .unwrap_err()
            .code,
        "REPLAY_SCOPE_INVALID"
    );
}
pub(super) fn single_owner_and_terminal_state_guards_are_enforced() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    assert!(Store::open(root.path()).is_err());
    let req = request(store.issue_scope("alice", 100).unwrap());
    submit_legacy(&store, "alice", &req, &job(), 100).unwrap();
    store
        .transition_job("test-job", JobState::Queued, JobState::Cancelled)
        .unwrap();
    assert_eq!(
        store
            .transition_job("test-job", JobState::Cancelled, JobState::Running)
            .unwrap_err()
            .code,
        "INVALID_JOB_TRANSITION"
    );
    assert_eq!(
        store.inspect_job("test-job").unwrap().state,
        JobState::Cancelled
    );
}
pub(super) fn version_one_roots_are_preserved_for_an_explicit_generation_migration() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let identity = store.root_id().to_owned();
    store
        .put(
            "migration/sentinel",
            &serde_json::json!({"retained":"original"}),
        )
        .unwrap();
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        table.insert("meta/schema", b"1".as_slice()).unwrap();
    }
    write.commit().unwrap();
    drop(store);
    match Store::open(root.path()) {
        Err(error) => assert_eq!(error.code, "STORE_VERSION_UNSUPPORTED"),
        Ok(_) => panic!("A prior store generation was implicitly rewritten"),
    }
    let db = Database::create(root.path().join("store.redb")).unwrap();
    let read = db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    assert_eq!(table.get("meta/schema").unwrap().unwrap().value(), b"1");
    assert_eq!(
        table.get("meta/root").unwrap().unwrap().value(),
        identity.as_bytes()
    );
    let raw = table.get("migration/sentinel").unwrap().unwrap();
    let value: serde_json::Value = serde_json::from_slice(raw.value()).unwrap();
    assert_eq!(value["retained"], "original");
}
pub(super) fn unsupported_store_schema_is_never_reinitialized() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        table
            .insert("meta/schema", b"future-version".as_slice())
            .unwrap();
    }
    write.commit().unwrap();
    drop(store);
    match Store::open(root.path()) {
        Err(error) => assert_eq!(error.code, "STORE_VERSION_UNSUPPORTED"),
        Ok(_) => panic!("Future schema was wrongly initialized"),
    };
    let db = Database::create(root.path().join("store.redb")).unwrap();
    let read = db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    assert_eq!(
        table.get("meta/schema").unwrap().unwrap().value(),
        b"future-version"
    );
}
pub(super) fn oversized_reply_is_rejected_before_any_mutation_or_receipt_commits() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let request = request(store.issue_scope("alice", 100).unwrap());
    let record = ("unit/side-effect".into(), serde_json::json!(true));
    let oversized =
        serde_json::json!({"payload":"x".repeat(nw_domain::commands::MAX_RESULT_BYTES)});
    assert_eq!(
        store
            .commit(
                "alice",
                &request,
                100,
                oversized,
                std::slice::from_ref(&record)
            )
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    let mut replay = request.clone();
    replay.request_id = "\0".repeat(128);
    assert!(replay.validate().is_ok());
    let placeholder = serde_json::json!({"payload":""});
    let mut wire = Response::success(&replay.request_id, placeholder);
    wire.receipt_id = Some("70756b61-4eed-4e08-8000-e72e91f561cc".into());
    let max_payload =
        nw_domain::commands::MAX_RESULT_BYTES - serde_json::to_vec(&wire).unwrap().len();
    let result = serde_json::json!({"payload":"x".repeat(max_payload + 1)});
    assert_eq!(
        store
            .commit(
                "alice",
                &request,
                100,
                result,
                std::slice::from_ref(&record)
            )
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    assert!(store.get::<bool>("unit/side-effect").unwrap().is_none());
    assert!(store.replay("alice", &request, 100).unwrap().is_none());

    let result = serde_json::json!({"payload":"x".repeat(max_payload)});
    let committed = store
        .commit("alice", &request, 100, result, &[record])
        .unwrap();
    let recovered = store
        .replay("alice", &replay, 100)
        .unwrap()
        .unwrap()
        .bounded();
    assert!(recovered.ok && recovered.receipt_id.is_some());
    assert_eq!(recovered.request_id, replay.request_id);
    assert_eq!(recovered.receipt_id, committed.receipt_id);
    assert_eq!(recovered.result, committed.result);
    assert_eq!(
        serde_json::to_vec(&recovered).unwrap().len(),
        nw_domain::commands::MAX_RESULT_BYTES
    );
}

pub(super) fn profile_quota_rejects_only_new_records_and_keeps_existing_policy_writable() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    for page in 0..2 {
        let records = (0..64)
            .map(|index| {
                (
                    format!("profile/unit-{}", page * 64 + index),
                    serde_json::json!(true),
                )
            })
            .collect::<Vec<_>>();
        store.internal_batch(&records).unwrap();
    }
    assert_eq!(
        store.put("profile/one-too-many", &true).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
    store.put("profile/unit-0", &false).unwrap();
    assert_eq!(store.get::<bool>("profile/unit-0").unwrap(), Some(false));
    assert!(store.get::<bool>("profile/one-too-many").unwrap().is_none());
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for index in 0..128 {
            let name = format!("bare-namespace-{index}");
            table.insert(name.as_str(), b"true".as_slice()).unwrap();
        }
    }
    write.commit().unwrap();
    store.put("bare-namespace-0/child", &false).unwrap();
    assert_eq!(
        store.get::<bool>("bare-namespace-0/child").unwrap(),
        Some(false)
    );
    assert_eq!(
        store
            .put("unknown-namespace/child", &true)
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
}
