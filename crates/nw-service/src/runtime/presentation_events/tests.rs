//! Presentation tests use the actual owner dispatcher and replay store.
use super::*;

pub(in crate::runtime) async fn clearing_preserves_history_and_newer_events() {
    let folder = tempfile::tempdir().unwrap();
    let service = Service::open(folder.path().to_path_buf(), None)
        .await
        .unwrap();
    let owner = service.owner();
    let browser = service.profile_context("browser").unwrap();
    let scope = service
        .dispatch(
            owner.clone(),
            Request::query("access.replay_scope.create", json!({})),
        )
        .await
        .result
        .unwrap()["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    let create = |name, key| {
        let mut value = Request::query("projects.create", json!({"name":name}));
        value.replay_scope = Some(scope.clone());
        value.idempotency_key = Some(key);
        value
    };
    let first_request = create("Event project", "event-first".into());
    let first = service.dispatch(owner.clone(), first_request.clone()).await;
    assert!(first.ok && first.receipt_id.is_some());
    let completed =
        json!({"filter":{"outcome":"completed","command_prefix":"projects."},"limit":16});
    let list = || Request::query(events::LIST, completed.clone());
    let isolated = service.dispatch(browser, list()).await;
    assert_eq!(isolated.result.unwrap()["entries"], json!([]));
    let early = service
        .dispatch(owner.clone(), list())
        .await
        .result
        .unwrap();
    assert_eq!(early["entries"].as_array().unwrap().len(), 1);
    assert_eq!(early["entries"][0]["command"], "projects.create");
    let rejected = service
        .dispatch(owner.clone(), create("", "event-invalid".into()))
        .await;
    assert!(!rejected.ok);
    let later = service
        .dispatch(
            owner.clone(),
            create("Event project after capture", "event-later".into()),
        )
        .await;
    assert!(later.ok);
    let input = json!({"owner_epoch":early["owner_epoch"],"through":early["through"],"filter":early["filter"]});
    let mut stale = input.clone();
    stale["owner_epoch"] = json!(Uuid::new_v4().to_string());
    let denied = service
        .dispatch(owner.clone(), Request::query(events::CLEAR, stale))
        .await;
    assert_eq!(denied.error.unwrap().code, "STALE_SESSION");
    let cleared = service
        .dispatch(owner.clone(), Request::query(events::CLEAR, input.clone()))
        .await;
    assert_eq!(cleared.result.unwrap()["cleared"], 1);
    let replayed_clear = service
        .dispatch(owner.clone(), Request::query(events::CLEAR, input))
        .await;
    assert_eq!(replayed_clear.result.unwrap()["cleared"], 0);
    let current = service
        .dispatch(owner.clone(), list())
        .await
        .result
        .unwrap();
    assert_eq!(current["entries"].as_array().unwrap().len(), 1);
    assert_ne!(current["through"], early["through"]);
    let failed = service
        .dispatch(
            owner.clone(),
            Request::query(
                events::LIST,
                json!({"filter":{"outcome":"failed"},"limit":16}),
            ),
        )
        .await
        .result
        .unwrap();
    assert_eq!(failed["entries"].as_array().unwrap().len(), 1);
    assert_eq!(failed["entries"][0]["command"], "projects.create");
    let replayed = service.dispatch(owner, first_request).await;
    assert_eq!(replayed.receipt_id, first.receipt_id);
    assert_eq!(replayed.result, first.result);
}
