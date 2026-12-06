//! Freeze audio gain as a held owner edit with reversible raw images.
use super::*;
use nw_domain::{projects::clip_gain::COMMAND, time::Rational};

fn time(num: i64, den: i64) -> Rational {
    Rational::new(num, den).unwrap()
}

fn id(value: &Value) -> EntityId {
    EntityId::parse(value.as_str().unwrap()).unwrap()
}

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let sequence = fixture
        .accept(fixture.request("sequences.create", "clip-gain-sequence", json!({
            "name":"Clip gain fixture",
            "settings":{"width":64,"height":48,"frame_rate":time(4,1),"sample_rate":48000,"audio_layout":"stereo"},
            "tracks":[{"kind":"video","name":"Picture"},{"kind":"audio","name":"Sound"}]
        })))
        .await;
    let sequence_id = id(&sequence["created"]["sequence_id"]);
    let tracks = &sequence["created"]["tracks"];
    let picture_track = id(&tracks[0]["id"]);
    let audio_track = id(&tracks[1]["id"]);
    let (asset, _) = source_patch::registered_asset(&fixture);
    let patch = |track: &EntityId, stream| {
        json!({"track_id":track,"stream_index":stream,
            "source_range":{"start":time(0,1),"end":time(1,1)},"offset":time(0,1)})
    };
    let linked = fixture
        .accept(fixture.request(
            "clips.place_patched",
            "clip-gain-linked",
            json!({
                "sequence_id":sequence_id,"asset_id":asset,"sequence_start":time(0,1),
                "patches":[patch(&picture_track, 2),patch(&audio_track, 5)],"collision":"reject"
            }),
        ))
        .await;
    let extra = fixture
        .accept(fixture.request(
            "clips.place_patched",
            "clip-gain-extra",
            json!({
                "sequence_id":sequence_id,"asset_id":asset,"sequence_start":time(2,1),
                "patches":[patch(&audio_track, 5)],"collision":"reject"
            }),
        ))
        .await;
    let linked_ids = linked["created"]["clip_ids"].as_array().unwrap();
    let mut linked = linked_ids.iter().map(id).collect::<Vec<_>>();
    linked.sort_by_key(|clip| fixture.entity(clip).owner_id != Some(audio_track.clone()));
    let [first, picture] = linked.as_slice() else {
        panic!("A linked audio and picture clip must be present");
    };
    let second = id(&extra["created"]["clip_ids"][0]);
    let original_audio = fixture.raw(first);
    let original_second = fixture.raw(&second);
    let original_picture = fixture.raw(picture);
    let payload_before = fixture.entity(first).payload_json;
    let adjust = |key: &str, clips: &[&EntityId], mode: &str, gain: i16| {
        fixture.request(
            COMMAND,
            key,
            json!({
                "clip_ids":clips,"mode":mode,"value_centidb":gain
            }),
        )
    };
    let stale = adjust("gain-stale", &[first], "set", -1200);
    let initial = fixture
        .accept(adjust("gain-max", &[first], "set", 2400))
        .await;
    assert_eq!(initial["changed_ids"], json!([first]));
    fixture.reject_unchanged(stale, "STALE_REVISION").await;
    fixture
        .reject_unchanged(
            adjust("gain-duplicate", &[first, first], "set", 0),
            "VALIDATION_ERROR",
        )
        .await;
    fixture
        .reject_unchanged(
            adjust("gain-picture", &[&second, picture], "set", 100),
            "VALIDATION_ERROR",
        )
        .await;
    fixture
        .reject_unchanged(
            adjust("gain-overflow", &[&second, first], "adjust", 100),
            "VALIDATION_ERROR",
        )
        .await;
    assert_eq!(fixture.raw(&second), original_second);
    assert_eq!(fixture.raw(picture), original_picture);
    assert_eq!(fixture.entity(first).clip_gain_centidb().unwrap(), 2400);

    let mut old_profile = Request::query(
        "access.profiles.put",
        json!({
            "name":"clip-gain-old-grant","expected_revision":null,"enabled":true,"mode":"operate",
            "owned_object_access":false,"allowed_command_ids":["mixer.set_track_gain"],
            "object_grants":[{"kind":"project","id":fixture.project,"actions":["read","edit"]}],
            "read_roots":[],"write_roots":[],
        }),
    );
    old_profile.replay_scope = Some(fixture.scope.clone());
    old_profile.idempotency_key = Some("gain-profile".into());
    fixture.accept(old_profile).await;
    let restricted = fixture
        .service
        .profile_context("clip-gain-old-grant")
        .unwrap();
    let mut blocked = adjust("gain-outside-grant", &[first], "set", -100);
    blocked.replay_scope = Some(
        fixture
            .service
            .store
            .issue_scope_with_clock(&restricted.principal, || fixture.service.clock.now())
            .unwrap(),
    );
    let blocked = fixture.service.dispatch(restricted, blocked).await;
    assert_eq!(blocked.error.unwrap().code, "PERMISSION_DENIED");
    assert!(blocked.receipt_id.is_none() && blocked.result.is_none());
    assert_eq!(fixture.entity(first).clip_gain_centidb().unwrap(), 2400);

    let edit = adjust("gain-batch", &[first, &second], "adjust", -1200);
    let applied = fixture
        .service
        .dispatch(fixture.context.clone(), edit.clone())
        .await;
    assert!(applied.ok, "{:?}", applied.error);
    assert!(applied.receipt_id.is_some());
    assert_eq!(
        applied.result.as_ref().unwrap()["changed_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let history = fixture.history_hash();
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), edit)
        .await;
    assert_eq!(applied.receipt_id, replay.receipt_id);
    assert_eq!(applied.result, replay.result);
    assert_eq!(fixture.history_hash(), history);
    assert_eq!(fixture.entity(first).clip_gain_centidb().unwrap(), 1200);
    assert_eq!(fixture.entity(&second).clip_gain_centidb().unwrap(), -1200);
    assert_eq!(fixture.entity(first).payload_json, payload_before);
    assert_eq!(fixture.raw(picture), original_picture);

    let gained_first = fixture.raw(first);
    let gained_second = fixture.raw(&second);
    fixture
        .accept(fixture.request("history.undo", "gain-undo", json!({})))
        .await;
    assert_eq!(fixture.raw(&second), original_second);
    assert_eq!(fixture.entity(first).clip_gain_centidb().unwrap(), 2400);
    fixture
        .accept(fixture.request("history.redo", "gain-redo", json!({})))
        .await;
    assert_eq!(fixture.raw(first), gained_first);
    assert_eq!(fixture.raw(&second), gained_second);

    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "gain-lock",
            json!({
                "track_id":audio_track,"locked":true
            }),
        ))
        .await;
    fixture
        .reject_unchanged(
            adjust("gain-locked-unity-step", &[first], "adjust", 0),
            "ENTITY_LOCKED",
        )
        .await;
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "gain-unlock",
            json!({
                "track_id":audio_track,"locked":false
            }),
        ))
        .await;
    let unchanged = fixture
        .accept(adjust("gain-same", &[first], "set", 1200))
        .await;
    assert_eq!(unchanged["no_change"], true);
    fixture
        .accept(adjust("gain-unity", &[first, &second], "set", 0))
        .await;
    assert_eq!(fixture.raw(first), original_audio);
    assert_eq!(fixture.raw(&second), original_second);
    assert_eq!(fixture.raw(picture), original_picture);

    fixture
        .accept(adjust("gain-before-split", &[first], "set", -9600))
        .await;
    fixture
        .accept(adjust("gain-full-adjustment", &[first], "adjust", 12000))
        .await;
    let before_split = fixture.raw(first);
    let split = fixture
        .accept(fixture.request(
            "clips.split",
            "gain-split",
            json!({
                "clip_id":first,"at_sequence":time(1,2),"link_policy":"expand"
            }),
        ))
        .await;
    let right = split["created"]["clip_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(id)
        .find(|clip| fixture.entity(clip).owner_id == Some(audio_track.clone()))
        .unwrap();
    assert_eq!(fixture.entity(&right).clip_gain_centidb().unwrap(), 2400);
    fixture
        .accept(adjust("gain-right-only", &[&right], "set", 0))
        .await;
    fixture
        .reject_unchanged(
            fixture.request(
                "clips.join_through_edit",
                "gain-join-different",
                json!({
                    "left_id":first,"right_id":right
                }),
            ),
            "THROUGH_EDIT_REQUIRED",
        )
        .await;
    fixture
        .accept(adjust("gain-right-match", &[&right], "set", 2400))
        .await;
    let split_rows = [fixture.raw(first), fixture.raw(&right)];
    let joined = fixture
        .accept(fixture.request(
            "clips.join_through_edit",
            "gain-join-equal",
            json!({"left_id":first,"right_id":right}),
        ))
        .await;
    assert_eq!(joined["created"], json!({}));
    assert_eq!(fixture.raw(first), before_split);
    fixture
        .accept(fixture.request("history.undo", "gain-join-undo", json!({})))
        .await;
    assert_eq!([fixture.raw(first), fixture.raw(&right)], split_rows);
}
