//! Exercise retained shortcut settings through the canonical owner route.
use super::*;

pub(super) async fn cases() {
    use nw_domain::shortcuts;
    new_marker_defaults_preserve_saved_assignments();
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

fn new_marker_defaults_preserve_saved_assignments() {
    use nw_domain::shortcuts::{Action, Keymap, Scope, View};
    let read = |rows| serde_json::from_value::<Keymap>(json!({"overrides": rows})).unwrap();
    let prior = read(json!([
        {"action":"next_edit","chord":{"key":"m","shift":true}},
        {"action":"previous_edit","chord":{"key":"m","alt":true}}
    ]));
    prior.validate().unwrap();
    let (primary, alternate) = prior.binding(Action::PreviousMarker);
    assert_eq!(
        json!(primary),
        json!({"key":"m","command":true,"shift":true})
    );
    assert_eq!(alternate, None);
    assert_eq!(prior.binding(Action::NextMarker), (None, None));
    assert_eq!(
        json!(prior.binding(Action::NextEdit).0),
        json!({"key":"m","shift":true})
    );

    let project_claim = read(json!([
        {"action":"undo","chord":{"key":"m","command":true,"shift":true}},
        {"action":"mark_in","chord":{"key":"m","alt":true}}
    ]));
    project_claim.validate().unwrap();
    let (primary, alternate) = project_claim.binding(Action::PreviousMarker);
    assert_eq!(primary, None);
    assert_eq!(json!(alternate), json!({"key":"m","alt":true}));
    let disabled = read(json!([{"action":"previous_marker","chord":null}]));
    assert_eq!(disabled.binding(Action::PreviousMarker), (None, None));

    let row = View::new(Revision(0), Keymap::default());
    let previous = row
        .effective
        .iter()
        .find(|row| row.action == Action::PreviousMarker)
        .unwrap();
    assert_eq!(previous.scope, Scope::Timeline);
    assert_eq!(
        previous.canonical_command.as_deref(),
        Some(nw_domain::projects::marker_navigation::COMMAND)
    );
    assert_eq!(
        json!(previous.chord),
        json!({"key":"m","command":true,"shift":true})
    );
    assert_eq!(
        json!(previous.browser_alternative),
        json!({"key":"m","alt":true})
    );
    let next = row
        .effective
        .iter()
        .find(|row| row.action == Action::NextMarker)
        .unwrap();
    assert_eq!(next.scope, Scope::Timeline);
    assert_eq!(next.canonical_command, previous.canonical_command);
    assert_eq!(json!(next.chord), json!({"key":"m","shift":true}));
    assert_eq!(next.browser_alternative, None);

    let inspect = nw_domain::commands::descriptor(nw_domain::shortcuts::INSPECT).unwrap();
    assert_eq!(
        inspect.result_schema.unwrap()["properties"]["effective"]["maxItems"],
        json!(row.effective.len())
    );
}
