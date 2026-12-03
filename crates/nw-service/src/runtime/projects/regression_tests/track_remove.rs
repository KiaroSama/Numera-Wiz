//! Verify a reversible empty-lane removal over the owner's live project records.
use super::*;
use nw_domain::projects::track_remove::{COMMAND, Input};
use std::collections::BTreeSet;

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let occupied_clip: Clip = fixture.entity(&fixture.clips[3]).payload("clip").unwrap();
    let sequence = occupied_clip.sequence_id;
    let empty = occupied_clip.track_id;
    let snapshot = || {
        fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap()
    };
    let initial_tracks = snapshot().track_page(&sequence, None, 16, 16).unwrap();
    assert_eq!(initial_tracks.total_count, 2);
    let occupied = EntityId::parse(initial_tracks.items[1]["id"].as_str().unwrap()).unwrap();
    assert_eq!(initial_tracks.items[0]["id"], json!(empty));
    fixture.accept(fixture.request("clips.move", "occupy-second-track", json!({
        "clip_ids":[fixture.clips[3]],"target_track_id":occupied,"delta":{"num":"0","den":"1"},
        "collision":"reject","link_policy":"expand"
    }))).await;
    let before_page = snapshot().track_page(&sequence, None, 16, 16).unwrap();
    assert_eq!(before_page.items[1]["order"], 1);
    let params = |track: &EntityId| {
        serde_json::to_value(Input::empty(sequence.clone(), track.clone())).unwrap()
    };
    let request = |key, track: &EntityId| fixture.request(COMMAND, key, params(track));

    fixture
        .reject_unchanged(request("occupied", &occupied), "TRACK_NOT_EMPTY")
        .await;
    for (field, value) in [
        ("track_ids", json!([])),
        ("track_ids", json!([empty, occupied])),
        ("content_policy", json!("delete_clips")),
        ("reroute_policy", json!("first_track")),
    ] {
        let mut rejected = params(&empty);
        rejected[field] = value;
        fixture
            .reject_unchanged(
                fixture.request(COMMAND, &format!("refuse-{field}"), rejected),
                "VALIDATION_ERROR",
            )
            .await;
    }
    for locked in [true, false] {
        fixture
            .accept(fixture.request(
                "tracks.set_locked",
                &format!("track-lock-{locked}"),
                json!({"track_id":empty,"locked":locked}),
            ))
            .await;
        if locked {
            fixture
                .reject_unchanged(request("locked", &empty), "ENTITY_LOCKED")
                .await;
        }
    }
    let other: Clip = fixture.entity(&fixture.clips[0]).payload("clip").unwrap();
    fixture
        .reject_unchanged(
            fixture.request(
                COMMAND,
                "cross-sequence",
                json!({
                    "sequence_id":other.sequence_id, "track_ids":[empty],
                    "content_policy":"require_empty", "reroute_policy":"reject_dependents"
                }),
            ),
            "VALIDATION_ERROR",
        )
        .await;

    let dependent = EntityId::parse(Uuid::new_v4().to_string()).unwrap();
    let mut future = EntityEnvelope::new(
        &fixture.project,
        dependent,
        "future_annotation",
        Some(empty.clone()),
        "Annotation".into(),
        &json!({}),
    )
    .unwrap();
    future.semantic_scope = "annotation".into();
    fixture.install_future_envelope(future);
    assert!(!snapshot().has_dependency_target(&empty).unwrap());
    fixture
        .reject_unchanged(request("referenced", &empty), "TRACK_HAS_DEPENDENTS")
        .await;
    fixture
        .accept(fixture.request("history.undo", "remove-annotation", json!({})))
        .await;

    let sequence_before = fixture.raw(&sequence);
    let track_before = fixture.raw(&empty);
    let retained_ids = [&occupied, &fixture.clips[3], &fixture.sources[3]];
    let retained = retained_ids.map(|id| fixture.raw(id));
    let accepted_request = request("remove-empty", &empty);
    let mut stale = accepted_request.clone();
    stale.idempotency_key = Some("track-remove-stale".into());
    stale.project.as_mut().unwrap().expected_revision = Some("0".into());
    fixture.reject_unchanged(stale, "STALE_REVISION").await;

    let accepted = fixture
        .service
        .dispatch(fixture.context.clone(), accepted_request.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let result = accepted.result.as_ref().unwrap();
    let changed: BTreeSet<_> =
        serde_json::from_value::<Vec<EntityId>>(result["changed_ids"].clone())
            .unwrap()
            .into_iter()
            .collect();
    assert_eq!(changed, BTreeSet::from([empty.clone(), sequence.clone()]));
    let removed = snapshot().track_page(&sequence, None, 16, 16).unwrap();
    assert_eq!(removed.total_count, 1);
    assert_eq!(removed.items.as_slice(), &before_page.items[1..]);
    assert!(snapshot().raw_entity(&empty).unwrap().is_none());
    assert_eq!(retained_ids.map(|id| fixture.raw(id)), retained);
    fixture
        .reject_unchanged(request("last", &occupied), "LAST_SEQUENCE_TRACK")
        .await;

    fixture
        .accept(fixture.request("history.undo", "undo-track-removal", json!({})))
        .await;
    let restored = snapshot().track_page(&sequence, None, 16, 16).unwrap();
    assert_eq!(restored.total_count, 2);
    assert_eq!(restored.items, before_page.items);
    assert_eq!(fixture.raw(&sequence), sequence_before);
    assert_eq!(fixture.raw(&empty), track_before);
    fixture
        .accept(fixture.request("history.redo", "redo-track-removal", json!({})))
        .await;
    assert_eq!(
        snapshot()
            .track_page(&sequence, None, 16, 16)
            .unwrap()
            .items,
        removed.items
    );
    assert_eq!(retained_ids.map(|id| fixture.raw(id)), retained);
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), accepted_request)
        .await;
    assert!(replay.ok, "{:?}", replay.error);
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result, accepted.result);
}
