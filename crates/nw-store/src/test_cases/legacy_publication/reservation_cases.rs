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
    let preimage = store.db.begin_read().unwrap();
    let before = preimage.open_table(RECORDS).unwrap();
    let old = before.get(key.as_str()).unwrap().unwrap();
    assert!(matches!(
        crate::records::legacy_reservation::decode_row(old.value()).unwrap(),
        crate::records::legacy_reservation::Row::Reserved(_)
    ));
    store
        .transition_job(&job.id, JobState::Queued, JobState::Running)
        .unwrap();
    store
        .transition_job(&job.id, JobState::Running, JobState::Verifying)
        .unwrap();
    fill_journal_prefix(&store, 4095);
    fill_global_to(&store, 49000);
    let mut expected = publication(&job);
    store.publication_fence(&expected).unwrap();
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
    assert_eq!(after.len().unwrap(), 49000);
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
    fill_global_to(&store, 48996);
    refuse();
    store.remove("unit-quota/capacity-fixture-48995").unwrap();
    let accepted = admit(&store, &candidate, &request, 101).unwrap();
    assert!(accepted.receipt_id.is_some());
    let read = store.db.begin_read().unwrap();
    assert_eq!(read.open_table(RECORDS).unwrap().len().unwrap(), 48999);
}

fn occupied_and_retired() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let request = request(store.issue_scope("alice", 100).unwrap());
    let job = job();
    let key = format!("publication/{}", job.id);
    let expected = publication(&job);
    store.put(&key, &expected).unwrap();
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
        encode(&expected).unwrap()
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
    unused.state = JobState::Cancelled;
    let response = store
        .commit_with_clock(
            "alice",
            &stop,
            || Ok(103),
            serde_json::json!({"job_id":unused.id,"state":"cancelled","cancel_requested":true}),
            &[
                (format!("cancel/{}", unused.id), serde_json::json!(true)),
                (
                    format!("job/{}", unused.id),
                    serde_json::to_value(&unused).unwrap(),
                ),
            ],
        )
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
