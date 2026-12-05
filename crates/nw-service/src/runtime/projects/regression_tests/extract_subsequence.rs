//! Copy a source window and closed linked tracks through the real owner edit.
use super::*;
use nw_domain::{
    projects::subsequence::COMMAND,
    time::{Rational, TimeRange},
};

fn time(num: i64, den: i64) -> Rational {
    Rational::new(num, den).unwrap()
}

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let first = &fixture.clips[0];
    let linked = &fixture.clips[2];
    fixture
        .accept(fixture.request(
            "clips.link",
            "subsequence-link",
            json!({
                "clip_ids":[first,linked],"link_policy":"expand"
            }),
        ))
        .await;
    fixture
        .accept(fixture.request(
            asset_labels::UPDATE,
            "subsequence-label",
            json!({
                "target_ids":[first],"label_id":"forest"
            }),
        ))
        .await;
    let originals = [first, linked].map(|id| fixture.entity(id).payload::<Clip>("clip").unwrap());
    let sequence = &originals[0].sequence_id;
    let first_track = &originals[0].track_id;
    let second_track = &originals[1].track_id;
    fixture
        .accept(fixture.request(
            "tracks.set_enabled",
            "subsequence-participation",
            json!({
                "track_id":second_track,"enabled":false
            }),
        ))
        .await;
    let original_ids = [
        sequence,
        first_track,
        second_track,
        first,
        linked,
        &fixture.clips[1],
        &fixture.sources[0],
        &fixture.sources[2],
    ];
    let original_rows = original_ids.map(|id| (id, fixture.raw(id)));
    let range = TimeRange {
        start: time(1, 4),
        end: time(3, 4),
    };
    let params = json!({"sequence_id":sequence,"track_ids":[second_track,first_track],"range":range,
        "name":"کپی بازه", "source_removal":false});
    for (field, value, code) in [
        ("track_ids", json!([first_track]), "LINKED_TRACKS_REQUIRED"),
        (
            "track_ids",
            json!([first_track, first_track]),
            "VALIDATION_ERROR",
        ),
        ("source_removal", json!(true), "VALIDATION_ERROR"),
        (
            "range",
            json!({"start":time(1,8),"end":time(3,4)}),
            "OFF_GRID",
        ),
        (
            "range",
            json!({"start":time(1,1),"end":time(4,1)}),
            "SUBSEQUENCE_EMPTY",
        ),
    ] {
        let mut rejected = params.clone();
        rejected[field] = value;
        fixture
            .reject_unchanged(
                fixture.request(
                    COMMAND,
                    &format!("subsequence-refuse-{field}-{code}"),
                    rejected,
                ),
                code,
            )
            .await;
    }
    let mut stale = fixture.request(COMMAND, "subsequence-refuse-stale", params.clone());
    stale.project.as_mut().unwrap().expected_revision = Some("1".into());
    fixture.reject_unchanged(stale, "STALE_REVISION").await;
    let request = fixture.request(COMMAND, "subsequence-accepted", params);
    let accepted = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let result = accepted.result.unwrap();
    let retry = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert!(retry.ok, "{:?}", retry.error);
    assert_eq!(retry.receipt_id, accepted.receipt_id);
    assert_eq!(retry.result.unwrap(), result);
    let created = &result["created"];
    let copied_sequence: EntityId = serde_json::from_value(created["sequence_id"].clone()).unwrap();
    assert_ne!(&copied_sequence, sequence);
    assert_eq!(fixture.entity(&copied_sequence).label, "کپی بازه");
    assert_eq!(result["changed_ids"].as_array().unwrap().len(), 6);
    let base = result["base_revision"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert_eq!(result["revision"], (base + 1).to_string());
    let mut group = None;
    let mut copies = Vec::new();
    {
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        for (order, (original, original_track)) in originals
            .iter()
            .zip([first_track, second_track])
            .enumerate()
        {
            let track: EntityId =
                serde_json::from_value(created["tracks"][order]["id"].clone()).unwrap();
            let copied_track = fixture.entity(&track);
            let source_track = fixture.entity(original_track);
            assert_eq!(copied_track.label, source_track.label);
            assert_eq!(copied_track.enabled, source_track.enabled);
            let model: Track = copied_track.payload("track").unwrap();
            assert_eq!(model.sequence_id, copied_sequence);
            assert_eq!(model.order, order as u32);
            assert_eq!(model.clip_count, 1);
            let rows = read
                .intersecting(&copied_sequence, &track, Rational::ZERO, time(1, 1), 2)
                .unwrap();
            let [entity] = rows.as_slice() else {
                panic!("One copied clip")
            };
            let copied: Clip = entity.payload("clip").unwrap();
            assert_eq!(copied.source_id, original.source_id);
            assert_eq!(
                copied.source_range,
                SourceSpan {
                    start: range.start,
                    end: range.end
                }
            );
            assert_eq!(copied.sequence_start, Rational::ZERO);
            assert_eq!(copied.duration, time(1, 2));
            assert_ne!(copied.occurrence_id, original.occurrence_id);
            assert_ne!(copied.link_group_id, original.link_group_id);
            let new_group = copied.link_group_id.unwrap();
            assert_eq!(*group.get_or_insert_with(|| new_group.clone()), new_group);
            assert_eq!(
                asset_labels::read(entity).unwrap(),
                asset_labels::read(&fixture.entity([first, linked][order])).unwrap()
            );
            copies.push(entity.id.clone());
        }
    }
    for (id, raw) in &original_rows {
        assert_eq!(&fixture.raw(id), raw);
    }
    fixture
        .accept(fixture.request("history.undo", "subsequence-undo", json!({})))
        .await;
    {
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        assert!(
            std::iter::once(&copied_sequence)
                .chain(&copies)
                .all(|id| read.raw_entity(id).unwrap().is_none())
        );
    }
    for (id, raw) in original_rows {
        assert_eq!(fixture.raw(id), raw);
    }
    fixture
        .accept(fixture.request("history.redo", "subsequence-redo", json!({})))
        .await;
    assert_eq!(fixture.entity(&copied_sequence).label, "کپی بازه");
}
