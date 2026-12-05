//! Verify a retained cold publication can settle without releasing quarantine.
use super::*;
use nw_platform::claims::{Destination, DestinationClaims};

pub(super) async fn exercise_quarantined_cold_retry(publishing: &Job, queued: &Job) {
    let root = tempfile::tempdir().unwrap();
    let service = Service::open_runtime(root.path().to_owned(), None, false, true)
        .await
        .unwrap();
    let key = |job: &Job| format!("job/{}", job.id);
    service.store.put(&key(publishing), publishing).unwrap();
    service.store.put(&key(queued), queued).unwrap();
    let parent = nw_engine::output_parent_stamp(&publishing.plan)
        .unwrap()
        .object_identity()
        .unwrap();
    let destination = Destination::reviewed(Path::new(&publishing.plan.output), &parent).unwrap();
    let claim = DestinationClaims::acquire(vec![destination], CancellationToken::new())
        .await
        .unwrap();
    service.quarantine_execution_async().await;
    service.dispatcher_ready.store(true, Ordering::Release);
    let starting = service.clone();
    let blocked = tokio::task::spawn_blocking(move || {
        let mut uploads_recovered = false;
        starting.resume_dispatcher(&mut uploads_recovered)
    })
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(blocked.code, "PUBLICATION_BUSY");
    assert!(recovery_retryable(&blocked));
    assert!(
        !service
            .dispatcher_receiver
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .records_recovered
    );
    assert_eq!(
        service.store.inspect_job(&publishing.id).unwrap().state,
        JobState::Publishing
    );
    drop(claim);
    service.request_dispatch_recovery();
    tokio::time::timeout(Duration::from_secs(5), async {
        while service.dispatch_recovery_active() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let repaired = service.store.inspect_job(&publishing.id).unwrap();
    assert_eq!(repaired.state, JobState::Interrupted);
    assert_eq!(repaired.error.unwrap().code, "PUBLICATION_UNCONFIRMED");
    assert_eq!(
        service.store.inspect_job(&queued.id).unwrap().state,
        JobState::Queued
    );
    assert!(
        service
            .dispatcher_receiver
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .records_recovered
    );
    assert!(service.execution_quarantined.load(Ordering::Acquire));
    assert!(service.heavy.is_closed());
    assert_eq!(service.pending.load(Ordering::Acquire), 1);
    assert!(service.cancellations.lock().unwrap().is_empty());
}
