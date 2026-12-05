//! Verify the first authorized cancellation at both existing storage ceilings.
use super::*;
use nw_domain::{access::ExecutionAuthorization, batches::CancelMember};
use redb::ReadableTableMetadata;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

fn raw(store: &Store, key: &str) -> Vec<u8> {
    let read = store.db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    table.get(key).unwrap().unwrap().value().to_vec()
}

fn fill_receipt_budget(store: &Store, scope: &str, promises: usize) {
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        let actual = table
            .range("receipt/"..)
            .unwrap()
            .take_while(|row| row.as_ref().unwrap().0.value().starts_with("receipt/"))
            .count();
        let mut archive = Request::query("jobs.cancel", json!({"id":"retained-receipt-fixture"}));
        archive.replay_scope = Some(scope.into());
        for index in actual..10000 - promises {
            archive.idempotency_key = Some(format!("older-cancel-receipt-{index}"));
            let key = store.replay_key("alice", &archive, 103).unwrap().0;
            let mut response = Response::success(
                "retained-cancel-fixture",
                json!({"job_id":"retained-receipt-fixture","state":"cancelled","cancel_requested":true}),
            );
            response.receipt_id = Some(Uuid::new_v4().to_string());
            let receipt = Receipt {
                digest: archive.structural_digest(),
                response,
                expires_at: 100 + SCOPE_TTL,
            };
            assert!(
                table
                    .insert(key.as_str(), encode(&receipt).unwrap().as_slice())
                    .unwrap()
                    .is_none()
            );
        }
    }
    write.commit().unwrap();
}

fn fill_record_budget(store: &Store) {
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for index in table.len().unwrap()..49000 {
            table
                .insert(
                    format!("unit-quota/cancel-capacity-{index}").as_str(),
                    b"null".as_slice(),
                )
                .unwrap();
        }
        assert_eq!(table.len().unwrap(), 49000);
    }
    write.commit().unwrap();
}

fn verify_receipt(store: &Store, request: &Request, response: &Response, now: u64) -> String {
    let mut replay = request.clone();
    replay.request_id = "legacy-cancel-replay".into();
    let replayed = store.replay("alice", &replay, now).unwrap().unwrap();
    assert_eq!(replayed.request_id, replay.request_id);
    assert_eq!(replayed.receipt_id, response.receipt_id);
    assert_eq!(replayed.result, response.result);
    store.replay_key("alice", request, now).unwrap().0
}

fn standalone() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let job = job();
    let scope = store.issue_scope("alice", 100).unwrap();
    let submit = request(scope.clone());
    let original = store
        .accept_legacy_job_with_clock(
            &submit,
            &job,
            &ExecutionAuthorization {
                principal: "alice".into(),
                profile: None,
                revision: 0,
            },
            &CancellationToken::new(),
            || Ok(101),
        )
        .unwrap();
    let retained_key = store.replay_key("alice", &submit, 101).unwrap().0;
    let retained_bytes = raw(&store, &retained_key);
    store
        .transition_job(&job.id, JobState::Queued, JobState::Running)
        .unwrap();
    store
        .transition_job(&job.id, JobState::Running, JobState::Verifying)
        .unwrap();

    store
        .put("cancel/historical-cancel-fixture", &true)
        .unwrap();
    let historic_marker = raw(&store, "cancel/historical-cancel-fixture");
    fill_receipt_budget(&store, &scope, 1);
    let mut ordinary = Request::query("assets.register", json!({"path":"capacity-fixture"}));
    ordinary.replay_scope = Some(scope.clone());
    ordinary.idempotency_key = Some("must-not-consume-cancel-promise".into());
    let refused = store
        .commit(
            "alice",
            &ordinary,
            103,
            json!({"asset_id":"capacity-fixture"}),
            &[],
        )
        .unwrap_err();
    assert_eq!(refused.code, "RESOURCE_LIMIT");
    assert!(refused.message.contains("Retained receipt/"));
    assert!(store.replay("alice", &ordinary, 103).unwrap().is_none());
    fill_record_budget(&store);
    assert_eq!(
        store
            .issue_scope("controller-without-a-rate-row", 103)
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    store.issue_scope("alice", 103).unwrap();
    let mut stop = Request::query("jobs.cancel", json!({"id":job.id}));
    stop.replay_scope = Some(scope);
    stop.idempotency_key = Some("first-cancel-at-both-caps".into());
    let marker_key = format!("cancel/{}", job.id);
    let publication_key = format!("publication/{}", job.id);
    let reader = store.db.begin_read().unwrap();
    let before = reader.open_table(RECORDS).unwrap();
    let prior_marker = before.get(marker_key.as_str()).unwrap().unwrap();
    let prior_publication = before.get(publication_key.as_str()).unwrap().unwrap();
    assert!(decode::<Value>(prior_marker.value()).unwrap()["receipt"].is_null());
    assert_eq!(
        store
            .cancel_legacy_job_with_clock("other", &stop, &job.id, || Ok(104))
            .unwrap_err()
            .code,
        "REPLAY_SCOPE_INVALID"
    );

    let cancelled = store
        .cancel_legacy_job_with_clock("alice", &stop, &job.id, || Ok(104))
        .unwrap();
    assert_eq!(
        cancelled.result,
        Some(json!({"job_id":job.id,"state":"verifying","cancel_requested":true}))
    );
    let receipt_key = verify_receipt(&store, &stop, &cancelled, 105);
    let current = store.db.begin_read().unwrap();
    let after = current.open_table(RECORDS).unwrap();
    let current_marker = after.get(marker_key.as_str()).unwrap().unwrap();
    let marker: Value = decode(current_marker.value()).unwrap();
    assert_eq!(marker["receipt"]["key"], receipt_key);
    assert_eq!(marker["receipt"]["digest"], stop.structural_digest());
    assert_eq!(after.len().unwrap(), 49000);
    assert!(after.get(publication_key.as_str()).unwrap().is_none());
    assert_eq!(raw(&store, &retained_key), retained_bytes);
    assert_eq!(
        raw(&store, "cancel/historical-cancel-fixture"),
        historic_marker
    );
    assert_eq!(
        store
            .replay("alice", &submit, 105)
            .unwrap()
            .unwrap()
            .receipt_id,
        original.receipt_id
    );
    crate::restoration_legacy::validate_transition(
        &before,
        &after,
        &marker_key,
        prior_marker.value(),
        current_marker.value(),
    )
    .unwrap();
    crate::restoration_legacy::validate_removed(
        &before,
        &after,
        &publication_key,
        prior_publication.value(),
    )
    .unwrap();
    assert!(
        crate::restoration_legacy::validate_removed(
            &before,
            &after,
            &marker_key,
            current_marker.value()
        )
        .is_err()
    );

    let mut conflicting = stop.clone();
    conflicting.params = json!({"id":"different-target"});
    assert_eq!(
        store
            .cancel_legacy_job_with_clock("alice", &conflicting, "different-target", || Ok(105))
            .unwrap_err()
            .code,
        "IDEMPOTENCY_CONFLICT"
    );
    let mut duplicate = stop;
    duplicate.idempotency_key = Some("fresh-repeated-cancel".into());
    assert_eq!(
        store
            .cancel_legacy_job_with_clock("alice", &duplicate, &job.id, || Ok(105))
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
}

fn batch() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let (plan, batch, _, submit, auth) = batch_fixture(&store, 2, 2);
    let accepted = store
        .accept_batch_with_clock("alice", &submit, &plan, &batch, &auth, || Ok(101))
        .unwrap();
    let retained_key = store.replay_key("alice", &submit, 101).unwrap().0;
    let retained_bytes = raw(&store, &retained_key);
    let first = batch.members[0].job_id.as_deref().unwrap();
    let second = batch.members[1].job_id.as_deref().unwrap();
    store
        .transition_job(second, JobState::Queued, JobState::Running)
        .unwrap();
    let scope = submit.replay_scope.as_deref().unwrap();
    fill_receipt_budget(&store, scope, 2);
    fill_record_budget(&store);
    let mut stop = Request::query("batches.cancel", json!({"id":batch.id}));
    stop.replay_scope = Some(scope.into());
    stop.idempotency_key = Some("first-batch-cancel-at-both-caps".into());
    let patches = [
        CancelMember {
            job_id: first.into(),
            expected_state: JobState::Queued,
        },
        CancelMember {
            job_id: second.into(),
            expected_state: JobState::Running,
        },
    ];
    let outcome = json!({"batch_id":batch.id,"members":[
        {"job_id":first,"state":"cancelled","cancel_requested":true},
        {"job_id":second,"state":"running","cancel_requested":true},
    ]});
    let mut wrong = patches.clone();
    wrong[1].expected_state = JobState::Verifying;
    assert_eq!(
        store
            .cancel_batch_with_clock("alice", &stop, &batch, &wrong, outcome.clone(), || Ok(104))
            .unwrap_err()
            .code,
        "STALE_JOB_STATE"
    );
    assert!(
        decode::<Value>(&raw(&store, &format!("cancel/{first}"))).unwrap()["receipt"].is_null()
    );

    let cancelled = store
        .cancel_batch_with_clock("alice", &stop, &batch, &patches, outcome.clone(), || {
            Ok(104)
        })
        .unwrap();
    assert_eq!(cancelled.result, Some(outcome));
    let key = verify_receipt(&store, &stop, &cancelled, 105);
    for id in [first, second] {
        assert_eq!(
            decode::<Value>(&raw(&store, &format!("cancel/{id}"))).unwrap()["receipt"]["key"],
            key
        );
        assert!(
            store
                .get::<Value>(&format!("publication/{id}"))
                .unwrap()
                .is_none()
        );
    }
    let current = store.db.begin_read().unwrap();
    let table = current.open_table(RECORDS).unwrap();
    assert_eq!(table.len().unwrap(), 48999);
    assert_eq!(store.inspect_job(first).unwrap().state, JobState::Cancelled);
    assert_eq!(store.inspect_job(second).unwrap().state, JobState::Running);
    assert_eq!(raw(&store, &retained_key), retained_bytes);
    assert_eq!(
        store
            .replay("alice", &submit, 105)
            .unwrap()
            .unwrap()
            .receipt_id,
        accepted.receipt_id
    );
}

pub(super) fn exercise() {
    standalone();
    batch();
}
