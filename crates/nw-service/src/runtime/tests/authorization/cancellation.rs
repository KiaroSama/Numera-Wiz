//! Verify the owner's cancellation receipt against the durable job state.
use super::*;

pub(super) async fn verify_legacy_cancel_receipt(
    service: &Arc<Service>,
    owner: &Context,
    existing: &Job,
) {
    let _worker = service.heavy.clone().acquire_owned().await.unwrap();
    let queued = Job {
        id: "cancel-queued".into(),
        state: JobState::Queued,
        native_nvidia_closure: None,
        prepared_argv: None,
        prepared_stages: Vec::new(),
        file_times: None,
        artifact: None,
        verification: None,
        ..existing.clone()
    };
    service.store.put("job/cancel-queued", &queued).unwrap();
    let scope = service
        .store
        .issue_scope_with_clock(&owner.principal, || service.clock.now())
        .unwrap();
    let mut request = Request::query("jobs.cancel", json!({"id":queued.id}));
    request.replay_scope = Some(scope);
    request.idempotency_key = Some("queued-cancel".into());
    let accepted = service.dispatch(owner.clone(), request.clone()).await;
    assert!(accepted.ok && accepted.receipt_id.is_some(), "{accepted:?}");
    assert_eq!(
        accepted.result.as_ref().unwrap(),
        &json!({"job_id":queued.id,"state":"cancelled","cancel_requested":true})
    );
    assert_eq!(
        service.store.inspect_job(&queued.id).unwrap().state,
        JobState::Cancelled
    );

    request.request_id = "cancel-replay".into();
    let replay = service.dispatch(owner.clone(), request.clone()).await;
    assert!(replay.ok, "{replay:?}");
    assert_eq!(replay.request_id, request.request_id);
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result, accepted.result);

    request.idempotency_key = Some("already-cancelled".into());
    let terminal = service.dispatch(owner.clone(), request.clone()).await;
    assert!(terminal.ok, "{terminal:?}");
    assert_eq!(
        terminal.result.unwrap(),
        json!({"job_id":queued.id,"state":"cancelled","cancel_requested":false})
    );

    let publishing = Job {
        id: "cancel-publishing".into(),
        state: JobState::Publishing,
        ..queued
    };
    service
        .store
        .put("job/cancel-publishing", &publishing)
        .unwrap();
    request.params["id"] = json!(publishing.id);
    request.idempotency_key = Some("publishing-cancel".into());
    let refused = service.dispatch(owner.clone(), request.clone()).await;
    assert_eq!(refused.error.unwrap().code, "CANCELLATION_TOO_LATE");
    assert_eq!(
        service.store.inspect_job(&publishing.id).unwrap().state,
        JobState::Publishing
    );
    assert!(
        service
            .store
            .replay_with_clock(&owner.principal, &request, || service.clock.now())
            .unwrap()
            .is_none()
    );

    let unknown = "cancel-unknown-authority";
    let revoked = "cancel-revoked-authority";
    for id in [unknown, revoked] {
        let job = Job {
            id: id.into(),
            state: JobState::Running,
            ..existing.clone()
        };
        service.store.put(&format!("job/{id}"), &job).unwrap();
    }
    service
        .store
        .put(
            &format!("job-auth/{unknown}"),
            &json!({"principal":[],"profile":null}),
        )
        .unwrap();
    let watched =
        [unknown, revoked, publishing.id.as_str()].map(|id| (id, CancellationToken::new()));
    {
        let mut tokens = service.cancellations.lock().unwrap();
        for (id, token) in &watched {
            tokens.insert((*id).to_owned(), token.clone());
        }
    }
    assert_eq!(service.cancel_revoked().unwrap_err().code, "STORAGE_ERROR");
    assert!(!watched[0].1.is_cancelled());
    assert!(watched[1].1.is_cancelled());
    assert!(!watched[2].1.is_cancelled());
    let mut tokens = service.cancellations.lock().unwrap();
    for (id, _) in watched {
        tokens.remove(id);
    }
}
