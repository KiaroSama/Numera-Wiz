//! Lock and slide cases for explicitly linked clips.
use super::*;

pub(super) async fn clip_locks_change_only_the_linked_lock_flags() {
    let fixture = Fixture::new().await;
    let ids = [&fixture.clips[0], &fixture.clips[2]];
    fixture
        .accept(fixture.request(
            "clips.link",
            "link-clip-lock-fixture",
            json!({"clip_ids":ids,"link_policy":"expand"}),
        ))
        .await;
    let mut extended = fixture.entity(ids[0]);
    let extension = r#"{"exact":900719925474099312345678901,"escaped":"\u0061"}"#;
    extended
        .update(&BTreeMap::from([(
            "opaque",
            serde_json::value::RawValue::from_string(extension.to_owned()).unwrap(),
        )]))
        .unwrap();
    fixture.install_future_envelope(extended);
    let set = |locked| json!({"clip_ids":[ids[0]],"locked":locked,"link_policy":"expand"});
    let member: Clip = fixture.entity(ids[1]).payload("clip").unwrap();
    let track_lock = |locked| json!({"track_id":member.track_id,"locked":locked});
    fixture
        .accept(fixture.request("tracks.set_locked", "clip-parent-lock", track_lock(true)))
        .await;
    fixture
        .reject_unchanged(
            fixture.request("clips.set_locked", "locked-parent-clip-lock", set(true)),
            "ENTITY_LOCKED",
        )
        .await;
    fixture
        .accept(fixture.request("tracks.set_locked", "clip-parent-unlock", track_lock(false)))
        .await;
    let sequence = fixture.entity(&member.sequence_id);
    let mut locked_sequence = sequence.clone();
    locked_sequence.update(&json!({"locked":true})).unwrap();
    fixture.install_future_envelope(locked_sequence);
    fixture
        .reject_unchanged(
            fixture.request("clips.set_locked", "locked-sequence-clip-noop", set(false)),
            "ENTITY_LOCKED",
        )
        .await;
    fixture.install_future_envelope(sequence);
    let before = ids.map(|id| fixture.raw(id));
    let request = fixture.request("clips.set_locked", "lock-linked-clips", set(true));
    let accepted = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert_eq!(accepted.receipt_id, replay.receipt_id);
    assert_eq!(accepted.result, replay.result);
    assert_eq!(
        accepted.result.unwrap()["changed_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    for id in ids {
        assert!(fixture.entity(id).payload::<Clip>("clip").unwrap().locked);
    }
    assert!(fixture.entity(ids[0]).payload_json.contains(extension));
    let locked = ids.map(|id| fixture.raw(id));
    let unchanged = fixture
        .accept(fixture.request("clips.set_locked", "repeat-clip-lock", set(true)))
        .await;
    assert_eq!(unchanged["no_change"], true);
    assert_eq!(ids.map(|id| fixture.raw(id)), locked);
    fixture
        .reject_unchanged(
            fixture.move_request(2, 1, "move-locked-clip"),
            "ENTITY_LOCKED",
        )
        .await;

    {
        let mut forged = fixture.entity(ids[0]);
        forged.update(&json!({"locked":false})).unwrap();
        forged.label = "Changed along with the lock".into();
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        let patch = ProjectPatch {
            changes: vec![EntityChange {
                id: ids[0].clone(),
                before: Some(locked[0].clone()),
                after: Some(forged.bytes().unwrap()),
            }],
        };
        assert_eq!(
            check_compatibility(&read, &patch).unwrap_err().code,
            "ENTITY_LOCKED"
        );
    }
    fixture
        .accept(fixture.request("history.undo", "undo-clip-locks", json!({})))
        .await;
    assert_eq!(ids.map(|id| fixture.raw(id)), before);
    fixture
        .accept(fixture.request("history.redo", "redo-clip-locks", json!({})))
        .await;
    assert_eq!(ids.map(|id| fixture.raw(id)), locked);
    fixture
        .accept(fixture.request("clips.set_locked", "unlock-linked-clips", set(false)))
        .await;
    assert_eq!(ids.map(|id| fixture.raw(id)), before);

    let mut legacy = fixture.entity(ids[0]);
    let mut fields: BTreeMap<String, Box<serde_json::value::RawValue>> =
        serde_json::from_str(&legacy.payload_json).unwrap();
    fields.remove("locked");
    legacy.payload_json = serde_json::to_string(&fields).unwrap();
    legacy.payload_sha256 = domain::hash(legacy.payload_json.as_bytes());
    let mut companion = fixture.entity(ids[1]);
    companion.update(&json!({"locked":true})).unwrap();
    fixture.install_envelopes(vec![legacy, companion]);
    let mixed = ids.map(|id| fixture.raw(id));
    let result = fixture
        .accept(fixture.request("clips.set_locked", "complete-mixed-clip-lock", set(true)))
        .await;
    assert_eq!(result["changed_ids"], json!([ids[0]]));
    assert_eq!(fixture.raw(ids[1]), mixed[1]);
    fixture
        .accept(fixture.request("history.undo", "undo-mixed-clip-lock", json!({})))
        .await;
    assert_eq!(ids.map(|id| fixture.raw(id)), mixed);
}

pub(super) async fn slide_moves_linked_clips_between_fixed_outer_edges() {
    let fixture = Fixture::new().await;
    let mut sides: [Vec<EntityId>; 3] = Default::default();
    for track_seed in [&fixture.clips[0], &fixture.clips[2]] {
        let track: Clip = fixture.entity(track_seed).payload("clip").unwrap();
        for (side, clips) in sides.iter_mut().enumerate() {
            let placed = fixture
                .accept(fixture.request(
                    "clips.place",
                    &format!("slide-place-{}-{side}", track.track_id),
                    json!({
                        "sequence_id":track.sequence_id,"track_id":track.track_id,
                        "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},
                        "source_range":{"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}},
                        "sequence_start":{"num":(6 + side).to_string(),"den":"1"},"collision":"reject"
                    }),
                ))
                .await;
            clips.push(
                EntityId::parse(
                    placed["created"]["clip_ids"][0]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                )
                .unwrap(),
            );
        }
    }
    let slide = |num: &str, den: &str| {
        json!({
            "left_id":sides[0][0],"clip_id":sides[1][0],"right_id":sides[2][0],
            "delta":{"num":num,"den":den},"link_policy":"expand"
        })
    };
    let mut gap = slide("1", "4");
    gap["left_id"] = json!(fixture.clips[1]);
    fixture
        .reject_unchanged(
            fixture.request("clips.slide", "slide-gap", gap),
            "SLIDE_BOUNDARIES_REQUIRED",
        )
        .await;
    for (side, clips) in sides.iter().enumerate() {
        fixture
            .accept(fixture.request(
                "clips.link",
                &format!("slide-link-{side}"),
                json!({"clip_ids":clips,"link_policy":"expand"}),
            ))
            .await;
        if side == 0 {
            fixture
                .reject_unchanged(
                    fixture.request("clips.slide", "slide-partial-link", slide("1", "4")),
                    "SLIDE_BOUNDARIES_REQUIRED",
                )
                .await;
        }
    }
    for (key, delta, code) in [
        ("slide-off-grid", slide("1", "8"), "OFF_GRID"),
        ("slide-empty-neighbor", slide("1", "1"), "VALIDATION_ERROR"),
    ] {
        fixture
            .reject_unchanged(fixture.request("clips.slide", key, delta), code)
            .await;
    }
    let paired: Clip = fixture.entity(&sides[1][1]).payload("clip").unwrap();
    for (key, locked) in [("slide-lock-track", true), ("slide-unlock-track", false)] {
        fixture
            .accept(fixture.request(
                "tracks.set_locked",
                key,
                json!({"track_id":paired.track_id,"locked":locked}),
            ))
            .await;
        if locked {
            fixture
                .reject_unchanged(
                    fixture.request("clips.slide", "slide-locked-track", slide("1", "4")),
                    "ENTITY_LOCKED",
                )
                .await;
        }
    }
    let before: Vec<_> = sides.iter().flatten().map(|id| fixture.raw(id)).collect();
    let unchanged = fixture
        .accept(fixture.request("clips.slide", "slide-zero", slide("0", "1")))
        .await;
    assert_eq!(unchanged["no_change"], true);
    assert_eq!(
        before,
        sides
            .iter()
            .flatten()
            .map(|id| fixture.raw(id))
            .collect::<Vec<_>>()
    );

    let request = fixture.request("clips.slide", "slide-linked-right", slide("1", "4"));
    let accepted = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert_eq!(accepted.receipt_id, replay.receipt_id);
    assert_eq!(accepted.result, replay.result);
    assert_eq!(
        accepted.result.unwrap()["changed_ids"]
            .as_array()
            .unwrap()
            .len(),
        6
    );

    let quarter_ticks = |ticks| nw_domain::time::Rational::new(ticks, 4).unwrap();
    for ((side, id), raw) in sides
        .iter()
        .enumerate()
        .flat_map(|(side, clips)| clips.iter().map(move |id| (side, id)))
        .zip(&before)
    {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let current: Clip = fixture.entity(id).payload("clip").unwrap();
        let (start, end, source_in, source_out) =
            [(24, 29, 4, 9), (29, 33, 4, 8), (33, 36, 5, 8)][side];
        assert_eq!(current.sequence_start, quarter_ticks(start));
        assert_eq!(current.end().unwrap(), quarter_ticks(end));
        assert_eq!(current.source_range.start, quarter_ticks(source_in));
        assert_eq!(current.source_range.end, quarter_ticks(source_out));
        assert_eq!(current.source_id, original.source_id);
        assert_eq!(current.occurrence_id, original.occurrence_id);
        assert_eq!(current.link_group_id, original.link_group_id);
    }
    let after: Vec<_> = sides.iter().flatten().map(|id| fixture.raw(id)).collect();
    for (command, key, expected) in [
        ("history.undo", "slide-undo", &before),
        ("history.redo", "slide-redo", &after),
    ] {
        fixture
            .accept(fixture.request(command, key, json!({})))
            .await;
        for (id, raw) in sides.iter().flatten().zip(expected) {
            assert_eq!(fixture.raw(id), *raw);
        }
    }
    fixture
        .accept(fixture.request("clips.slide", "slide-linked-left", slide("-1", "4")))
        .await;
    for (id, raw) in sides.iter().flatten().zip(before) {
        let original: EntityEnvelope = serde_json::from_str(&raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let current: Clip = fixture.entity(id).payload("clip").unwrap();
        assert_eq!(current.sequence_start, original.sequence_start);
        assert_eq!(current.duration, original.duration);
        assert_eq!(current.source_range, original.source_range);
    }
}
