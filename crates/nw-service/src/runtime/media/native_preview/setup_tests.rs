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
