//! One atomic edit restores a chain of exact linked source boundaries.
use super::*;
use nw_domain::projects::through_edits::JOIN;

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let first = &fixture.clips[0];
    let linked = &fixture.clips[2];
    fixture
        .accept(fixture.request(
            "clips.link",
            "plural-through-link",
            json!({"clip_ids":[first,linked],"link_policy":"expand"}),
        ))
        .await;
    fixture
        .accept(fixture.request(
            asset_labels::UPDATE,
            "plural-through-label",
            json!({"target_ids":[first],"label_id":"forest"}),
        ))
        .await;
    let originals = [fixture.raw(first), fixture.raw(linked)];
    let first_clip: Clip = fixture.entity(first).payload("clip").unwrap();
    let split = |clip: &EntityId, numerator: &str, key: &str| {
        fixture.request(
            "clips.split",
            key,
            json!({
                "clip_id":clip,"at_sequence":{"num":numerator,"den":"4"},"link_policy":"expand"
            }),
        )
    };
    let members = |result: Value| {
        let mut ids =
            serde_json::from_value::<[EntityId; 2]>(result["created"]["clip_ids"].clone()).unwrap();
        if fixture
            .entity(&ids[0])
            .payload::<Clip>("clip")
            .unwrap()
            .track_id
            != first_clip.track_id
        {
            ids.swap(0, 1);
        }
        ids
    };
    let middle = members(
        fixture
            .accept(split(first, "1", "plural-through-split-one"))
            .await,
    );
    let last = members(
        fixture
            .accept(split(&middle[0], "2", "plural-through-split-two"))
            .await,
    );
    let first_pair = json!({"left_id":first,"right_id":middle[0]});
    let second_pair = json!({"left_id":middle[0],"right_id":last[0]});
    let request = |key: &str, pairs: Vec<Value>| {
        fixture.request(
            JOIN,
            key,
            json!({
                "adjacent_clip_pairs":pairs,"attribute_equality_policy":"exact"
            }),
        )
    };
    for (key, pairs, code) in [
        (
            "reverse",
            vec![
                first_pair.clone(),
                json!({"left_id":last[0],"right_id":middle[0]}),
            ],
            "THROUGH_EDIT_REQUIRED",
        ),
        (
            "duplicate",
            vec![first_pair.clone(), first_pair.clone()],
            "VALIDATION_ERROR",
        ),
        (
            "linked-duplicate",
            vec![
                first_pair.clone(),
                json!({"left_id":linked,"right_id":middle[1]}),
            ],
            "VALIDATION_ERROR",
        ),
        (
            "unrelated",
            vec![
                first_pair.clone(),
                json!({"left_id":middle[0],"right_id":fixture.clips[1]}),
            ],
            "THROUGH_EDIT_REQUIRED",
        ),
    ] {
        fixture
            .reject_unchanged(request(&format!("plural-through-{key}"), pairs), code)
            .await;
    }
    let pairs = vec![second_pair, first_pair];
    fixture
        .accept(fixture.request(
            asset_labels::UPDATE,
            "plural-through-different-label",
            json!({"target_ids":[last[0]],"label_id":"blue"}),
        ))
        .await;
    fixture
        .reject_unchanged(
            request("plural-through-label-reject", pairs.clone()),
            "THROUGH_EDIT_REQUIRED",
        )
        .await;
    fixture
        .accept(fixture.request("history.undo", "plural-through-restore-label", json!({})))
        .await;
    let original = fixture.entity(&last[0]);
    let mut future = original.clone();
    future.extensions.insert(
        "fixture_future_timing".into(),
        serde_json::value::to_raw_value(&true).unwrap(),
    );
    fixture.install_future_envelope(future);
    fixture
        .reject_unchanged(
            request("plural-through-future-attribute", pairs.clone()),
            "UNSUPPORTED_SEMANTIC_NODE",
        )
        .await;
    fixture.install_future_envelope(original);
    let linked_clip: Clip = fixture.entity(linked).payload("clip").unwrap();
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "plural-through-lock",
            json!({"track_id":linked_clip.track_id,"locked":true}),
        ))
        .await;
    fixture
        .reject_unchanged(
            request("plural-through-locked", pairs.clone()),
            "ENTITY_LOCKED",
        )
        .await;
    fixture
        .accept(fixture.request("history.undo", "plural-through-unlock", json!({})))
        .await;
    let mut stale = request("plural-through-stale", pairs.clone());
    stale.project.as_mut().unwrap().expected_revision = Some("1".into());
    fixture.reject_unchanged(stale, "STALE_REVISION").await;
    let split_rows: Vec<_> = [first, linked]
        .into_iter()
        .chain(&middle)
        .chain(&last)
        .map(|id| (id, fixture.raw(id)))
        .collect();
    let request = request("plural-through-rejoin", pairs);
    let accepted = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let result = accepted.result.unwrap();
    assert_eq!(result["created"], json!({"joined_count":4}));
    assert_eq!(result["changed_ids"].as_array().unwrap().len(), 8);
    let base = result["base_revision"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert_eq!(result["revision"], (base + 1).to_string());
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert!(replay.ok, "{:?}", replay.error);
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result.unwrap(), result);
    assert_eq!([fixture.raw(first), fixture.raw(linked)], originals);
    {
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        assert!(
            middle
                .iter()
                .chain(&last)
                .all(|id| read.raw_entity(id).unwrap().is_none())
        );
    }
    fixture
        .accept(fixture.request("history.undo", "plural-through-undo", json!({})))
        .await;
    for (id, raw) in split_rows {
        assert_eq!(fixture.raw(id), raw);
    }
    fixture
        .accept(fixture.request("history.redo", "plural-through-redo", json!({})))
        .await;
    assert_eq!([fixture.raw(first), fixture.raw(linked)], originals);
}
