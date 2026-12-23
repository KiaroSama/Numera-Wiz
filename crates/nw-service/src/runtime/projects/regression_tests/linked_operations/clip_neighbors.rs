//! Project the neighboring IDs through the real retained store and command.
use super::*;

pub(super) async fn verify(fixture: &Fixture, left: &EntityId, right: &EntityId) {
    let before = fixture.history_hash();
    let request = |clip: &EntityId, limit, include| {
        let mut params = json!({"projection":"entity","entity_id":clip,"limit":limit});
        if include {
            params["include_adjacent"] = json!(true);
        }
        let mut request = Request::query("projects.inspect", params);
        request.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        request
    };
    for limit in 2..=7 {
        let response = fixture
            .service
            .dispatch(fixture.context.clone(), request(left, limit, false))
            .await;
        assert!(response.ok, "{:?}", response.error);
    }
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request(right, 1, false))
        .await;
    assert!(response.ok, "{:?}", response.error);
    for (clip, include, expected) in [
        (left, false, None),
        (left, true, Some(json!({"left":null,"right":right}))),
        (right, true, Some(json!({"left":left,"right":null}))),
    ] {
        let response = fixture
            .service
            .dispatch(fixture.context.clone(), request(clip, 1, include))
            .await;
        assert!(response.ok, "{:?}", response.error);
        assert!(response.receipt_id.is_none());
        let result = response.result.unwrap();
        assert_eq!(result["entity"]["id"], clip.as_str());
        assert_eq!(result.get("adjacent_clips"), expected.as_ref());
    }
    let ninth = fixture
        .service
        .dispatch(fixture.context.clone(), request(left, 8, false))
        .await;
    assert_eq!(ninth.error.unwrap().code, "RESOURCE_LIMIT");
    assert!(ninth.receipt_id.is_none());
    assert_eq!(fixture.history_hash(), before);
}
