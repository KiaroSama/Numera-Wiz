//! Exercise reserved Legacy journal capacity through the existing frozen store runner.
use super::*;
use nw_domain::access::{ExecutionAuthorization, Publication};
use redb::ReadableTableMetadata;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

fn authorization() -> ExecutionAuthorization {
    ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    }
}

fn publication(job: &Job) -> Publication {
    Publication {
        read_purpose_version: 1,
        job_id: job.id.clone(),
        proof: "unit-capacity-proof".into(),
        output: job.plan.output.clone(),
        identity: FileIdentity {
            path: job.plan.output.clone(),
            ..job.plan.source.identity.clone()
        },
        verified: "unit capacity verification".into(),
        published: false,
    }
}

fn admit(store: &Store, job: &Job, request: &Request, now: u64) -> Result<Response> {
    store.accept_legacy_job_with_clock(
        request,
        job,
        &authorization(),
        &CancellationToken::new(),
        || Ok(now),
    )
}

fn fill_journal_prefix(store: &Store, count: usize) {
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for index in 0..count {
            let key = format!("publication/capacity-fixture-{index}");
            table.insert(key.as_str(), b"null".as_slice()).unwrap();
        }
    }
    write.commit().unwrap();
}

fn fill_global_to(store: &Store, limit: u64) {
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for slot in table.len().unwrap()..limit {
            let key = format!("unit-quota/capacity-fixture-{slot}");
            table.insert(key.as_str(), b"null".as_slice()).unwrap();
        }
        assert_eq!(table.len().unwrap(), limit);
    }
    write.commit().unwrap();
}

fn reserve_and_fence_at_both_limits() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let request = request(store.issue_scope("alice", 100).unwrap());
    let job = job();
    let key = format!("publication/{}", job.id);
    let accepted = admit(&store, &job, &request, 101).unwrap();
    drop(store);

    let store = Store::open(root.path()).unwrap();
    assert_eq!(
        admit(&store, &job, &request, 102).unwrap().receipt_id,
        accepted.receipt_id
    );
    store
        .transition_job(&job.id, JobState::Queued, JobState::Running)
        .unwrap();
    store
        .transition_job(&job.id, JobState::Running, JobState::Verifying)
        .unwrap();
    fill_journal_prefix(&store, 4095);
    fill_global_to(&store, 49000);
    let preimage = store.db.begin_read().unwrap();
    let before = preimage.open_table(RECORDS).unwrap();
    let old = before.get(key.as_str()).unwrap().unwrap();
    assert!(matches!(
        crate::records::legacy_reservation::decode_row(old.value()).unwrap(),
        crate::records::legacy_reservation::Row::Reserved(_)
    ));
    let saturated_rows = before.len().unwrap();
    assert_eq!(saturated_rows, 49000);
    let cancel_key = format!("cancel/{}", job.id);
    let pending_cancel = before.get(cancel_key.as_str()).unwrap().unwrap();
    crate::records::legacy_cancel::validate_changed(&before, &cancel_key, pending_cancel.value())
        .unwrap();
    let mut expected = publication(&job);
    store.publication_fence(&expected).unwrap();
    let fenced_rows = {
        let read = store.db.begin_read().unwrap();
        let fenced = read.open_table(RECORDS).unwrap();
        assert!(fenced.get(cancel_key.as_str()).unwrap().is_none());
        let rows = fenced.len().unwrap();
        assert_eq!(rows, saturated_rows - 1);
        rows
    };
    let mut too_late = Request::query("jobs.cancel", serde_json::json!({"id":job.id}));
    too_late.replay_scope = request.replay_scope.clone();
    too_late.idempotency_key = Some("published-cancel-cutoff".into());
    assert_eq!(
        store
            .cancel_legacy_job_with_clock("alice", &too_late, &job.id, || Ok(103))
            .unwrap_err()
            .code,
        "CANCELLATION_TOO_LATE"
    );
    assert!(store.replay("alice", &too_late, 103).unwrap().is_none());
    store
        .published(
            &job.id,
            expected.identity.clone(),
            expected.verified.clone(),
        )
        .unwrap();
    expected.published = true;
    let current = store.db.begin_read().unwrap();
    let after = current.open_table(RECORDS).unwrap();
    let new = after.get(key.as_str()).unwrap().unwrap();
    assert_eq!(new.value(), encode(&expected).unwrap());
    assert_eq!(after.len().unwrap(), fenced_rows);
    assert!(after.get(cancel_key.as_str()).unwrap().is_none());
    crate::restoration_legacy::validate_removed(
        &before,
        &after,
        &cancel_key,
        pending_cancel.value(),
    )
    .unwrap();
    assert_eq!(
        after
            .get("publication/capacity-fixture-4094")
            .unwrap()
            .unwrap()
            .value(),
        b"null"
    );
    crate::restoration_legacy::validate_transition(&before, &after, &key, old.value(), new.value())
        .unwrap();
    assert!(
        crate::restoration_legacy::validate_transition(
            &after,
            &before,
            &key,
            new.value(),
            old.value()
        )
        .is_err()
    );
    assert!(
        crate::restoration_legacy::validate_removed(&after, &before, &key, new.value()).is_err()
    );
}

fn keeps_earlier_unreserved_capacity() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let request = request(store.issue_scope("alice", 100).unwrap());
    let candidate = job();
    let (mut plan, mut batch, _, mut batch_request, batch_auth) = batch_fixture(&store, 1, 0);
    plan.failure_policy = nw_domain::batches::FailurePolicy::ContinueWithRejected;
    plan.items[0].plan = None;
    plan.items[0].action = None;
    plan.items[0].error = Some(nw_domain::DomainError::object_not_found());
    plan.hash = plan.digest().unwrap();
    batch.plan_hash = plan.hash.clone();
    batch.members[0].job_id = None;
    batch_request.params = serde_json::json!({"plan_id":plan.id, "plan_hash":plan.hash});
    store.put("batch-plan/batch-plan", &plan).unwrap();
    let submit = |now| {
        store.accept_batch_with_clock("alice", &batch_request, &plan, &batch, &batch_auth, || {
            Ok(now)
        })
    };
    let mut earlier = job();
    earlier.id = "older-without-reservation".into();
    store
        .put("job/older-without-reservation", &earlier)
        .unwrap();
    store
        .put("job-auth/older-without-reservation", &authorization())
        .unwrap();

    let refuse = || {
        let error = admit(&store, &candidate, &request, 101).unwrap_err();
        assert_eq!(error.code, "RESOURCE_LIMIT");
        assert_eq!(
            error.message,
            "Earlier accepted jobs still need publication journal headroom"
        );
        for key in ["publication/test-job", "job/test-job", "job-auth/test-job"] {
            assert!(store.get::<Value>(key).unwrap().is_none());
        }
        assert!(store.replay("alice", &request, 101).unwrap().is_none());
    };

    fill_journal_prefix(&store, 4095);
    refuse();
    store.remove("publication/capacity-fixture-0").unwrap();
    fill_global_to(&store, 48995);
    refuse();
    store.remove("unit-quota/capacity-fixture-48994").unwrap();
    let accepted = admit(&store, &candidate, &request, 101).unwrap();
    assert!(accepted.receipt_id.is_some());
    store.remove("unit-quota/capacity-fixture-48993").unwrap();
    {
        let read = store.db.begin_read().unwrap();
        assert_eq!(read.open_table(RECORDS).unwrap().len().unwrap(), 48998);
    }
    let denied = submit(102).unwrap_err();
    assert_eq!(denied.code, "RESOURCE_LIMIT");
    assert_eq!(
        denied.message,
        "Earlier accepted jobs still need publication journal headroom"
    );
    assert!(store.get::<Value>("batch/batch").unwrap().is_none());
    assert!(
        store
            .replay("alice", &batch_request, 102)
            .unwrap()
            .is_none()
    );

    store.remove("unit-quota/capacity-fixture-48992").unwrap();
    let accepted = submit(103).unwrap();
    assert!(accepted.receipt_id.is_some());
    assert_eq!(accepted.result.as_ref().unwrap()["accepted_jobs"], 0);
    assert_eq!(accepted.result.as_ref().unwrap()["rejected_candidates"], 1);
    assert!(store.get::<Value>("job/batch-job-0").unwrap().is_none());
    store
        .transition_job(&earlier.id, JobState::Queued, JobState::Running)
        .unwrap();
    store
        .transition_job(&earlier.id, JobState::Running, JobState::Verifying)
        .unwrap();
    store.publication_fence(&publication(&earlier)).unwrap();

    let replay = submit(104).unwrap();
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result, accepted.result);
    let read = store.db.begin_read().unwrap();
    assert_eq!(read.open_table(RECORDS).unwrap().len().unwrap(), 49000);
}

fn occupied_and_retired() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let request = request(store.issue_scope("alice", 100).unwrap());
    let job = job();
    let key = format!("publication/{}", job.id);
    let expected = publication(&job);
    store.put(&key, &expected).unwrap();
    let retained = {
        let read = store.db.begin_read().unwrap();
        let table = read.open_table(RECORDS).unwrap();
        table.get(key.as_str()).unwrap().unwrap().value().to_vec()
    };
    assert_eq!(
        admit(&store, &job, &request, 101).unwrap_err().code,
        "OBJECT_CONFLICT"
    );
    assert!(store.get::<Value>("job/test-job").unwrap().is_none());
    assert!(store.replay("alice", &request, 101).unwrap().is_none());
    let mut historical = job.clone();
    historical.state = JobState::Verifying;
    store.put("job/test-job", &historical).unwrap();
    store.put("job-auth/test-job", &authorization()).unwrap();
    assert_eq!(
        store.publication_fence(&expected).unwrap_err().code,
        "VERIFICATION_FAILED"
    );
    assert_eq!(
        store.inspect_job(&job.id).unwrap().state,
        JobState::Verifying
    );
    let read = store.db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    assert_eq!(
        table.get(key.as_str()).unwrap().unwrap().value(),
        retained.as_slice()
    );
    drop(table);
    drop(read);

    let mut unused = job;
    unused.id = "unused-legacy".into();
    let key = format!("publication/{}", unused.id);
    let accepted = admit(&store, &unused, &request, 102).unwrap();
    let preimage = store.db.begin_read().unwrap();
    let before = preimage.open_table(RECORDS).unwrap();
    let prior = before.get(key.as_str()).unwrap().unwrap();
    let mut stop = Request::query("jobs.cancel", serde_json::json!({"id":unused.id}));
    stop.replay_scope = request.replay_scope.clone();
    stop.idempotency_key = Some("cancel-unused-legacy-reservation".into());
    let response = store
        .cancel_legacy_job_with_clock("alice", &stop, &unused.id, || Ok(103))
        .unwrap();
    assert!(response.receipt_id.is_some());
    let current = store.db.begin_read().unwrap();
    let after = current.open_table(RECORDS).unwrap();
    assert!(after.get(key.as_str()).unwrap().is_none());
    crate::restoration_legacy::validate_removed(&before, &after, &key, prior.value()).unwrap();
    assert!(
        crate::restoration_legacy::validate_removed(&before, &before, &key, prior.value()).is_err()
    );
    assert_eq!(
        store
            .replay("alice", &request, 104)
            .unwrap()
            .unwrap()
            .receipt_id,
        accepted.receipt_id
    );
}

pub(super) fn exercise() {
    reserve_and_fence_at_both_limits();
    keeps_earlier_unreserved_capacity();
    occupied_and_retired();
}
