//! Check the selected and focused paths within the existing owner regression entry.
use super::*;
use nw_domain::{projects::add_edit::COMMAND, time::Rational};

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let first_id = &fixture.clips[0];
    let second_id = &fixture.clips[2];
    let outside_id = &fixture.clips[1];
    let foreign_id = &fixture.clips[3];
    let first: Clip = fixture.entity(first_id).payload("clip").unwrap();
    let second: Clip = fixture.entity(second_id).payload("clip").unwrap();
    let cut = Rational::new(1, 2).unwrap();
    let selected = |point| {
        json!({
            "sequence_id":first.sequence_id,"at_sequence":point,
            "selected_clip_ids":[second_id,outside_id,first_id],
            "target_track_id":first.track_id
        })
    };
    let linked = fixture
        .accept(fixture.request(
            "clips.link",
            "add-edit-link",
            json!({"clip_ids":[first_id,second_id],"link_policy":"expand"}),
        ))
        .await;
    let original_group = linked["created"]["link_group_id"].as_str().unwrap();
    let first_before = fixture.raw(first_id);
    let second_before = fixture.raw(second_id);
    let outside_before = fixture.raw(outside_id);
    let mut wrong_sequence = selected(cut);
    wrong_sequence["selected_clip_ids"] = json!([first_id, foreign_id]);
    fixture
        .reject_unchanged(
            fixture.request(COMMAND, "add-edit-other-sequence", wrong_sequence),
            "OBJECT_NOT_FOUND",
        )
        .await;
    fixture
        .reject_unchanged(
            fixture.request(
                COMMAND,
                "add-edit-off-grid",
                selected(Rational::new(1, 3).unwrap()),
            ),
            "OFF_GRID",
        )
        .await;
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "add-edit-lock-track",
            json!({"track_id":second.track_id,"locked":true}),
        ))
        .await;
    fixture
        .reject_unchanged(
            fixture.request(COMMAND, "add-edit-locked", selected(cut)),
            "ENTITY_LOCKED",
        )
        .await;
    assert_eq!(fixture.raw(first_id), first_before);
    assert_eq!(fixture.raw(second_id), second_before);
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "add-edit-unlock-track",
            json!({"track_id":second.track_id,"locked":false}),
        ))
        .await;

    let boundary_request = fixture.request(COMMAND, "add-edit-boundary", selected(Rational::ZERO));
    let revision = boundary_request
        .project
        .as_ref()
        .unwrap()
        .expected_revision
        .as_deref();
    let history = fixture.history_hash();
    let unchanged = fixture.accept(boundary_request.clone()).await;
    assert_eq!(unchanged["revision"].as_str(), revision);
    assert_eq!(unchanged["no_change"], true);
    assert_eq!(
        unchanged["created"],
        json!({"clip_ids":[],"no_change":true})
    );
    assert_eq!(unchanged["changed_ids"], json!([]));
    assert_eq!(fixture.history_hash(), history);

    let request = fixture.request(COMMAND, "add-edit-linked", selected(cut));
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(response.ok, "{:?}", response.error);
    assert!(response.receipt_id.is_some());
    let result = response.result.as_ref().unwrap();
    assert_eq!(result["created"]["no_change"], false);
    assert_eq!(result["changed_ids"].as_array().unwrap().len(), 6);
    let right_ids: Vec<_> = result["created"]["clip_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| EntityId::parse(id.as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(
        right_ids.len(),
        2,
        "Both selected seeds refer to one linked cut"
    );
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert_eq!(
        serde_json::to_value(replay).unwrap(),
        serde_json::to_value(response).unwrap()
    );

    let mut right_group = None;
    for (left_id, prior) in [(first_id, &first), (second_id, &second)] {
        let left: Clip = fixture.entity(left_id).payload("clip").unwrap();
        let right = right_ids
            .iter()
            .map(|id| fixture.entity(id).payload::<Clip>("clip").unwrap())
            .find(|clip| clip.track_id == prior.track_id)
            .unwrap();
        assert_eq!(left.occurrence_id, prior.occurrence_id);
        assert_ne!(right.occurrence_id, prior.occurrence_id);
        assert_eq!(
            left.link_group_id.as_ref().unwrap().as_str(),
            original_group
        );
        let group = right.link_group_id.as_ref().unwrap();
        assert_ne!(group.as_str(), original_group);
        assert_eq!(
            right_group.get_or_insert_with(|| group.clone()).as_str(),
            group.as_str()
        );
        assert_eq!(left.source_id, prior.source_id);
        assert_eq!(right.source_id, prior.source_id);
        assert_eq!(left.source_range.start, prior.source_range.start);
        assert_eq!(left.source_range.end, cut);
        assert_eq!(right.source_range.start, cut);
        assert_eq!(right.source_range.end, prior.source_range.end);
        assert_eq!(left.end().unwrap(), right.sequence_start);
        assert_eq!(right.end().unwrap(), prior.end().unwrap());
    }
    assert_eq!(fixture.raw(outside_id), outside_before);

    let undone = fixture
        .accept(fixture.request("history.undo", "undo-add-edit", json!({})))
        .await;
    assert_eq!(undone["changed_ids"].as_array().unwrap().len(), 6);
    assert_eq!(fixture.raw(first_id), first_before);
    assert_eq!(fixture.raw(second_id), second_before);
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    for id in &right_ids {
        assert!(read.raw_entity(id).unwrap().is_none());
    }
    drop(read);

    let focused = fixture
        .accept(fixture.request(
            COMMAND,
            "add-edit-focused",
            json!({
                "sequence_id":first.sequence_id,"at_sequence":cut,
                "selected_clip_ids":[outside_id],"target_track_id":second.track_id
            }),
        ))
        .await;
    assert_eq!(focused["created"]["clip_ids"].as_array().unwrap().len(), 2);
    assert_eq!(fixture.raw(outside_id), outside_before);
}
