//! Exercise the actual control writer after a queued grant expires.
use super::Store;
use std::time::{Duration, Instant};

pub(super) fn exercise(store: &Store) {
    let key = "credential/timed-expiry-fixture";
    std::thread::scope(|scope| {
        let holder = store.db.begin_control_write().unwrap();
        let expires = Instant::now() + Duration::from_millis(50);
        let worker = scope.spawn(move || store.put_credential_before(key, &true, expires));
        let observation_limit = Instant::now() + Duration::from_secs(5);
        while store.db.active_transactions() != 2 && Instant::now() < observation_limit {
            std::thread::sleep(Duration::from_millis(1));
        }
        let queued = store.db.active_transactions() == 2;
        if queued {
            std::thread::sleep(expires.saturating_duration_since(Instant::now()));
        }
        drop(holder);
        let result = worker.join().unwrap();
        assert!(
            queued,
            "The credential write must wait at real writer admission"
        );
        assert_eq!(result.unwrap_err().code, "REQUEST_TIMEOUT");
    });
    assert!(store.get::<bool>(key).unwrap().is_none());

    let expires = Instant::now() + Duration::from_secs(5);
    store.put_credential_before(key, &true, expires).unwrap();
    assert_eq!(store.get::<bool>(key).unwrap(), Some(true));
    assert_eq!(
        store
            .put_credential_before("plan/timed-expiry-fixture", &true, expires)
            .unwrap_err()
            .code,
        "INVALID_RECORD"
    );
    assert!(
        store
            .get::<bool>("plan/timed-expiry-fixture")
            .unwrap()
            .is_none()
    );
}
