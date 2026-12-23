//! Snap pointer gestures before dispatching exact canonical editor intents.
use super::*;
use crate::projects::lanes::{
    captured_trim_for_test, drag_delta, rail_fraction, snap_patched_drop, snap_time,
    trim::{Edge, LaneTrim, TrimHandles},
};
use nw_domain::projects::PlacePatchedInput;

pub(super) fn cases() {
    let range = TimeRange {
        start: Rational::new(2, 1).unwrap(),
        end: Rational::new(6, 1).unwrap(),
    };
    let frames = Rational::new(25, 1).unwrap();
    assert_eq!(
        snap_time(range, frames, 0.51).unwrap(),
        Rational::new(101, 25).unwrap()
    );
    assert_eq!(
        drag_delta(range, frames, -0.251).unwrap(),
        Rational::new(-1, 1).unwrap()
    );
    let original_rail = egui::Rect::from_min_size(egui::pos2(100.0, 0.0), egui::vec2(300.0, 30.0));
    let resized_rail = egui::Rect::from_min_size(egui::pos2(65.0, 0.0), egui::vec2(510.0, 30.0));
    let pressed = rail_fraction(original_rail, 250.0);
    let released = rail_fraction(resized_rail, 320.0);
    assert_eq!(
        drag_delta(range, frames, released - pressed).unwrap(),
        Rational::ZERO
    );
    assert!(snap_time(range, frames, -0.01).is_err());
    assert!(snap_time(range, frames, 1.0).is_err());
    assert!(snap_time(range, frames, f64::NAN).is_err());

    let mut asset = fixture_asset();
    asset
        .probe
        .stream_details
        .insert(7, json!({"time_base":"1/1000","start_pts":"1400"}));
    assert_eq!(
        nw_domain::media::asset_relative_source_time(&asset, 7, Rational::new(148, 100).unwrap())
            .unwrap(),
        Rational::new(2, 25).unwrap()
    );
    assert!(nw_domain::media::asset_relative_source_time(&asset, 7, Rational::ZERO).is_err());

    let (mut app, port, ctx) = group_selection_ready(PAGE + 1);
    let group = app.projects.group.as_ref().unwrap().clone();
    assert_eq!(group.viewport_track_ids().unwrap(), vec![SELECT_TRACK]);
    let mut lanes = group.as_ref().clone();
    lanes.view.show_lanes = true;
    assert_eq!(
        lanes.viewport_track_ids().unwrap(),
        vec![SELECT_TRACK, GROUP_OTHER_TRACK]
    );
    lanes.sequence.as_mut().unwrap().settings.frame_rate = Rational::new(30_000, 1001).unwrap();
    lanes.tracks.items[1].kind = TrackKind::Audio;
    let common = Rational::new(1001, 6000).unwrap();
    let mut patched: PlacePatchedInput = serde_json::from_value(json!({
        "sequence_id":SELECT_SEQUENCE,"asset_id":SELECT_SOURCE,
        "sequence_start":Rational::ZERO,"collision":"reject",
        "patches":[
            {"stream_index":0,"track_id":SELECT_TRACK,"source_range":{"start":Rational::ZERO,"end":common},"offset":Rational::ZERO},
            {"stream_index":1,"track_id":GROUP_OTHER_TRACK,"source_range":{"start":Rational::ZERO,"end":common},"offset":Rational::ZERO}
        ]
    })).unwrap();
    lanes.view.range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1, 1).unwrap(),
    };
    assert_eq!(snap_patched_drop(&lanes, &patched, 0.135).unwrap(), common);
    patched.patches[1].source_range.end = Rational::new(1, 1001).unwrap();
    assert!(snap_patched_drop(&lanes, &patched, 0.135).is_err());
    let settings = &mut lanes.sequence.as_mut().unwrap().settings;
    settings.frame_rate = Rational::new(60_000, 1001).unwrap();
    settings.sample_rate = 44_100;
    lanes.view.range.end = Rational::new(4, 1).unwrap();
    let wider_common = Rational::new(1001, 300).unwrap();
    patched.patches[0].source_range.end = wider_common;
    patched.patches[1].source_range.end = wider_common;
    assert_eq!(
        snap_patched_drop(&lanes, &patched, 0.5).unwrap(),
        wider_common
    );
    patched.patches[1].offset = Rational::new(1, 88_200).unwrap();
    assert_eq!(
        snap_patched_drop(&lanes, &patched, 0.5).unwrap(),
        Rational::new(1001, 600).unwrap()
    );
    patched.patches[1].offset = Rational::ZERO;
    lanes.view.range.end = Rational::new(400_000_000_000_037, 100_000_000_000_009).unwrap();
    assert_eq!(
        snap_patched_drop(&lanes, &patched, 0.0125).unwrap(),
        Rational::ZERO
    );
    lanes.sequence.as_mut().unwrap().settings.frame_rate =
        Rational::new(10_000_000_000_000_001, 10_000_000_000_000_000).unwrap();
    patched.patches[0].source_range.end =
        Rational::new(10_000_000_000_000_000, 10_000_000_000_000_001).unwrap();
    patched.patches[1].source_range.end = Rational::new(1, 44_100).unwrap();
    assert_eq!(
        snap_patched_drop(&lanes, &patched, 0.0125).unwrap(),
        Rational::ZERO
    );
    captured_edge_trim(&group);
    app.toggle_project_lanes(&ctx);
    let (mut request, reply) = port.pop();
    assert_eq!(request.command.id, "projects.list");
    reply(Ok(Response::success(&request.request_id, catalog())));
    app.receive(&ctx);
    request = port.complete(selected_summary(
        RELOAD_TICKET,
        "1",
        &[SELECT_SEQUENCE],
        false,
    ));
    assert_eq!(request.params["projection"], "summary");
    app.receive(&ctx);
    assert!(app.projects.staging.as_ref().unwrap().view.show_lanes);
}

fn captured_edge_trim(group: &Group) {
    let mut group = group.clone();
    let index = group
        .viewport
        .items
        .iter()
        .position(|clip| group.view.clip.as_deref() == Some(clip.id.as_str()))
        .unwrap();
    let mut clip = group.viewport.items[index].clone();
    let original = group.clip.as_mut().unwrap();
    original.sequence_start = Rational::new(2, 1).unwrap();
    original.duration = Rational::new(2, 1).unwrap();
    clip.sequence_start = original.sequence_start;
    clip.duration = original.duration;
    group.viewport.items[index] = clip.clone();
    let track = group
        .tracks
        .items
        .iter()
        .find(|track| track.id == clip.track_id)
        .unwrap();
    let end = clip.sequence_start.checked_add(clip.duration).unwrap();
    let rail = egui::Rect::from_min_size(egui::pos2(100.0, 0.0), egui::vec2(800.0, 24.0));
    let box_rect = egui::Rect::from_min_max(egui::pos2(300.0, 3.0), egui::pos2(500.0, 21.0));
    let handles = TrimHandles::new(&group, &clip, end, box_rect, true);
    assert_eq!(handles.at(egui::pos2(305.0, 12.0)), Some(Edge::Head));
    assert_eq!(handles.at(egui::pos2(495.0, 12.0)), Some(Edge::Tail));
    assert_eq!(handles.at(egui::pos2(399.0, 12.0)), None);

    let head = LaneTrim::new(&clip, Edge::Head, rail_fraction(rail, 305.0));
    let tail = LaneTrim::new(&clip, Edge::Tail, rail_fraction(rail, 495.0));
    let active_track = track.clone();
    let amount = Rational::new(6, 25).unwrap();
    for (gesture, x, trimmed_head, trimmed_tail) in [
        (head.clone(), 329.0, amount, Rational::ZERO),
        (tail.clone(), 471.0, Rational::ZERO, amount),
    ] {
        let (command, params) =
            captured_trim_for_test(&group, &group, gesture, &active_track, (rail, rail), x)
                .unwrap();
        assert_eq!(command, "clips.trim");
        assert_eq!(
            params,
            json!({"clip_ids":[clip.id],"head":trimmed_head,"tail":trimmed_tail,"link_policy":"expand"})
        );
    }
    for invalid_x in [304.0, 306.0, 510.0, 920.0] {
        assert!(
            captured_trim_for_test(
                &group,
                &group,
                head.clone(),
                &active_track,
                (rail, rail),
                invalid_x
            )
            .is_err()
        );
    }
    assert!(
        captured_trim_for_test(
            &group,
            &group,
            tail.clone(),
            &active_track,
            (rail, rail),
            509.0
        )
        .is_err()
    );
    let other = group
        .tracks
        .items
        .iter()
        .find(|track| track.id != clip.track_id)
        .unwrap();
    assert!(
        captured_trim_for_test(&group, &group, head.clone(), other, (rail, rail), 329.0).is_err()
    );
    let mut stale = group.clone();
    stale.key.snapshot = "another-snapshot".into();
    assert!(
        captured_trim_for_test(
            &group,
            &stale,
            head.clone(),
            &active_track,
            (rail, rail),
            329.0
        )
        .is_err()
    );
    let mut clipped = group.clone();
    clipped.view.range.start = Rational::new(3, 1).unwrap();
    clipped.view.range.end = Rational::new(7, 2).unwrap();
    let hides_clipped_edges = TrimHandles::new(&clipped, &clip, end, box_rect, true);
    assert_eq!(hides_clipped_edges.at(egui::pos2(305.0, 12.0)), None);
    assert_eq!(hides_clipped_edges.at(egui::pos2(495.0, 12.0)), None);
    let mut locked = group.clone();
    locked.clip.as_mut().unwrap().locked = true;
    assert_eq!(
        TrimHandles::new(&locked, &clip, end, box_rect, true).at(egui::pos2(305.0, 12.0)),
        None
    );
    assert!(
        captured_trim_for_test(&group, &locked, head, &active_track, (rail, rail), 329.0).is_err()
    );

    let resized = egui::Rect::from_min_size(rail.min, egui::vec2(900.0, rail.height()));
    let head = LaneTrim::new(&clip, Edge::Head, rail_fraction(rail, 305.0));
    assert_eq!(
        captured_trim_for_test(
            &group,
            &group,
            head.clone(),
            &active_track,
            (rail, resized),
            305.0
        )
        .unwrap_err(),
        "The timeline resized during the drag. Start the drag again."
    );

    let sample_rate = Rational::new(48_000, 1).unwrap();
    let mut linked = group.clone();
    let frame_rate = Rational::new(30_000, 1001).unwrap();
    linked.track.as_mut().unwrap().grid = frame_rate;
    linked.clip.as_mut().unwrap().link_group_id = Some(clip.id.clone());
    linked.clip_trim_grids = vec![frame_rate, sample_rate];
    assert_eq!(
        captured_trim_for_test(
            &linked,
            &linked,
            head.clone(),
            &active_track,
            (rail, rail),
            309.0
        )
        .unwrap_err(),
        "This trim falls between ticks on a linked track. Use a shared tick to trim."
    );
    let (_, together) = captured_trim_for_test(
        &linked,
        &linked,
        head.clone(),
        &active_track,
        (rail, rail),
        322.0,
    )
    .unwrap();
    assert_eq!(together["head"], json!(Rational::new(1001, 6000).unwrap()));
    linked.clip_trim_grids = vec![frame_rate];
    let (_, same_grid) =
        captured_trim_for_test(&linked, &linked, head, &active_track, (rail, rail), 309.0).unwrap();
    assert_eq!(
        same_grid["head"],
        json!(Rational::new(1001, 30_000).unwrap())
    );
    let fraction = rail_fraction(rail, 495.0) - 1.0 / (48_000.0 * 8.0);
    assert_eq!(
        tail.input(group.view.range, sample_rate, fraction)
            .unwrap()
            .tail,
        Rational::new(1, 48_000).unwrap()
    );
}
