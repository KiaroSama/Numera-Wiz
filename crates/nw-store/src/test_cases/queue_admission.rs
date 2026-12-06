//! Exercise the shared durable queue limit and replay order.
use super::*;
use nw_domain::{
    access::ExecutionAuthorization,
    media_execution::{
        AcceptedMediaPayload, MAX_QUEUE, MediaArtifact, MediaArtifactState, MediaJobKind,
        MediaJobState, MediaJobV1, MediaOutputClaim, MediaResourceReservation,
    },
    records::{NativeObjectIdentity, NativeObjectKind},
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

fn fill_to_one_slot(store: &Store) {
    let mut queued = job();
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for index in 0..MAX_QUEUE - 1 {
            queued.id = format!("quota-job-{index}");
            let key = format!("job/{}", queued.id);
            table
                .insert(key.as_str(), encode(&queued).unwrap().as_slice())
                .unwrap();
        }
    }
    write.commit().unwrap();
}

pub(super) fn legacy_reserves_one_slot_and_replays_while_full() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    fill_to_one_slot(&store);
    let mut terminal = job();
    terminal.id = "quota-terminal".into();
    terminal.state = JobState::Cancelled;
    store.put("job/quota-terminal", &terminal).unwrap();
    let request = request(store.issue_scope("alice", 100).unwrap());
    let mut candidate = job();
    let auth = ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    };
    let cancel = CancellationToken::new();
    let accept = |request: &Request, candidate: &Job, now| {
        store.accept_legacy_job_with_clock(request, candidate, &auth, &cancel, || Ok(now))
    };
    let accepted = accept(&request, &candidate, 101).unwrap();
    assert_eq!(accepted.result.as_ref().unwrap()["job_id"], candidate.id);
    assert_eq!(
        store.inspect_job(&candidate.id).unwrap().state,
        JobState::Queued
    );
    candidate.id = "quota-extra".into();
    let replay = accept(&request, &candidate, 102).unwrap();
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result, accepted.result);

    let mut fresh = request.clone();
    fresh.idempotency_key = Some("at-capacity".into());
    assert_eq!(
        accept(&fresh, &candidate, 102).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
    assert!(store.get::<Job>("job/quota-extra").unwrap().is_none());
    assert!(
        store
            .get::<ExecutionAuthorization>("job-auth/quota-extra")
            .unwrap()
            .is_none()
    );
    assert!(store.replay("alice", &fresh, 102).unwrap().is_none());
    production_legacy_acceptance_requires_the_retained_plan();
}

fn production_legacy_acceptance_requires_the_retained_plan() {
    use nw_domain::plans::{CreationAudit, RequiredRights, digest};

    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let mut request = request(store.issue_scope("alice", 100).unwrap());
    let mut candidate = job();
    let plan = &mut candidate.plan;
    plan.schema_version = 2;
    let mut rights = RequiredRights::native(plan.source.identity.clone(), plan.output.clone());
    rights.data_root = store.root_id().into();
    plan.required_rights = Some(rights);
    plan.creation_audit = Some(CreationAudit {
        principal: "alice".into(),
        policy_revision: 0,
    });
    plan.hash = digest(plan).unwrap();
    request.params["plan_hash"] = plan.hash.clone().into();
    let plan_key = format!("plan/{}", plan.id);
    let auth = ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    };
    let cancel = CancellationToken::new();
    let accept = |request: &Request, candidate: &Job, now| {
        store.accept_retained_legacy_job_with_clock(request, candidate, &auth, &cancel, || Ok(now))
    };
    let refuse_without_acceptance = |request: &Request, candidate: &Job, now| {
        assert_eq!(
            accept(request, candidate, now).unwrap_err().code,
            "INVALID_PLAN"
        );
        assert!(store.replay("alice", request, now).unwrap().is_none());
        for prefix in ["job/", "job-auth/", "publication/", "cancel/"] {
            assert!(store.list::<Value>(prefix, 4).unwrap().is_empty());
        }
    };
    refuse_without_acceptance(&request, &candidate, 101);

    let mut substituted = candidate.clone();
    substituted.plan.expires_at = "102".into();
    assert_eq!(digest(&substituted.plan).unwrap(), candidate.plan.hash);
    store.put(&plan_key, &substituted.plan).unwrap();
    refuse_without_acceptance(&request, &candidate, 101);
    refuse_without_acceptance(&request, &substituted, 102);

    substituted.plan = candidate.plan.clone();
    substituted.plan.required_rights.as_mut().unwrap().data_root = "another-root".into();
    substituted.plan.hash = digest(&substituted.plan).unwrap();
    let mut foreign_request = request.clone();
    foreign_request.params["plan_hash"] = substituted.plan.hash.clone().into();
    store.put(&plan_key, &substituted.plan).unwrap();
    refuse_without_acceptance(&foreign_request, &substituted, 103);

    store.put(&plan_key, &candidate.plan).unwrap();
    let accepted = accept(&request, &candidate, 104).unwrap();
    assert_eq!(accepted.result.as_ref().unwrap()["job_id"], candidate.id);
    assert_eq!(
        store.inspect_job(&candidate.id).unwrap().plan.hash,
        candidate.plan.hash
    );
    store.remove(&plan_key).unwrap();
    candidate.id = "candidate-after-replay".into();
    let replay = accept(&request, &candidate, 105).unwrap();
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result, accepted.result);
    request.idempotency_key = Some("fresh-after-plan-removal".into());
    assert_eq!(
        accept(&request, &candidate, 106).unwrap_err().code,
        "INVALID_PLAN"
    );
    assert!(store.replay("alice", &request, 106).unwrap().is_none());
    for prefix in ["job/", "job-auth/", "publication/", "cancel/"] {
        assert_eq!(store.list::<Value>(prefix, 4).unwrap().len(), 1);
    }
}

pub(super) fn batch_reserves_exact_child_count() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    fill_to_one_slot(&store);
    let (plan, batch, _children, request, auth) = batch_fixture(&store, 2, 2);
    let submit =
        |now| store.accept_batch_with_clock("alice", &request, &plan, &batch, &auth, || Ok(now));
    assert_eq!(submit(101).unwrap_err().code, "RESOURCE_LIMIT");
    assert!(
        store
            .get::<nw_domain::batches::Batch>("batch/batch")
            .unwrap()
            .is_none()
    );
    assert!(store.replay("alice", &request, 101).unwrap().is_none());
    for member in &batch.members {
        let id = member.job_id.as_deref().unwrap();
        assert!(store.get::<Job>(&format!("job/{id}")).unwrap().is_none());
        assert!(
            store
                .get::<ExecutionAuthorization>(&format!("job-auth/{id}"))
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .get::<Value>(&format!("publication/{id}"))
                .unwrap()
                .is_none()
        );
    }
    store
        .transition_job("quota-job-0", JobState::Queued, JobState::Cancelled)
        .unwrap();
    let accepted = submit(102).unwrap();
    assert_eq!(accepted.result.as_ref().unwrap()["accepted_jobs"], 2);
    let replay = submit(103).unwrap();
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result, accepted.result);
    let first_id = batch.members[0].job_id.as_deref().unwrap();
    let second_id = batch.members[1].job_id.as_deref().unwrap();
    let first_slot = format!("publication/{first_id}");
    let second_slot = format!("publication/{second_id}");
    let first: Value = store.get(&first_slot).unwrap().unwrap();
    let second: Value = store.get(&second_slot).unwrap().unwrap();
    assert_eq!(first["legacy_publication_reservation"], 1);
    assert_eq!(first["job_id"], first_id);
    assert_eq!(second["job_id"], second_id);

    let mut stop = Request::query("batches.cancel", json!({"id":batch.id}));
    stop.replay_scope = request.replay_scope.clone();
    stop.idempotency_key = Some("retire-batch-reservation".into());
    let stopped = store
        .cancel_batch_with_clock(
            "alice",
            &stop,
            &batch,
            &[nw_domain::batches::CancelMember {
                job_id: first_id.into(),
                expected_state: JobState::Queued,
            }],
            json!({"batch_id":batch.id,"members":[
                {"job_id":first_id,"state":"cancelled","cancel_requested":true}
            ]}),
            || Ok(104),
        )
        .unwrap();
    assert!(stopped.receipt_id.is_some());
    assert_eq!(
        store.inspect_job(first_id).unwrap().state,
        JobState::Cancelled
    );
    assert!(store.get::<Value>(&first_slot).unwrap().is_none());
    assert_eq!(store.get::<Value>(&second_slot).unwrap().unwrap(), second);
}

pub(super) fn media_v1_replays_before_proposal_validation() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let mut request = Request::query("jobs.submit", json!({"media_plan_json":"retained review"}));
    request.replay_scope = Some(store.issue_scope("alice", 100).unwrap());
    request.idempotency_key = Some("retained-media-receipt".into());
    // Seed a receipt with the same writer as media acceptance. This fixture tests
    // replay order without needing project media or the media generation floor.
    let receipt = store
        .commit(
            "alice",
            &request,
            101,
            json!({"job_id":"retained-media","state":"queued"}),
            &[],
        )
        .unwrap();
    let payload = AcceptedMediaPayload {
        schema_version: 1,
        plan_id: String::new(),
        plan_hash: String::new(),
        raw_sha256: String::new(),
        media_plan_json: "{}".into(),
    };
    let proposal = invalid_media_proposal();
    let auth = ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    };
    let submit = |request: &Request, cancellation: &CancellationToken| {
        store.accept_media_with_clock(request, &proposal, &payload, &auth, cancellation, || {
            Ok(102)
        })
    };
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    request.request_id = "media-retry".into();
    let replay = submit(&request, &cancelled).unwrap();
    assert_eq!(replay.request_id, request.request_id);
    assert_eq!(replay.receipt_id, receipt.receipt_id);
    assert_eq!(replay.result, receipt.result);

    request.idempotency_key = Some("fresh-invalid-media".into());
    assert_eq!(submit(&request, &cancelled).unwrap_err().code, "CANCELLED");
    assert!(store.replay("alice", &request, 102).unwrap().is_none());
    let validation = proposal.validate_payload(&payload).unwrap_err();
    assert_eq!(
        submit(&request, &CancellationToken::new())
            .unwrap_err()
            .code,
        validation.code
    );
    assert!(store.replay("alice", &request, 102).unwrap().is_none());
    assert!(store.list::<Job>("job/", 8).unwrap().is_empty());
}

fn invalid_media_proposal() -> MediaJobV1 {
    MediaJobV1 {
        envelope_version: 0,
        payload_kind: MediaJobKind::MediaJobV1,
        id: "replacement-proposal".into(),
        creator: "other-principal".into(),
        plan_id: String::new(),
        plan_hash: String::new(),
        payload_sha256: String::new(),
        revision: "0".into(),
        accepted_at: "0".into(),
        queue_ticket: String::new(),
        state: MediaJobState::Queued,
        output: MediaOutputClaim {
            artifact_id: String::new(),
            job_id: String::new(),
            principal: String::new(),
            output: String::new(),
            parent: NativeObjectIdentity {
                schema_version: 1,
                kind: NativeObjectKind::UnixDeviceInode,
                volume: "0".into(),
                object: "0".into(),
                created_ns: None,
            },
        },
        resources: MediaResourceReservation {
            schema_version: 1,
            plan_id: String::new(),
            plan_hash: String::new(),
            raw_sha256: String::new(),
            cpu_threads: 0,
            process_slots: 0,
            render_timeout_seconds: 0,
            verify_timeout_seconds: 0,
            estimated_memory_bytes: "0".into(),
            reservation_pool_bytes: "0".into(),
            queue_metadata_reservation_bytes: "0".into(),
            scratch_bytes: "0".into(),
            maximum_output_bytes: "0".into(),
            observed_peak_memory_bytes: None,
        },
        stages: Vec::new(),
        artifact: MediaArtifact {
            id: String::new(),
            state: MediaArtifactState::Planned,
            identity: None,
            verification: None,
        },
        owned_staging: None,
        progress: None,
        error: None,
    }
}
