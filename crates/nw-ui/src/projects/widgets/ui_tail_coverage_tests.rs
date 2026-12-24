//! Headless coverage tests for timeline_input, markers, transitions, catalog, events, and contact sheets.

use super::program_preview_coverage_tests::{find_text, raw, render as shapes_of};
use super::*;
use crate::projects::feature_panels_tests::{
    A_TRACK, ASSET_ID, BIN, CLIP_1, MARKER_1, PROJECT, PanelPort, SEQ, SOURCE, V_TRACK, V_TRACK_2,
    boot, click_in, eid, pid, pop_mutation, r, reset_idle, run_once, sha,
};
use nw_domain::{
    chapters::{WaveCue, WaveCueInventory},
    contact_sheet::{
        Clock, Export as SheetExport, HEIGHT as CS_H, Input as SheetInput, WIDTH as CS_W,
    },
    events,
    projects::{
        EntityId, MarkerColor, MarkerKind, Revision, TrackKind,
        asset_query::{self, Sort},
        effects::{ClipEffect, PictureEffect},
        transitions::{self, DipArm, DipSide},
        views::{ProjectCompatibility, ProjectItemSummary, ProjectSummary},
        wave_projection::Projection as WaveProjection,
    },
    time::TimeRange,
};
use std::sync::Arc;

const CLIP_2: &str = "90000000-0000-4000-8000-000000000101";
const OCC_1: &str = "90000000-0000-4000-8000-000000000150";
const BIN_2: &str = "90000000-0000-4000-8000-000000000160";
const SUBCLIP_1: &str = "90000000-0000-4000-8000-000000000170";

fn mods(command: bool, shift: bool) -> egui::Modifiers {
    egui::Modifiers {
        command,
        ctrl: command,
        shift,
        ..egui::Modifiers::NONE
    }
}

fn key_frame(
    ctx: &egui::Context,
    key: egui::Key,
    modifiers: egui::Modifiers,
    mut draw: impl FnMut(&mut egui::Ui),
) {
    let events = [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .collect();
    ctx.run_ui(raw(events), &mut draw)
        .drop_without_applying_deltas();
}

fn clip_summary(
    id: &str,
    track: &str,
    start: Rational,
    dur: Rational,
) -> nw_domain::projects::views::ClipSummary {
    serde_json::from_value(json!({
        "id": id,
        "track_id": track,
        "source_id": SOURCE,
        "sequence_start": start,
        "duration": dur
    }))
    .unwrap()
}

fn contact_sheet_asset() -> Asset {
    serde_json::from_value(json!({
        "id": ASSET_ID,
        "creator": "test",
        "display_name": "sheet.mkv",
        "identity": {"path": "/tmp/sheet.mkv", "bytes": "1024", "sha256": sha(0xaa)},
        "probe": {
            "format": "matroska",
            "container_duration": r(2, 5),
            "global_tags": {},
            "chapters": [],
            "verification_scope": "fixture",
            "stream_details": {
                "0": {
                    "width": 320,
                    "height": 180,
                    "time_base": "1/25",
                    "avg_frame_rate": "25/1",
                    "duration_ts": 10,
                    "start_pts": 0
                }
            },
            "streams": [
                {"index": 0, "kind": "video", "codec": "h264", "tags": {}, "dispositions": []},
                {"index": 1, "kind": "audio", "codec": "aac", "tags": {}, "dispositions": []}
            ]
        }
    }))
    .unwrap()
}

#[test]
fn timeline_input_history_adjacent_edits_and_shortcuts() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, mut group) = boot(port.clone());

    // History undo & redo chords.
    group.summary["history"] = json!({"can_undo": true, "can_redo": true});
    app.projects.group = Some(Arc::new(group.clone()));
    key_frame(&ctx, egui::Key::Z, mods(true, false), |_| {
        app.project_history_keys(&ctx)
    });
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "history.undo"
    );
    key_frame(&ctx, egui::Key::Z, mods(true, true), |_| {
        app.project_history_keys(&ctx)
    });
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "history.redo"
    );

    // Clicking inside timeline arms scope; clicking outside disarms it.
    let outside = vec![
        egui::Event::PointerMoved(egui::pos2(5000.0, 5000.0)),
        egui::Event::PointerButton {
            pos: egui::pos2(5000.0, 5000.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    ctx.run_ui(raw(outside), |ui| app.timeline_keys(ui, &group))
        .drop_without_applying_deltas();
    assert!(!app.projects.timeline_key_scope);

    app.projects.timeline_key_scope = true;
    // Frame step back/forward and 5-frame step.
    app.projects.forms.preview_at = ExactForm::new("5", "25");
    key_frame(&ctx, egui::Key::ArrowRight, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(6, 25));
    key_frame(&ctx, egui::Key::ArrowLeft, mods(false, true), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(1, 25));
    key_frame(&ctx, egui::Key::ArrowRight, mods(false, true), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(6, 25));
    key_frame(&ctx, egui::Key::ArrowLeft, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(5, 25));

    // Selected clip start/end edges.
    key_frame(&ctx, egui::Key::Home, mods(false, true), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(0, 1));
    key_frame(&ctx, egui::Key::End, mods(false, true), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(49, 25));

    // Adjacent edit errors: show_lanes false, no track, partial viewport, playhead out of range,
    // cross-track item with lanes off, and zero-duration clip.
    let mut no_lanes = group.clone();
    no_lanes.view.show_lanes = false;
    app.projects.forms.preview_at = ExactForm::new("0", "1");
    key_frame(&ctx, egui::Key::ArrowDown, mods(false, true), |ui| {
        app.timeline_keys(ui, &no_lanes)
    });
    assert!(app.status.contains("Show track lanes"));

    let mut no_track = group.clone();
    no_track.view.track = None;
    no_track.track = None;
    key_frame(&ctx, egui::Key::ArrowDown, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &no_track)
    });
    assert!(app.status.contains("Select a timeline track"));

    let mut partial = group.clone();
    partial.viewport.next = Some("cursor-1".into());
    key_frame(&ctx, egui::Key::ArrowDown, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &partial)
    });
    assert!(app.status.contains("smaller visible range"));

    app.projects.forms.preview_at = ExactForm::new("9", "1");
    key_frame(&ctx, egui::Key::ArrowDown, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert!(app.status.contains("captured range"));

    let mut bad_clip = no_lanes.clone();
    bad_clip.viewport.items = vec![clip_summary(CLIP_2, V_TRACK_2, r(0, 1), r(1, 1))];
    bad_clip.viewport.total = 1;
    app.projects.forms.preview_at = ExactForm::new("0", "1");
    key_frame(&ctx, egui::Key::ArrowDown, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &bad_clip)
    });
    assert!(app.status.contains("Refresh the timeline"));

    let mut zero_dur = group.clone();
    zero_dur.viewport.items = vec![clip_summary(CLIP_2, V_TRACK, r(0, 1), r(0, 1))];
    zero_dur.viewport.total = 1;
    key_frame(&ctx, egui::Key::ArrowDown, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &zero_dur)
    });
    assert!(app.status.contains("Refresh the timeline"));

    // Valid adjacent edit forward/backward across tracks and None boundary messages.
    group.view.range = TimeRange {
        start: r(0, 1),
        end: r(4, 1),
    };
    group.viewport.items = vec![
        clip_summary(CLIP_1, V_TRACK, r(0, 1), r(1, 1)),
        clip_summary(CLIP_2, V_TRACK_2, r(2, 1), r(1, 1)),
    ];
    group.viewport.total = 2;
    app.projects.forms.preview_at = ExactForm::new("0", "1");
    key_frame(&ctx, egui::Key::ArrowDown, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(1, 1));
    key_frame(&ctx, egui::Key::ArrowDown, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert!(app.status.contains("No later edit point"));
    key_frame(&ctx, egui::Key::ArrowDown, mods(false, true), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(2, 1));
    key_frame(&ctx, egui::Key::ArrowUp, mods(false, true), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(1, 1));
    key_frame(&ctx, egui::Key::ArrowUp, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(0, 1));
    key_frame(&ctx, egui::Key::ArrowUp, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert!(app.status.contains("No earlier edit point"));

    // Select clip at playhead, lift, marker/gap navigation, and split.
    app.projects.group = Some(Arc::new(group.clone()));
    app.projects.forms.preview_at = ExactForm::new("12", "25");
    key_frame(&ctx, egui::Key::D, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    let _ = port.pop();
    reset_idle(&mut app);

    key_frame(&ctx, egui::Key::Backspace, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "clips.remove"
    );
    key_frame(&ctx, egui::Key::Delete, egui::Modifiers::NONE, |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "clips.remove"
    );
    key_frame(&ctx, egui::Key::M, mods(false, true), |ui| {
        app.timeline_keys(ui, &group)
    });
    let _ = port.pop();
    reset_idle(&mut app);
    key_frame(&ctx, egui::Key::Semicolon, mods(false, true), |ui| {
        app.timeline_keys(ui, &group)
    });
    let _ = port.pop();
    reset_idle(&mut app);
    key_frame(&ctx, egui::Key::K, mods(true, false), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        nw_domain::projects::add_edit::COMMAND
    );
}

#[test]
fn markers_wave_cues_and_transitions_cover_all_branches() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, mut group) = boot(port.clone());

    // Audio track with registered source enables WAVE cue projection.
    let mut audio_group = group.clone();
    audio_group.view.track = Some(A_TRACK.into());
    audio_group.track = Some(serde_json::from_value(json!({
        "sequence_id": SEQ, "kind": "audio", "order": 2, "grid": r(48000, 1), "clip_count": 1, "locked": false
    })).unwrap());
    app.projects.group = Some(Arc::new(audio_group.clone()));
    assert!(click_in(&ctx, "Timeline markers", |ui| app
        .timeline_markers(ui, &audio_group)));
    assert!(click_in(&ctx, "Read WAVE cues in selected clip", |ui| {
        app.timeline_markers(ui, &audio_group)
    }));
    let cue_req = port.pop().0;
    assert_eq!(cue_req.command.id, "markers.wave_projection");
    reset_idle(&mut app);

    // Empty WAVE cues notice, then point & range cues with and without labels.
    app.projects.wave_projection = Some(WaveProjection {
        project_id: pid(PROJECT),
        sequence_id: eid(SEQ),
        clip_id: eid(CLIP_1),
        occurrence_id: eid(OCC_1),
        revision: Revision::parse("2").unwrap(),
        asset_id: ASSET_ID.into(),
        source_sha256: sha(0xaa),
        sample_rate_hz: 48_000,
        cues: Vec::new(),
    });
    assert!(
        find_text(
            &shapes_of(&ctx, |ui| app.timeline_markers(ui, &audio_group)),
            "No WAVE cues",
            false
        )
        .is_some()
    );

    audio_group.clip.as_mut().unwrap().source_range.end = r(2, 1);
    let clip = audio_group.clip.as_ref().unwrap();
    let inv = WaveCueInventory {
        asset_id: ASSET_ID.into(),
        source_sha256: sha(0xaa),
        sample_rate_hz: 48_000,
        cues: vec![
            WaveCue {
                id: 1,
                sample_offset: 0,
                sample_count: None,
                label: Some("Hit".into()),
            },
            WaveCue {
                id: 2,
                sample_offset: 24_000,
                sample_count: Some(24_000),
                label: None,
            },
        ],
    };
    app.projects.wave_projection.as_mut().unwrap().cues =
        nw_domain::projects::wave_projection::map_cues(clip, &inv).unwrap();
    let shapes = shapes_of(&ctx, |ui| app.timeline_markers(ui, &audio_group));
    assert!(find_text(&shapes, "Hit", false).is_some());
    assert!(find_text(&shapes, "Cue 2", false).is_some());

    // Empty marker page message, then paginated cue markers exercising every color + Edit/Remove/Add/Save.
    app.projects.marker_page = Some(Page::empty());
    assert!(
        find_text(
            &shapes_of(&ctx, |ui| app.timeline_markers(ui, &audio_group)),
            "No markers on this page",
            false
        )
        .is_some()
    );

    let mk = |id: u8, name: &str, color: MarkerColor, kind: MarkerKind, comment: Option<&str>| {
        serde_json::from_value(json!({
            "id": format!("90000000-0000-4000-8000-0000000002{id:02}"),
            "name": name,
            "at": r(i64::from(id), 1),
            "length": r(0, 1),
            "color": color,
            "marker_kind": kind,
            "comment": comment
        }))
        .unwrap()
    };
    let all_markers = vec![
        mk(1, "Blue", MarkerColor::Blue, MarkerKind::Standard, None),
        mk(
            2,
            "Green",
            MarkerColor::Green,
            MarkerKind::Cue,
            Some("note"),
        ),
        mk(3, "Orange", MarkerColor::Orange, MarkerKind::Standard, None),
        mk(4, "Red", MarkerColor::Red, MarkerKind::Standard, None),
        mk(5, "Violet", MarkerColor::Violet, MarkerKind::Standard, None),
    ];
    app.projects.marker_page = Some(Page {
        items: all_markers.clone(),
        next: Some("cur-2".into()),
        total: 6,
        accuracy: "exact".into(),
    });
    assert!(click_in(&ctx, "Next markers", |ui| app
        .timeline_markers(ui, &audio_group)));
    let _ = port.pop();
    reset_idle(&mut app);

    // Invalid rational error on Add marker.
    app.projects.forms.marker_at = ExactForm::new("bad", "1");
    assert!(click_in(&ctx, "Add marker", |ui| app
        .timeline_markers(ui, &audio_group)));
    assert!(app.error.take().is_some());

    // Valid Cue add with comment.
    app.projects.forms.marker_at = ExactForm::new("1", "1");
    app.projects.forms.marker_length = ExactForm::new("0", "1");
    app.projects.forms.marker_name = "My Cue".into();
    app.projects.forms.marker_kind = MarkerKind::Cue;
    app.projects.forms.marker_comment = "comment".into();
    assert!(click_in(&ctx, "Add marker", |ui| app
        .timeline_markers(ui, &audio_group)));
    let add_req = pop_mutation(&mut app, &port, &ctx);
    assert_eq!(add_req.command.id, "markers.place");
    assert_eq!(add_req.params["comment"], "comment");

    // Edit each marker color to exercise match arms, then Save and Remove.
    for (row, target) in all_markers.iter().enumerate() {
        app.projects.marker_page.as_mut().unwrap().items = vec![target.clone()];
        assert!(click_in(&ctx, "Edit", |ui| app.timeline_markers(ui, &audio_group)));
        if row == 1 {
            assert!(click_in(&ctx, "Save marker", |ui| app
                .timeline_markers(ui, &audio_group)));
            assert_eq!(
                pop_mutation(&mut app, &port, &ctx).command.id,
                nw_domain::projects::MARKER_UPDATE
            );
        } else {
            assert!(click_in(&ctx, "Cancel edit", |ui| app
                .timeline_markers(ui, &audio_group)));
        }
    }
    assert!(click_in(&ctx, "Remove", |ui| app.timeline_markers(ui, &audio_group)));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "markers.remove"
    );

    // Picture transitions: no next clip hint, add dip to black, display + remove dip to black.
    app.projects.group = Some(Arc::new(group.clone()));
    assert!(click_in(&ctx, "Picture transitions", |ui| app
        .project_clip_transition(ui, &group)));
    let shapes = shapes_of(&ctx, |ui| app.project_clip_transition(ui, &group));
    assert!(find_text(&shapes, "both clips in view", false).is_some());

    group
        .viewport
        .items
        .push(clip_summary(CLIP_2, V_TRACK, r(2, 1), r(1, 1)));
    group.viewport.total = 2;
    assert!(click_in(&ctx, "Dip to black with next clip", |ui| app
        .project_clip_transition(ui, &group)));
    let tr_req = pop_mutation(&mut app, &port, &ctx);
    assert_eq!(tr_req.command.id, transitions::ADD);

    let dip_id = EntityId::parse(MARKER_1).unwrap();
    group.picture_effects.push(ClipEffect {
        id: dip_id,
        effect: PictureEffect::DipToBlack {
            arm: DipArm {
                side: DipSide::Outgoing,
                peer_clip: eid(CLIP_2),
                source_anchor: r(2, 1),
                source_frame_step: r(1, 25),
                frames_per_side: 6,
            },
        },
    });
    assert!(click_in(&ctx, "Remove dip to black", |ui| app
        .project_clip_transition(ui, &group)));
    let rm_req = pop_mutation(&mut app, &port, &ctx);
    assert_eq!(rm_req.command.id, transitions::REMOVE);
    let _ = BIN;
}

#[test]
fn catalog_and_bins_cover_search_subclips_tracks_and_gain() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, mut group) = boot(port.clone());

    // Empty catalog -> focus + Create + Refresh -> populated with unsupported header -> Open.
    app.projects.focus_catalog = true;
    app.projects.group = None;
    let shapes = shapes_of(&ctx, |ui| app.project_catalog_ui(ui));
    assert!(find_text(&shapes, "No readable projects", false).is_some());
    assert!(click_in(&ctx, "Create project", |ui| app.project_catalog_ui(ui)));
    let _ = pop_mutation(&mut app, &port, &ctx);
    assert!(click_in(&ctx, "Refresh projects", |ui| app.project_catalog_ui(ui)));
    let _ = port.pop();
    reset_idle(&mut app);

    app.projects.catalog = vec![ProjectSummary {
        id: pid(PROJECT),
        name: "Unsupported Proj".into(),
        revision: Revision::parse("1").unwrap(),
        schema_major: 9,
        envelope_version: 2,
        compatibility: ProjectCompatibility::ReadOnlyUnsupported,
        authorization: None,
    }];
    let shapes = shapes_of(&ctx, |ui| app.project_catalog_ui(ui));
    assert!(find_text(&shapes, "content format unsupported", false).is_some());
    assert!(click_in(&ctx, "Open Unsupported Proj", |ui| app
        .project_catalog_ui(ui)));
    let _ = port.pop();
    reset_idle(&mut app);

    // Bins: filtered empty messages (next, total == 0, more), NameDesc label, scene subclip place.
    group.view.bin_query = Some("alpha".into());
    group.view.asset_filter = Some(asset_query::Filter {
        conditions: vec![asset_query::Condition {
            field: asset_query::Field::Name,
            operator: asset_query::Operator::Contains,
            text: "a".into(),
        }],
        match_all: true,
        case_sensitive: false,
    });
    group.view.filter_all_bins = true;
    group.view.asset_sort = Sort::NameDesc;
    group.bins = Page {
        items: Vec::new(),
        next: Some("c".into()),
        total: 0,
        accuracy: "exact".into(),
    };
    app.projects.group = Some(Arc::new(group.clone()));
    let shapes = shapes_of(&ctx, |ui| app.project_bins(ui));
    assert!(find_text(&shapes, "Filtered project items", false).is_some());
    assert!(find_text(&shapes, "Display name descending", false).is_some());
    assert!(find_text(&shapes, "No matching items on this page.", false).is_some());

    group.bins.next = None;
    group.bins.total = 0;
    app.projects.group = Some(Arc::new(group.clone()));
    assert!(
        find_text(
            &shapes_of(&ctx, |ui| app.project_bins(ui)),
            "No matching items.",
            false
        )
        .is_some()
    );
    group.bins.total = 5;
    app.projects.group = Some(Arc::new(group.clone()));
    assert!(
        find_text(
            &shapes_of(&ctx, |ui| app.project_bins(ui)),
            "No more matching items.",
            false
        )
        .is_some()
    );

    // Bin creation (invalid then valid), bin item selection, scene placement, next pages, track controls.
    assert!(click_in(&ctx, "New bin", |ui| app.project_bins(ui)));
    app.projects.forms.bin_name = "".into();
    assert!(click_in(&ctx, "Create bin", |ui| app.project_bins(ui)));
    assert!(app.error.take().is_some());
    assert!(click_in(&ctx, "New bin", |ui| app.project_bins(ui)));
    app.projects.forms.bin_name = "B-Roll".into();
    assert!(click_in(&ctx, "Create bin", |ui| app.project_bins(ui)));
    assert_eq!(pop_mutation(&mut app, &port, &ctx).command.id, "bins.add");

    let subclip: ProjectItemSummary = serde_json::from_value(json!({
        "id": SUBCLIP_1, "kind": "subclip", "name": "Scene 1",
        "scene_range": {"start": r(0, 1), "end": r(2, 1)}
    }))
    .unwrap();
    let child_bin: ProjectItemSummary = serde_json::from_value(json!({
        "id": BIN_2, "kind": "bin", "name": "Dailies"
    }))
    .unwrap();
    group.bins = Page {
        items: vec![subclip, child_bin],
        next: Some("b2".into()),
        total: 3,
        accuracy: "exact".into(),
    };
    group.tracks.next = Some("t2".into());
    app.projects.handles.push(Handle {
        id: group.key.snapshot.clone(),
        project: group.key.project.clone(),
        first_seen: Instant::now(),
        bindings: BTreeSet::new(),
    });
    app.projects.group = Some(Arc::new(group.clone()));
    assert!(click_in(&ctx, "Place at program time", |ui| app.project_bins(ui)));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        nw_domain::scene_analysis::PLACE_COMMAND
    );

    assert!(click_in(&ctx, "Dailies · bin", |ui| app.project_bins(ui)));
    let _ = port.pop();
    reset_idle(&mut app);
    assert!(click_in(&ctx, "Next bin page", |ui| app.project_bins(ui)));
    let _ = port.pop();
    reset_idle(&mut app);
    assert!(click_in(&ctx, "Next tracks page", |ui| app.project_bins(ui)));
    let _ = port.pop();
    reset_idle(&mut app);
    assert!(click_in(&ctx, "New sequence", |ui| app.project_bins(ui)));
    assert!(app.projects.sequence_form);
    assert!(click_in(&ctx, "Disable track", |ui| app.project_bins(ui)));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "tracks.set_enabled"
    );
    assert!(click_in(&ctx, "Lock track", |ui| app.project_bins(ui)));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "tracks.set_locked"
    );

    // Root bin clears search and returns to root.
    assert!(click_in(&ctx, "Root bin", |ui| app.project_bins(ui)));
    let _ = port.pop();
    reset_idle(&mut app);

    // Track gain on audio track.
    group.view.track = Some(A_TRACK.into());
    group.track = Some(serde_json::from_value(json!({
        "sequence_id": SEQ, "kind": "audio", "order": 2, "grid": r(48000, 1), "clip_count": 0, "locked": false
    })).unwrap());
    app.projects.group = Some(Arc::new(group));
    assert!(click_in(&ctx, "Track gain", |ui| app.project_bins(ui)));
    assert!(click_in(&ctx, "Set track gain", |ui| app.project_bins(ui)));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "mixer.set_track_gain"
    );
}

#[test]
fn presentation_events_and_contact_sheet_cover_panel_and_validation() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, _) = boot(port.clone());

    // Presentation events window: open, refresh, list accept/reject, clear accept/reject.
    app.event_window.open = true;
    app.error = Some("sample error".into());
    run_once(&ctx, |_| app.present_event_window(&ctx));
    assert!(click_in(&ctx, "Refresh events", |_| app.present_event_window(&ctx)));
    let list_req = port.pop().0;
    assert_eq!(list_req.command.id, events::LIST);
    reset_idle(&mut app);
    app.error = None;

    let entry = events::Entry {
        sequence: Revision(1),
        command: "assets.list".into(),
        outcome: events::Outcome::Completed,
        code: "OK".into(),
    };
    let page = events::Page {
        owner_epoch: ASSET_ID.into(),
        through: Revision(1),
        filter: events::Filter::default(),
        entries: vec![entry],
    };
    assert!(
        app.accept_presentation_events(
            json!({"owner_epoch": ASSET_ID, "through": "0", "filter": {}, "entries": []}),
            &list_req
        )
        .is_ok()
    );
    assert!(
        app.accept_presentation_events(json!({"bad": true}), &list_req)
            .is_err()
    );
    app.accept_presentation_events(serde_json::to_value(&page).unwrap(), &list_req)
        .unwrap();

    // Clear matching events flow.
    assert!(click_in(&ctx, "Clear matching events", |_| app
        .present_event_window(&ctx)));
    let clear_req = port.pop().0;
    assert_eq!(clear_req.command.id, events::CLEAR);
    reset_idle(&mut app);
    assert!(
        app.accept_presentation_events(json!({"through": "99", "cleared": 1}), &clear_req)
            .is_err()
    );
    app.accept_presentation_events(json!({"through": "1", "cleared": 1}), &clear_req)
        .unwrap();
    let shapes = shapes_of(&ctx, |_| app.present_event_window(&ctx));
    assert!(find_text(&shapes, "Cleared 1 events", false).is_some());

    // Source contact sheet panel requires projects mode inactive for Action::ContactSheet.
    app.projects.active = false;
    let asset = contact_sheet_asset();
    app.selected = Some(asset.id.clone());
    app.asset_detail = Some(Arc::new(asset.clone()));
    assert!(click_in(&ctx, "Source contact sheet", |ui| app
        .source_contact_sheet_panel(ui, &asset)));
    assert!(click_in(&ctx, "Select a video stream", |ui| app
        .source_contact_sheet_panel(ui, &asset)));
    assert!(click_in(&ctx, "Stream 0", |ui| app
        .source_contact_sheet_panel(ui, &asset)));
    assert!(click_in(&ctx, "Prepare contact sheet", |ui| app
        .source_contact_sheet_panel(ui, &asset)));
    let cs_req = port.pop().0;
    assert_eq!(cs_req.command.id, nw_domain::contact_sheet::COMMAND);
    reset_idle(&mut app);

    let input = SheetInput {
        asset_id: asset.id.clone(),
        stream_index: 0,
    };
    let clock: Clock = input.clock(&asset).unwrap();
    let samples = clock.samples().unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    png.extend_from_slice(&(CS_W as u32).to_be_bytes());
    png.extend_from_slice(&(CS_H as u32).to_be_bytes());
    png.extend_from_slice(b"\x08\x06\x00\x00\x00");
    png.extend_from_slice(b"\x00\x00\x00\x00IEND\xaeB\x60\x82");
    let export = SheetExport::captured(input, clock, samples, sha(0xaa), sha(0xbb), &png).unwrap();
    assert!(
        app.accept_source_contact_sheet(&cs_req, json!({}), None)
            .is_err()
    );
    assert!(
        app.accept_source_contact_sheet(&cs_req, serde_json::to_value(&export).unwrap(), Some("r"))
            .is_err()
    );
    app.accept_source_contact_sheet(&cs_req, serde_json::to_value(&export).unwrap(), None)
        .unwrap();

    assert!(click_in(&ctx, "Save contact sheet…", |ui| app
        .source_contact_sheet_panel(ui, &asset)));
    assert_eq!(
        port.finish_saved(Ok("/tmp/cs.png".into())).filename,
        "contact-sheet.png"
    );
    let shapes = shapes_of(&ctx, |ui| app.source_contact_sheet_panel(ui, &asset));
    assert!(find_text(&shapes, "Saved contact sheet to /tmp/cs.png", false).is_some());
    let _ = TrackKind::Audio;
}
