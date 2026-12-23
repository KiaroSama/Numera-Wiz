//! Verify that an already projected plan cannot outlive its access revision.
use super::{AccessProfile, Context, Request, Service};
use serde_json::json;
use std::sync::Arc;

pub(super) async fn reject_changed_policy(
    service: &Arc<Service>,
    reader: &Context,
    plan_id: &str,
    policy: &mut AccessProfile,
) {
    let mut revoked = policy.clone();
    revoked.revision += 1;
    revoked.allowed_command_ids.remove("plans.inspect");
    let weak = Arc::downgrade(service);
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        weak.upgrade()
            .unwrap()
            .store
            .put("profile/browser", &revoked)
            .unwrap();
    }));
    let request = Request::query("plans.inspect", json!({"id":plan_id}));
    let changed = service.dispatch(reader.clone(), request.clone()).await;
    *service.preflight_hook.lock().unwrap() = None;
    assert!(changed.result.is_none() && changed.receipt_id.is_none());
    let error = changed.error.unwrap();
    assert_eq!(error.code, "POLICY_CHANGED");
    assert!(error.retryable);

    let denied = service.dispatch(reader.clone(), request.clone()).await;
    assert!(denied.result.is_none() && denied.receipt_id.is_none());
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");

    policy.revision += 2;
    service.store.put("profile/browser", policy).unwrap();
    let restored = service.dispatch(reader.clone(), request).await;
    assert!(restored.ok, "{restored:?}");
    assert_eq!(restored.result.unwrap()["policy_revision"], policy.revision);
}
