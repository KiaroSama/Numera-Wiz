//! Snap pointer gestures before dispatching exact canonical editor intents.
use super::*;
use crate::projects::lanes::{drag_delta, rail_fraction, snap_patched_drop, snap_time};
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
