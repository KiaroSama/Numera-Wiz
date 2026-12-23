//! Verify the original clip and source survive an atomic edit across track indexes.
use super::*;
use nw_domain::time::Rational;

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let sequence = fixture.accept(fixture.request("sequences.create", "relocation-sequence", json!({
        "name":"Relocation",
        "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
        "tracks":[{"kind":"video","name":"First"},{"kind":"video","name":"Linked"},
                  {"kind":"video","name":"Target"},{"kind":"audio","name":"Sound"}]
    }))).await;
    let sequence_id =
        EntityId::parse(sequence["created"]["sequence_id"].as_str().unwrap()).unwrap();
    let tracks: Vec<EntityId> = sequence["created"]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|track| EntityId::parse(track["id"].as_str().unwrap()).unwrap())
        .collect();
    let mut clips = Vec::new();
    for (number, track) in tracks.iter().take(3).enumerate() {
        let placed = fixture.accept(fixture.request("clips.place", &format!("relocation-place-{number}"), json!({
            "sequence_id":sequence_id,"track_id":track,"source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},
            "source_range":{"start":{"num":"1","den":"4"},"end":{"num":"5","den":"4"}},
            "sequence_start":{"num":"0","den":"1"},"collision":"reject"
        }))).await;
        clips.push(EntityId::parse(placed["created"]["clip_ids"][0].as_str().unwrap()).unwrap());
    }
    fixture
        .accept(fixture.request(
            "clips.link",
            "relocation-link",
            json!({
                "clip_ids":[clips[0],clips[1]],"link_policy":"expand"
            }),
        ))
        .await;

    let planned = |target: &EntityId, delta: i64| {
        json!({
            "clip_ids":[clips[0]],"target_track_id":target,"delta":{"num":delta.to_string(),"den":"1"},
            "collision":"reject","link_policy":"expand"
        })
    };
    fixture
        .reject_unchanged(
            fixture.request("clips.move", "relocation-collision", planned(&tracks[2], 0)),
            "CLIP_COLLISION",
        )
        .await;
    fixture
        .reject_unchanged(
            fixture.request(
                "clips.move",
                "relocation-wrong-kind",
                planned(&tracks[3], 2),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let unrelated: Clip = fixture.entity(&fixture.clips[3]).payload("clip").unwrap();
    fixture
        .reject_unchanged(
            fixture.request(
                "clips.move",
                "relocation-wrong-sequence",
                planned(&unrelated.track_id, 2),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let mut ambiguous = planned(&tracks[2], 2);
    ambiguous["clip_ids"] = json!([clips[0], clips[1]]);
    fixture
        .reject_unchanged(
            fixture.request("clips.move", "relocation-ambiguous", ambiguous),
            "VALIDATION_ERROR",
        )
        .await;
    let stale = fixture.request("clips.move", "relocation-stale", planned(&tracks[2], 2));
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "relocation-lock",
            json!({"track_id":tracks[2],"locked":true}),
        ))
        .await;
    fixture
        .reject_unchanged(
            fixture.request("clips.move", "relocation-locked", planned(&tracks[2], 2)),
            "ENTITY_LOCKED",
        )
        .await;
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "relocation-unlock",
            json!({"track_id":tracks[2],"locked":false}),
        ))
        .await;
    fixture.reject_unchanged(stale, "STALE_REVISION").await;

    let anchors: Vec<_> = clips
        .iter()
        .map(|id| fixture.entity(id).payload::<Clip>("clip").unwrap())
        .collect();
    let identities: Vec<_> = clips
        .iter()
        .chain(tracks.iter())
        .chain(anchors.iter().map(|clip| &clip.source_id))
        .collect();
    let image = || {
        identities
            .iter()
            .map(|id| fixture.raw(id))
            .collect::<Vec<_>>()
    };
    let initial = image();
    let request = fixture.request("clips.move", "relocation-accepted", planned(&tracks[2], 2));
    let first = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(first.ok, "{:?}", first.error);
    let retry = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert!(first.receipt_id.is_some());
    assert_eq!(retry.receipt_id, first.receipt_id);
    assert_eq!(retry.result, first.result);

    let accepted = image();
    let moved_start = Rational::new(2, 1).unwrap();
    for (i, destination) in [&tracks[2], &tracks[1]].into_iter().enumerate() {
        let envelope = fixture.entity(&clips[i]);
        let after: Clip = envelope.payload("clip").unwrap();
        assert_eq!(after.track_id, *destination);
        assert_eq!(envelope.owner_id.as_ref(), Some(destination));
        let owner_references = envelope
            .references
            .iter()
            .filter(|reference| reference.role == "ownership")
            .map(|reference| &reference.target)
            .collect::<Vec<_>>();
        assert_eq!(owner_references, [destination]);
        assert_eq!(after.sequence_start, moved_start);
        assert_eq!(after.source_id, anchors[i].source_id);
        assert_eq!(after.occurrence_id, anchors[i].occurrence_id);
        assert_eq!(after.source_range, anchors[i].source_range);
        assert_eq!(after.duration, anchors[i].duration);
        assert_eq!(after.link_group_id, anchors[i].link_group_id);
    }
    assert_eq!(fixture.raw(&clips[2]), initial[2]);
    for (index, clip_count) in [(0, 0), (1, 1), (2, 2)] {
        assert_eq!(
            fixture
                .entity(&tracks[index])
                .payload::<Track>("track")
                .unwrap()
                .clip_count,
            clip_count
        );
    }
    {
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        let end = Rational::new(3, 1).unwrap();
        assert!(
            read.intersecting(&sequence_id, &tracks[0], Rational::ZERO, end, 8)
                .unwrap()
                .is_empty()
        );
        let indexed = read
            .intersecting(&sequence_id, &tracks[2], moved_start, end, 8)
            .unwrap();
        assert_eq!(indexed.len(), 1);
        assert_eq!(indexed[0].id, clips[0]);
    }
    let sources_start = clips.len() + tracks.len();
    assert_eq!(
        &initial[sources_start..],
        &accepted[sources_start..],
        "Frozen source bindings are unchanged"
    );
    fixture
        .accept(fixture.request("history.undo", "relocation-undo", json!({})))
        .await;
    assert_eq!(image(), initial);
    fixture
        .accept(fixture.request("history.redo", "relocation-redo", json!({})))
        .await;
    assert_eq!(image(), accepted);
    let noop = fixture
        .accept(fixture.request(
            "clips.move",
            "relocation-same-target",
            planned(&tracks[2], 0),
        ))
        .await;
    assert_eq!(noop["no_change"], true);
    assert_eq!(image(), accepted);
}
