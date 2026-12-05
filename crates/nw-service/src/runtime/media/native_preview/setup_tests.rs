//! Verify that a dropped setup request cannot free a still-active slot.
use super::*;

pub(super) async fn exercise_dropped_open(
    service: &Arc<Service>,
    owner: &Context,
    input: &OpenRequest,
) {
    let generation = service.native_preview_generation.load(Ordering::Acquire);
    let pending = service.pending.load(Ordering::Acquire);
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    let barrier = Mutex::new(Some((entered, waiting)));
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        let (entered, waiting) = barrier.lock().unwrap().take().unwrap();
        entered.send(()).unwrap();
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    }));

    let preparing = service.clone();
    let principal = owner.clone();
    let requested = input.clone();
    let opening = tokio::spawn(async move {
        preparing
            .open_native_preview(principal, requested, CancellationToken::new())
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), ready)
        .await
        .expect("Blocking native preview reached its real setup boundary")
        .unwrap();
    assert!(service.root.join("runtime/native-program").is_dir());
    *service.preflight_hook.lock().unwrap() = None;

    opening.abort();
    assert!(opening.await.unwrap_err().is_cancelled());
    let refused = service
        .open_native_preview(owner.clone(), input.clone(), CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(refused.code, "OWNER_BUSY");
    assert_eq!(service.native_preview_slot.available_permits(), 0);
    assert!(service.native_preview.lock().unwrap().is_none());

    resume.send(()).unwrap();
    let slot = tokio::time::timeout(
        Duration::from_secs(5),
        service.native_preview_slot.clone().acquire_owned(),
    )
    .await
    .expect("Cancelled native preparation released its slot after settling")
    .unwrap();
    assert_eq!(
        service.native_preview_generation.load(Ordering::Acquire),
        generation + 1
    );
    assert_eq!(service.pending.load(Ordering::Acquire), pending);
    assert!(service.native_preview.lock().unwrap().is_none());
    drop(slot);
}

pub(super) async fn uncertain_settlement_holds_the_preview_slot() {
    let cancel = CancellationToken::new();
    let error = settle_live_preview(Instant::now(), &cancel, async {
        cancel.cancelled().await;
        Err(DomainError::new(
            "TREE_TERMINATION_UNCERTAIN",
            "Fixture could not prove native process termination",
        ))
    })
    .await
    .unwrap_err();
    assert_eq!(error.code, "TREE_TERMINATION_UNCERTAIN");

    let (_root, service, _, _, _) = crate::runtime::tests::preflight_fixture().await;
    let idle = service.pending.load(Ordering::Acquire);
    let slot = service
        .native_preview_slot
        .clone()
        .try_acquire_owned()
        .unwrap();
    service.pending.fetch_add(1, Ordering::AcqRel);
    let pending = Pending(service.pending.clone());
    let owner = Arc::downgrade(&service);
    let (result, report) = watch::channel(None);
    let admission = service.execution_admission.lock().await;
    let mut finish = std::pin::pin!(finish_live_preview(
        &owner,
        &result,
        Err(error),
        (slot, pending)
    ));
    {
        let mut poll = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(std::future::Future::poll(finish.as_mut(), &mut poll).is_pending());
    }
    assert_eq!(service.native_preview_slot.available_permits(), 0);
    assert_eq!(service.pending.load(Ordering::Acquire), idle + 1);
    assert!(!service.execution_quarantined.load(Ordering::Acquire));
    assert!(report.borrow().is_none());

    drop(admission);
    finish.await;
    assert!(service.execution_quarantined.load(Ordering::Acquire));
    assert!(service.heavy.is_closed());
    assert_eq!(service.native_preview_slot.available_permits(), 1);
    assert_eq!(service.pending.load(Ordering::Acquire), idle + 1);
    let delivered = report.borrow();
    assert_eq!(
        delivered.as_ref().unwrap().as_ref().unwrap_err().code,
        "TREE_TERMINATION_UNCERTAIN",
    );
}
