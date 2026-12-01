//! Exercise retained shortcut settings through the canonical owner route.
use super::*;

pub(super) async fn cases() {
    use nw_domain::shortcuts;
    let already_custom: shortcuts::Keymap = serde_json::from_value(json!({"overrides":[{
        "action":"next_edit","chord":{"key":"v","command":true}
    }]}))
    .unwrap();
    already_custom.validate().unwrap();
    assert!(
        already_custom
            .binding(shortcuts::Action::PasteClips)
            .0
            .is_none()
    );
    let fixture = Fixture::new().await;
    let inspect = || {
        fixture.service.dispatch(
            fixture.context.clone(),
            Request::query(shortcuts::INSPECT, json!({})),
        )
    };
    let initial = inspect().await.result.unwrap();
    assert_eq!(initial["revision"], "0");
    assert_eq!(
        initial["effective"].as_array().unwrap().len(),
        shortcuts::DEFAULTS.len()
    );
    let update = |key, revision, overrides| {
        let mut request = Request::query(
            shortcuts::UPDATE,
            json!({"expected_revision":revision,"keymap":{"overrides":overrides}}),
        );
        request.replay_scope = Some(fixture.scope.clone());
        request.idempotency_key = Some(String::from(key));
        request
    };
    let conflict = json!([{"action":"next_edit","chord":{"key":"up"}}]);
    fixture
        .reject_unchanged(
            update("shortcut-conflict", "0", conflict),
            "SHORTCUT_CONFLICT",
        )
        .await;
    let draft =
        json!([{"action":"mark_in","chord":{"key":"d"}},{"action":"slip_right","chord":null}]);
    let request = update("shortcut-update", "0", draft.clone());
    let accepted = fixture.accept(request.clone()).await;
    assert_eq!(fixture.accept(request).await, accepted);
    assert_eq!(accepted["revision"], "1");
    assert_eq!(accepted["keymap"]["overrides"], draft);
    assert_eq!(inspect().await.result.unwrap(), accepted);
    let other = fixture.service.profile_context("browser").unwrap();
    let untouched = fixture
        .service
        .dispatch(other, Request::query(shortcuts::INSPECT, json!({})))
        .await;
    assert_eq!(untouched.result.unwrap(), initial);
    fixture
        .reject_unchanged(update("shortcut-stale", "0", json!([])), "STALE_REVISION")
        .await;
    let restored = fixture
        .accept(update("shortcut-reset", "1", json!([])))
        .await;
    assert_eq!(restored["effective"], initial["effective"]);
    assert_eq!(restored["revision"], "2");
}
