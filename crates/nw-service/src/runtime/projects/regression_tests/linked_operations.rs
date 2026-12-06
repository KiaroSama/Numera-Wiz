//! Existing grouped timeline edit and history regressions.
#[path = "linked_operations/clip_neighbors.rs"]
mod clip_neighbors;
#[path = "linked_operations/track_projection.rs"]
mod track_projection;

use super::{
    clip_history::{clip_effects_preserve_history, dip_to_black_keeps_both_clips_atomic},
    linked_geometry::{
        clip_locks_change_only_the_linked_lock_flags,
        slide_moves_linked_clips_between_fixed_outer_edges,
    },
    *,
};

pub(super) async fn linked_edits() {
    let mut conformance = crate::project_schema_batch(
        5,
        &[
            1, 2, 3, 4, 5, 6, 7, 20, 21, 22, 23, 24, 30, 31, 32, 33, 34, 35, 36, 40, 41, 42, 43,
            44, 45, 46,
        ],
    );
    clip_effects_preserve_history(&mut conformance).await;
    dip_to_black_keeps_both_clips_atomic().await;
    clip_rename::exercise().await;
    relocate::cases().await;
    source_patch::cases().await;
    clipboard::cases().await;
    project_notes::survive_other_edits().await;
    relink::cases().await;
    package_plan::direct_collection_observes_one_revision_without_disclosing_source_paths().await;
    shortcut_map::cases().await;
    asset_presets::cases().await;
    viewport_session::cases().await;

    let fixture = Fixture::new().await;
    let group = EntityId::parse(Uuid::new_v4().to_string()).unwrap();
    let mut first = fixture.entity(&fixture.clips[0]);
    let mut second = fixture.entity(&fixture.clips[2]);
    for entity in [&mut first, &mut second] {
        let mut clip: Clip = entity.payload("clip").unwrap();
        clip.link_group_id = Some(group.clone());
        entity.update(&clip).unwrap();
    }
    // A one-way edge exercises incoming expansion when selecting its target.
    first.references.push(EntityReference {
        role: "link".into(),
        target: second.id.clone(),
    });
    fixture.install_envelopes(vec![first, second]);
    let mut locked = fixture.entity(&fixture.clips[0]);
    let mut clip: Clip = locked.payload("clip").unwrap();
    clip.locked = true;
    locked.update(&clip).unwrap();
    fixture.install_future_envelope(locked.clone());
    fixture
        .reject_unchanged(fixture.move_request(2, 1, "linked-locked"), "ENTITY_LOCKED")
        .await;
    fixture
        .reject_unchanged(
            fixture.move_request(2, 0, "linked-locked-zero"),
            "ENTITY_LOCKED",
        )
        .await;
    clip.locked = false;
    locked.update(&clip).unwrap();
    fixture.install_future_envelope(locked);
    fixture.reject_unchanged(fixture.request("clips.split","linked-off-grid",json!({"clip_id":fixture.clips[2],"at_sequence":{"num":"1","den":"3"},"link_policy":"expand"})),"OFF_GRID").await;
    let boundary=fixture.accept_observed(&mut conformance,1,fixture.request("clips.split","linked-boundary",json!({"clip_id":fixture.clips[2],"at_sequence":{"num":"0","den":"1"},"link_policy":"expand"}))).await;
    assert_eq!(boundary["no_change"], true);
    let moved = fixture
        .accept_observed(
            &mut conformance,
            2,
            fixture.move_request(2, 1, "linked-incoming-move"),
        )
        .await;
    assert_eq!(moved["changed_ids"].as_array().unwrap().len(), 2);
    for id in [&fixture.clips[0], &fixture.clips[2]] {
        assert_eq!(
            fixture
                .entity(id)
                .payload::<Clip>("clip")
                .unwrap()
                .sequence_start,
            nw_domain::time::Rational::new(1, 4).unwrap()
        );
    }
    let split=fixture.accept_observed(&mut conformance,3,fixture.request("clips.split","linked-split",json!({"clip_id":fixture.clips[2],"at_sequence":{"num":"3","den":"4"},"link_policy":"expand"}))).await;
    let right_ids = split["created"]["clip_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| EntityId::parse(id.as_str().unwrap()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(right_ids.len(), 2);
    let right_entities = right_ids
        .iter()
        .map(|id| fixture.entity(id))
        .collect::<Vec<_>>();
    let right_group = right_entities[0]
        .payload::<Clip>("clip")
        .unwrap()
        .link_group_id
        .unwrap();
    assert_ne!(right_group, group);
    let left_ids = [&fixture.clips[0], &fixture.clips[2]];
    let mut right_by_left = [None, None];
    for right in &right_entities {
        let right_clip: Clip = right.payload("clip").unwrap();
        assert_eq!(right_clip.link_group_id.as_ref(), Some(&right_group));
        let left_slot = left_ids
            .into_iter()
            .position(|id| {
                fixture
                    .entity(id)
                    .payload::<Clip>("clip")
                    .unwrap()
                    .source_id
                    == right_clip.source_id
            })
            .unwrap();
        assert!(right_by_left[left_slot].replace(right).is_none());
        let left: Clip = fixture.entity(left_ids[left_slot]).payload("clip").unwrap();
        assert_eq!(left.link_group_id.as_ref(), Some(&group));
        assert_eq!(left.source_range.start, nw_domain::time::Rational::ZERO);
        assert_eq!(left.source_range.end, right_clip.source_range.start);
        assert_eq!(
            right_clip.source_range.end,
            nw_domain::time::Rational::new(1, 1).unwrap()
        );
        assert_eq!(left.end().unwrap(), right_clip.sequence_start);
        assert_ne!(left.occurrence_id, right_clip.occurrence_id);
    }
    let [right_source, right_target] = right_by_left.map(Option::unwrap);
    let targets: Vec<_> = right_source
        .references
        .iter()
        .filter(|reference| reference.role == "link")
        .map(|reference| &reference.target)
        .collect();
    assert_eq!(targets, [&right_target.id]);
    assert!(
        !right_target
            .references
            .iter()
            .any(|reference| reference.role == "link")
    );
    // Remove explicit right edges after proving their remapping: the following
    // move/lift must now expand the shared group index on its own.
    let unchanged_id = right_target.id.clone();
    let unchanged_bytes = fixture.raw(&unchanged_id);
    let mut grouped_source = (*right_source).clone();
    grouped_source
        .references
        .retain(|reference| reference.role != "link");
    fixture.install_envelopes(vec![grouped_source]);
    assert_eq!(fixture.raw(&unchanged_id), unchanged_bytes);
    for id in &right_ids {
        let entity = fixture.entity(id);
        assert!(
            !entity
                .references
                .iter()
                .any(|reference| reference.role == "link")
        );
        assert_eq!(
            entity
                .payload::<Clip>("clip")
                .unwrap()
                .link_group_id
                .as_ref(),
            Some(&right_group)
        );
    }
    let left_bytes = [
        fixture.raw(&fixture.clips[0]),
        fixture.raw(&fixture.clips[2]),
    ];
    let moved=fixture.accept_observed(&mut conformance,4,fixture.request("clips.move","right-group-move",json!({"clip_ids":[right_ids[0]],"delta":{"num":"1","den":"4"},"collision":"reject","link_policy":"expand"}))).await;
    let mut changed: Vec<EntityId> = serde_json::from_value(moved["changed_ids"].clone()).unwrap();
    changed.sort_unstable();
    let mut expected = right_ids.clone();
    expected.sort_unstable();
    assert_eq!(changed, expected);
    for id in &right_ids {
        let clip: Clip = fixture.entity(id).payload("clip").unwrap();
        assert_eq!(
            clip.sequence_start,
            nw_domain::time::Rational::new(1, 1).unwrap()
        );
    }
    assert_eq!(
        [
            fixture.raw(&fixture.clips[0]),
            fixture.raw(&fixture.clips[2])
        ],
        left_bytes
    );
    let right_before = right_ids
        .iter()
        .map(|id| fixture.raw(id))
        .collect::<Vec<_>>();
    fixture
        .accept_observed(
            &mut conformance,
            5,
            fixture.request(
                "clips.remove",
                "right-group-lift",
                json!({"clip_ids":[right_ids[0]],"mode":"lift","link_policy":"expand"}),
            ),
        )
        .await;
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    for id in &right_ids {
        assert!(read.raw_entity(id).unwrap().is_none());
    }
    for id in &fixture.sources {
        assert!(read.raw_entity(id).unwrap().is_some());
    }
    drop(read);
    fixture
        .accept_observed(
            &mut conformance,
            6,
            fixture.request("history.undo", "right-group-restore", json!({})),
        )
        .await;
    for (id, before) in right_ids.iter().zip(right_before) {
        assert_eq!(fixture.raw(id), before);
    }

    let different = Fixture::new().await;
    let mut first = different.entity(&different.clips[0]);
    let mut second = different.entity(&different.clips[2]);
    first.references.push(EntityReference {
        role: "link".into(),
        target: second.id.clone(),
    });
    let mut shorter: Clip = second.payload("clip").unwrap();
    shorter.duration = nw_domain::time::Rational::new(1, 2).unwrap();
    shorter.source_range.end = shorter.duration;
    second.update(&shorter).unwrap();
    different.install_envelopes(vec![first, second]);
    let incoming = different
        .accept_observed(
            &mut conformance,
            7,
            different.move_request(2, 1, "incoming-edge-without-group"),
        )
        .await;
    let mut changed: [EntityId; 2] =
        serde_json::from_value(incoming["changed_ids"].clone()).unwrap();
    let mut expected = [different.clips[0].clone(), different.clips[2].clone()];
    changed.sort_unstable();
    expected.sort_unstable();
    assert_eq!(changed, expected);
    different.reject_unchanged(different.request("clips.split","linked-non-interior",json!({"clip_id":different.clips[0],"at_sequence":{"num":"1","den":"1"},"link_policy":"expand"})),"VALIDATION_ERROR").await;
    let input = |head, tail| json!({"clip_ids":[right_ids[0]],"head":head,"tail":tail,"link_policy":"expand"});
    let quarter = nw_domain::time::Rational::new(1, 4).unwrap();
    let zero = nw_domain::time::Rational::ZERO;
    let mut unrelated = fixture.entity(&fixture.sources[0]);
    assert_ne!(unrelated.kind, "clip");
    unrelated.references.push(EntityReference {
        role: "semantic_input".into(),
        target: right_group,
    });
    fixture.install_future_envelope(unrelated);
    fixture
        .reject_unchanged(
            fixture.request(
                "clips.trim",
                "consumes-linked-clips",
                input(quarter, quarter),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let before: Vec<_> = right_ids.iter().map(|id| fixture.raw(id)).collect();
    let trimmed = fixture
        .accept(fixture.request("clips.trim", "trim-linked-head", input(quarter, zero)))
        .await;
    assert_eq!(trimmed["changed_ids"].as_array().unwrap().len(), 2);
    for (id, raw) in right_ids.iter().zip(&before) {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let actual: Clip = fixture.entity(id).payload("clip").unwrap();
        assert_eq!(
            actual.sequence_start,
            original.sequence_start.checked_add(quarter).unwrap()
        );
        assert_eq!(
            actual.source_range.start,
            original.source_range.start.checked_add(quarter).unwrap()
        );
        assert_eq!(actual.source_range.end, original.source_range.end);
        assert_eq!(actual.duration, quarter);
        assert_eq!(actual.occurrence_id, original.occurrence_id);
        assert_eq!(actual.link_group_id, original.link_group_id);
    }
    let noop = fixture
        .accept(fixture.request("clips.trim", "trim-no-change", input(zero, zero)))
        .await;
    assert_eq!(noop["no_change"], true);
    fixture
        .accept(fixture.request("history.undo", "trim-linked-undo", json!({})))
        .await;
    for (id, raw) in right_ids.iter().zip(before) {
        assert_eq!(fixture.raw(id), raw);
    }
    let before_slip: Vec<_> = right_ids.iter().map(|id| fixture.raw(id)).collect();
    let slip = |num: &str, den: &str| {
        json!({
            "clip_ids":[right_ids[0]],"delta":{"num":num,"den":den},"link_policy":"expand"
        })
    };
    for (key, offset, error) in [
        ("slip-before-source", slip("-1", "1"), "VALIDATION_ERROR"),
        ("slip-off-grid", slip("1", "8"), "OFF_GRID"),
    ] {
        fixture
            .reject_unchanged(fixture.request("clips.slip", key, offset), error)
            .await;
    }
    let slipped = fixture
        .accept(fixture.request("clips.slip", "slip-linked-back", slip("-1", "4")))
        .await;
    assert_eq!(slipped["changed_ids"].as_array().unwrap().len(), 2);
    for (id, raw) in right_ids.iter().zip(&before_slip) {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let current: Clip = fixture.entity(id).payload("clip").unwrap();
        assert_eq!(current.source_range.start, quarter);
        assert_eq!(
            current.source_range.end,
            nw_domain::time::Rational::new(3, 4).unwrap()
        );
        assert_eq!(current.sequence_start, original.sequence_start);
        assert_eq!(current.duration, original.duration);
        assert_eq!(current.occurrence_id, original.occurrence_id);
        assert_eq!(current.link_group_id, original.link_group_id);
    }
    let no_slip = fixture
        .accept(fixture.request("clips.slip", "slip-zero", slip("0", "1")))
        .await;
    assert_eq!(no_slip["no_change"], true);
    fixture
        .accept(fixture.request("history.undo", "slip-undo", json!({})))
        .await;
    for (id, raw) in right_ids.iter().zip(before_slip) {
        assert_eq!(fixture.raw(id), raw);
    }
    let through = Fixture::new().await;
    through
        .accept(through.request(
            "clips.link",
            "link-through-edit",
            json!({
                "clip_ids":[through.clips[0],through.clips[2]],"link_policy":"expand"
            }),
        ))
        .await;
    let first_ids = [&through.clips[0], &through.clips[2]];
    let before_split: Vec<_> = first_ids.iter().map(|id| through.entity(id)).collect();
    let split = through.accept(through.request("clips.split", "split-through-edit", json!({
        "clip_id":through.clips[0],"at_sequence":{"num":"1","den":"2"},"link_policy":"expand"
    }))).await;
    let right_ids: Vec<_> = split["created"]["clip_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| EntityId::parse(id.as_str().unwrap().to_owned()).unwrap())
        .collect();
    let left_clip: Clip = before_split[0].payload("clip").unwrap();
    let right = right_ids
        .iter()
        .find(|id| {
            through.entity(id).payload::<Clip>("clip").unwrap().track_id == left_clip.track_id
        })
        .unwrap();
    let query = through.through_edit_query(&left_clip);
    let candidate = json!([{
        "left_id":through.clips[0],"right_id":right,"boundary":{"num":"1","den":"2"}
    }]);
    assert_eq!(through.list_through_edits(query.clone()).await, candidate);
    let mut before_cut = query.clone();
    before_cut.params["range"] = json!({"start":{"num":"0","den":"1"},"end":{"num":"1","den":"2"}});
    assert_eq!(through.list_through_edits(before_cut).await, json!([]));
    clip_neighbors::verify(&through, &through.clips[0], right).await;

    let linked_clip = through
        .entity(first_ids[1])
        .payload::<Clip>("clip")
        .unwrap();
    through
        .accept(through.request(
            "tracks.set_locked",
            "lock-through-linked-track",
            json!({"track_id":linked_clip.track_id,"locked":true}),
        ))
        .await;
    let stale = through
        .service
        .dispatch(through.context.clone(), query)
        .await;
    assert_eq!(stale.error.unwrap().code, "STALE_REVISION");
    assert_eq!(
        through
            .list_through_edits(through.through_edit_query(&left_clip))
            .await,
        json!([])
    );
    through
        .accept(through.request("history.undo", "unlock-through-linked-track", json!({})))
        .await;
    assert_eq!(
        through
            .list_through_edits(through.through_edit_query(&left_clip))
            .await,
        candidate
    );
    through
        .reject_unchanged(
            through.request(
                "clips.join_through_edit",
                "refuse-different-source",
                json!({
                    "left_id":through.clips[0],"right_id":through.clips[1]
                }),
            ),
            "THROUGH_EDIT_REQUIRED",
        )
        .await;
    let split_images: Vec<_> = first_ids
        .into_iter()
        .chain(right_ids.iter())
        .map(|id| (id.clone(), through.raw(id)))
        .collect();
    let roll = |num: &str, den: &str| {
        json!({
            "left_id":first_ids[0],"right_id":right,"delta":{"num":num,"den":den},"link_policy":"expand"
        })
    };
    through
        .reject_unchanged(
            through.request("clips.roll", "roll-off-grid", roll("1", "8")),
            "OFF_GRID",
        )
        .await;
    let unchanged = through
        .accept(through.request("clips.roll", "roll-zero", roll("0", "1")))
        .await;
    assert_eq!(unchanged["no_change"], true);
    let rolled = through
        .accept(through.request("clips.roll", "roll-linked-cut", roll("1", "4")))
        .await;
    assert_eq!(rolled["changed_ids"].as_array().unwrap().len(), 4);
    let cut = nw_domain::time::Rational::new(3, 4).unwrap();
    for (id, raw) in &split_images {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let current: Clip = through.entity(id).payload("clip").unwrap();
        assert_eq!(current.source_id, original.source_id);
        assert_eq!(current.occurrence_id, original.occurrence_id);
        assert_eq!(current.link_group_id, original.link_group_id);
        if first_ids.contains(&id) {
            assert_eq!(current.sequence_start, original.sequence_start);
            assert_eq!(current.end().unwrap(), cut);
            assert_eq!(current.source_range.end, cut);
        } else {
            assert_eq!(current.sequence_start, cut);
            assert_eq!(current.end().unwrap(), original.end().unwrap());
            assert_eq!(current.source_range.start, cut);
        }
    }
    through
        .accept(through.request("history.undo", "undo-linked-roll", json!({})))
        .await;
    for (id, raw) in &split_images {
        assert_eq!(through.raw(id), *raw);
    }
    let joined = through
        .accept(through.request(
            "clips.join_through_edit",
            "join-original-halves",
            json!({
                "left_id":through.clips[0],"right_id":right
            }),
        ))
        .await;
    assert_eq!(joined["changed_ids"].as_array().unwrap().len(), 6);
    for original in before_split {
        let before: Clip = original.payload("clip").unwrap();
        let after: Clip = through.entity(&original.id).payload("clip").unwrap();
        assert_eq!(after.source_range, before.source_range);
        assert_eq!(after.sequence_start, before.sequence_start);
        assert_eq!(after.duration, before.duration);
        assert_eq!(after.occurrence_id, before.occurrence_id);
        assert_eq!(after.link_group_id, before.link_group_id);
    }
    {
        let read = through
            .service
            .store
            .project_read(through.project.as_str())
            .unwrap();
        assert!(
            right_ids
                .iter()
                .all(|id| read.raw_entity(id).unwrap().is_none())
        );
    }
    through
        .accept(through.request("history.undo", "restore-through-split", json!({})))
        .await;
    for (id, raw) in split_images {
        assert_eq!(through.raw(&id), raw);
    }
    let gap_fixture = Fixture::new().await;
    let left: Clip = gap_fixture
        .entity(&gap_fixture.clips[1])
        .payload("clip")
        .unwrap();
    let right: Clip = gap_fixture
        .entity(&gap_fixture.clips[2])
        .payload("clip")
        .unwrap();
    gap_fixture
        .accept(gap_fixture.move_request(2, 16, "move-gap-linked-tail"))
        .await;
    gap_fixture
        .accept(gap_fixture.request(
            "clips.link",
            "link-gap-tail",
            json!({
                "clip_ids":[gap_fixture.clips[1],gap_fixture.clips[2]],"link_policy":"expand"
            }),
        ))
        .await;
    let close_gap = |tracks, start| {
        json!({
            "sequence_id":left.sequence_id,"track_ids":tracks,
            "range":{"start":{"num":start,"den":"1"},"end":{"num":"4","den":"1"}}
        })
    };
    let both = [&left.track_id, &right.track_id];
    gap_fixture
        .reject_unchanged(
            gap_fixture.request("timeline.remove_gap", "gap-not-empty", close_gap(both, "0")),
            "GAP_NOT_EMPTY",
        )
        .await;
    gap_fixture
        .reject_unchanged(
            gap_fixture.request(
                "timeline.remove_gap",
                "gap-link-outside",
                close_gap([&left.track_id, &left.track_id], "1"),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let mut one_track = close_gap(both, "1");
    one_track["track_ids"] = json!([left.track_id]);
    gap_fixture
        .reject_unchanged(
            gap_fixture.request("timeline.remove_gap", "gap-link-other-track", one_track),
            "LINKED_TRACKS_REQUIRED",
        )
        .await;
    let before: Vec<_> = gap_fixture.clips[1..3]
        .iter()
        .map(|id| gap_fixture.raw(id))
        .collect();
    let actual = gap_fixture
        .accept(gap_fixture.request("timeline.remove_gap", "close-gap", close_gap(both, "1")))
        .await;
    assert_eq!(actual["changed_ids"].as_array().unwrap().len(), 2);
    for (id, raw) in gap_fixture.clips[1..3].iter().zip(&before) {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let after: Clip = gap_fixture.entity(id).payload("clip").unwrap();
        assert_eq!(
            after.sequence_start,
            nw_domain::time::Rational::new(1, 1).unwrap()
        );
        assert_eq!(after.source_range, original.source_range);
        assert_eq!(after.duration, original.duration);
        assert_eq!(after.link_group_id, original.link_group_id);
    }
    gap_fixture
        .accept(gap_fixture.request("history.undo", "undo-close-gap", json!({})))
        .await;
    for (id, raw) in gap_fixture.clips[1..3].iter().zip(before) {
        assert_eq!(gap_fixture.raw(id), raw);
    }
    let mixer = Fixture::new().await;
    let sequence = mixer.accept(mixer.request("sequences.create", "setup-audio-gain", json!({
        "name":"Gain fixture","settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"audio","name":"Bus"},{"kind":"video","name":"Video"}]
    }))).await;
    let audio = EntityId::parse(
        sequence["created"]["tracks"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned(),
    )
    .unwrap();
    let picture = &sequence["created"]["tracks"][1]["id"];
    let original = mixer.raw(&audio);
    mixer
        .reject_unchanged(
            mixer.request(
                "mixer.set_track_gain",
                "reject-picture-gain",
                json!({"track_id":picture,"gain_centidb":600}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    mixer
        .reject_unchanged(
            mixer.request(
                "mixer.set_track_gain",
                "reject-overgain",
                json!({"track_id":audio,"gain_centidb":3000}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let adjusted = mixer
        .accept(mixer.request(
            "mixer.set_track_gain",
            "attenuate-bus",
            json!({"track_id":audio,"gain_centidb":-2000}),
        ))
        .await;
    assert_eq!(adjusted["changed_ids"], json!([audio]));
    track_projection::verify(&mixer, &audio, -2000).await;
    let changed = mixer.raw(&audio);
    mixer
        .accept(mixer.request("history.undo", "restore-unity-gain", json!({})))
        .await;
    assert_eq!(mixer.raw(&audio), original);
    track_projection::verify(&mixer, &audio, 0).await;
    mixer
        .accept(mixer.request("history.redo", "restore-track-attenuation", json!({})))
        .await;
    assert_eq!(mixer.raw(&audio), changed);
    mixer
        .accept(mixer.request(
            "mixer.set_track_gain",
            "reset-track-level",
            json!({"track_id":audio,"gain_centidb":0}),
        ))
        .await;
    assert_eq!(mixer.raw(&audio), original);
    let track_fixture = Fixture::new().await;
    let clip: Clip = track_fixture
        .entity(&track_fixture.clips[0])
        .payload("clip")
        .unwrap();
    let original_track = track_fixture.raw(&clip.track_id);
    let disable = json!({"track_id":clip.track_id,"enabled":false});
    let changed = track_fixture
        .accept(track_fixture.request("tracks.set_enabled", "disable-video-track", disable.clone()))
        .await;
    assert_eq!(changed["changed_ids"], json!([clip.track_id]));
    assert!(!track_fixture.entity(&clip.track_id).enabled);
    let read = track_fixture
        .service
        .store
        .project_read(track_fixture.project.as_str())
        .unwrap();
    let tracks = read
        .track_page(&clip.sequence_id, None, 16, 64 * 1024)
        .unwrap();
    let track = tracks
        .items
        .iter()
        .find(|row| row["id"] == clip.track_id.as_str())
        .unwrap();
    assert_eq!(track["enabled"], false);
    let capture = nw_domain::media::capture_mixed_frame(
        &read,
        &clip.sequence_id,
        read.header().revision,
        clip.sequence_start,
    )
    .unwrap();
    assert!(capture.tracks.iter().all(|track| track.id != clip.track_id));
    drop(read);
    let noop = track_fixture
        .accept(track_fixture.request("tracks.set_enabled", "already-disabled", disable))
        .await;
    assert_eq!(noop["no_change"], true);
    track_fixture
        .accept(track_fixture.request("history.undo", "enable-video-track-undo", json!({})))
        .await;
    assert_eq!(track_fixture.raw(&clip.track_id), original_track);
    let set_lock = |locked| json!({"track_id":clip.track_id,"locked":locked});
    let locked = track_fixture
        .accept(track_fixture.request("tracks.set_locked", "lock-picture-track", set_lock(true)))
        .await;
    assert_eq!(locked["changed_ids"], json!([clip.track_id]));
    let raw_locked = track_fixture.raw(&clip.track_id);
    let mut forged = track_fixture.entity(&clip.track_id);
    let mut forged_track: Track = forged.payload("track").unwrap();
    assert!(forged_track.locked);
    {
        let read = track_fixture
            .service
            .store
            .project_read(track_fixture.project.as_str())
            .unwrap();
        let rows = read
            .track_page(&clip.sequence_id, None, 16, 65_536)
            .unwrap();
        let projected = rows
            .items
            .iter()
            .find(|row| row["id"] == clip.track_id.as_str())
            .unwrap();
        assert_eq!(projected["locked"], true);
        forged_track.locked = false;
        forged.label = "Changed alongside the lock".into();
        forged.update(&forged_track).unwrap();
        let patch = ProjectPatch {
            changes: vec![EntityChange {
                id: clip.track_id.clone(),
                before: Some(raw_locked.clone()),
                after: Some(forged.bytes().unwrap()),
            }],
        };
        assert_eq!(
            nw_domain::projects::edit::check_compatibility(&read, &patch)
                .unwrap_err()
                .code,
            "ENTITY_LOCKED"
        );
    }
    track_fixture
        .reject_unchanged(
            track_fixture.request(
                "tracks.set_enabled",
                "reject-disable-locked-track",
                json!({"track_id":clip.track_id,"enabled":false}),
            ),
            "ENTITY_LOCKED",
        )
        .await;
    let unchanged = track_fixture
        .accept(track_fixture.request(
            "tracks.set_locked",
            "already-locked-picture-track",
            set_lock(true),
        ))
        .await;
    assert_eq!(unchanged["no_change"], true);
    track_fixture
        .accept(track_fixture.request("history.undo", "undo-picture-track-lock", json!({})))
        .await;
    assert_eq!(track_fixture.raw(&clip.track_id), original_track);
    track_fixture
        .accept(track_fixture.request("history.redo", "redo-picture-track-lock", json!({})))
        .await;
    assert_eq!(track_fixture.raw(&clip.track_id), raw_locked);
    track_fixture
        .accept(track_fixture.request("tracks.set_locked", "unlock-picture-track", set_lock(false)))
        .await;
    assert_eq!(track_fixture.raw(&clip.track_id), original_track);
    conformance.reject_copy(20, 1, |v| {
        v["no_change"] = json!(false);
    });
    conformance.reject_copy(21, 1, |v| {
        v["no_change"] = Value::Null;
    });
    conformance.reject_copy(22, 1, |v| {
        v.as_object_mut().unwrap().remove("no_change");
    });
    conformance.reject_copy(23, 1, |v| {
        v["changed_ids"] = json!([v["project_id"].clone()]);
    });
    conformance.reject_copy(24, 3, |v| {
        v["created"]["no_change"] = json!(true);
    });
    conformance.finish().await;
    slide_moves_linked_clips_between_fixed_outer_edges().await;
    clip_locks_change_only_the_linked_lock_flags().await;
}
