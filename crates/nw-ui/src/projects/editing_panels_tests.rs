//! Tests for owner_responses error paths and project editing panels.

use super::{
    feature_panels_tests::{
        ASSET_ID, BIN, CLIP_1, MARKER_1, PROJECT, PanelPort, SEQ, SOURCE, TICKET, V_TRACK, boot,
        click_in, eid, empty_page, pid, pop_mutation, r, reset_idle, run_once, sha,
    },
    *,
};
use nw_domain::{
    commands::Request,
    interchange::{BinaryTrackExport, OtioExport},
    projects::{
        Revision, TrackKind, asset_log, asset_presets,
        asset_query::{Condition, Field, Filter, Operator, Sort},
        clipboard as clip_model, gap_navigation, hash, marker_csv, notes, relink,
        source_availability, source_timecode, through_edits,
    },
    time::TimeRange,
};

const TICKET_2: &str = "40000000-0000-4000-8000-000000000004";
const CLIP_2: &str = "90000000-0000-4000-8000-000000000101";
const PRESET_1: &str = "90000000-0000-4000-8000-000000000400";
const ASSET_2: &str = "90000000-0000-4000-8000-000000000501";
const CSV_HEADER: &str = concat!(
    "sequence_id,sequence,marker_id,name,comment,kind,color,",
    "start_seconds,end_seconds,duration_seconds,start_frame,end_frame,duration_frames,",
    "frame_rate,nominal_frame_rate,start_timecode,end_timecode\r\n",
);

fn make_req(cmd: &str, params: Value, project: Option<&str>) -> Request {
    Request {
        api_version: 1,
        request_id: "req-1".into(),
        command: nw_domain::commands::CommandRef {
            id: cmd.into(),
            version: 1,
        },
        project: project.map(|id| nw_domain::commands::ProjectRef {
            id: id.into(),
            expected_revision: None,
        }),
        replay_scope: None,
        idempotency_key: None,
        params,
    }
}

#[test]
fn owner_responses_reject_stale_mismatch_and_invalid_payloads() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, group) = boot(port);
    let generation = app.projects.generation;
    let pa = |phase| ProjectAction { generation, phase };

    assert!(
        app.receive_project(
            ProjectAction {
                generation: 99,
                phase: Phase::Catalog
            },
            json!({}),
            &make_req("projects.list", json!({}), None),
            None,
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::Summary),
            json!({"snapshot_id": TICKET}),
            &make_req("projects.inspect", json!({}), None),
            None,
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::Catalog),
            empty_page("cat", "wrong"),
            &make_req("projects.list", json!({}), None),
            None,
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::Mutation),
            json!({"project_id": PROJECT, "revision": "4"}),
            &make_req("clips.remove", json!({}), Some(PROJECT)),
            None,
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::Mutation),
            json!({"project_id": PROJECT, "revision": "4"}),
            &make_req("clips.remove", json!({}), Some(CLIP_2)),
            Some("rcpt"),
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::Assets),
            empty_page("a", "bad"),
            &make_req("assets.list", json!({}), None),
            None,
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::Asset),
            json!({"id": "other"}),
            &make_req("assets.inspect", json!({"id": ASSET_ID}), None),
            None,
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::PreviewFrame),
            json!({"project_id": CLIP_2, "sequence_id": SEQ, "revision": "2", "at": r(0, 1),
                   "origin": {"kind": "gap"}, "width": 1, "height": 1, "rgba_base64": ""}),
            &make_req(
                "timeline.preview_frame",
                json!({"at": r(0, 1)}),
                Some(PROJECT)
            ),
            None,
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::WaveProjection),
            json!({"project_id": PROJECT, "sequence_id": SEQ, "clip_id": CLIP_2,
                   "occurrence_id": CLIP_1, "revision": "2", "asset_id": ASSET_ID,
                   "source_sha256": sha(0xaa), "sample_rate_hz": 0, "cues": []}),
            &make_req("audio.wave_cues", json!({"clip_id": CLIP_2}), Some(PROJECT)),
            None,
            &ctx,
        )
        .is_err()
    );
    assert!(
        app.receive_project(
            pa(Phase::EdlExport),
            json!({"project_id": CLIP_2, "sequence_id": SEQ, "track_id": V_TRACK, "revision": "2",
                   "range": {"start": r(0, 1), "end": r(2, 1)}, "frames_per_second": 25,
                   "document": "", "document_sha256": sha(0), "reels": []}),
            &make_req("interchange.edl.export", json!({}), Some(PROJECT)),
            None,
            &ctx,
        )
        .is_err()
    );

    // Out-of-order phase & summary identity mismatch.
    app.projects.handles.clear();
    app.projects.staging = Some(Staging {
        view: group.view.clone(),
        group: None,
        phase: Phase::Summary,
    });
    assert!(
        app.receive_project(
            pa(Phase::Sequence),
            json!({"snapshot_id": TICKET_2}),
            &make_req("projects.inspect", json!({}), Some(PROJECT)),
            None,
            &ctx,
        )
        .is_err()
    );
    app.projects.handles.clear();
    assert!(
        app.receive_project(
            pa(Phase::Summary),
            json!({"schema_version": 1, "project_revision": "2", "snapshot_id": TICKET,
                   "snapshot_expires_at": "30", "projection": "summary",
                   "project_id": CLIP_2, "root_bin_id": BIN, "name": "Bad"}),
            &make_req(
                "projects.inspect",
                json!({"projection": "summary"}),
                Some(PROJECT)
            ),
            None,
            &ctx,
        )
        .is_err()
    );

    // Staged Clip / Source mismatch paths.
    let mut staged = group.clone();
    staged.key.snapshot = TICKET.into();
    app.projects.handles.clear();
    app.projects.staging = Some(Staging {
        view: group.view.clone(),
        group: Some(staged),
        phase: Phase::Source,
    });
    assert!(
        app.receive_project(
            pa(Phase::Source),
            json!({"schema_version": 1, "project_revision": "2", "snapshot_id": TICKET,
                   "projection": "entity", "entity": {"id": CLIP_2, "kind": "source_binding"}}),
            &make_req(
                "projects.inspect",
                json!({"projection": "entity", "entity_id": SOURCE}),
                Some(PROJECT)
            ),
            None,
            &ctx,
        )
        .is_err()
    );

    // Bin & clip rename response correlation helpers.
    assert!(
        bin_rename::accepted_name(
            &make_req(
                "bins.update",
                json!({"bin_id": BIN, "name": "New"}),
                Some(PROJECT)
            ),
            &json!({"created": {"bin_id": CLIP_2}})
        )
        .is_err()
    );
    assert_eq!(
        bin_rename::accepted_name(
            &make_req(
                "bins.update",
                json!({"bin_id": BIN, "name": "New"}),
                Some(PROJECT)
            ),
            &json!({"created": {"bin_id": BIN}})
        )
        .unwrap(),
        "New"
    );
    assert!(
        clip_rename::accepted_name(
            &make_req(
                "clips.rename",
                json!({"clip_id": CLIP_1, "name": "X"}),
                Some(PROJECT)
            ),
            &json!({"created": {"clip_id": CLIP_2}})
        )
        .is_err()
    );
}

#[test]
fn clipboard_timecode_availability_and_relink_panels() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, group) = boot(port.clone());

    assert!(click_in(&ctx, "Timeline clipboard", |ui| {
        app.timeline_clipboard_controls(ui, &group)
    }));
    app.project_copy_clips(&ctx);
    let (copy_req, _) = port.pop();
    reset_idle(&mut app);
    let capture = clip_model::Capture {
        schema_version: 1,
        project_id: pid(PROJECT),
        sequence_id: eid(SEQ),
        source_revision: Revision(2),
        clip_ids: vec![eid(CLIP_1)],
        linked_clip_ids: vec![eid(CLIP_1)],
        timeline_span: TimeRange {
            start: r(0, 1),
            end: r(2, 1),
        },
        clipboard_digest: sha(0x11),
    };
    assert!(
        app.accept_project_clipboard(json!(capture), &copy_req, Some("rcpt"))
            .is_err()
    );
    app.accept_project_clipboard(json!(capture), &copy_req, None)
        .unwrap();
    run_once(&ctx, |ui| app.timeline_clipboard_controls(ui, &group));
    app.project_duplicate_clips(true, &ctx);
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        clip_model::DUPLICATE
    );
    app.project_duplicate_clips(false, &ctx);
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        clip_model::DUPLICATE
    );

    // Source timecode: Declared -> edit -> save, plus Missing & Unavailable rendering.
    assert!(click_in(&ctx, "Inspect original timecode", |ui| {
        app.project_source_timecode(ui, &group)
    }));
    let (tc_req, _) = port.pop();
    reset_idle(&mut app);
    let mut tc_report = source_timecode::Report {
        project_id: pid(PROJECT),
        selection: serde_json::from_value(tc_req.params.clone()).unwrap(),
        source_binding_id: eid(SOURCE),
        asset_id: eid(ASSET_ID),
        source_sha256: sha(0xaa),
        probe_sha256: sha(0xbb),
        stream_index: 0,
        original: source_timecode::Original::Declared {
            timecode: "01:00:00:00".into(),
            basis: source_timecode::Basis::VideoStreamTag,
            rate: r(25, 1),
            drop_frame: false,
            frames_since_midnight: 90_000,
        },
        declared_stream_rate: Some(r(25, 1)),
        interpretation: None,
    };
    app.accept_project_source_timecode(json!(tc_report), &tc_req, None)
        .unwrap();
    assert!(click_in(&ctx, "Edit project source timecode", |ui| {
        app.project_source_timecode(ui, &group)
    }));
    assert!(click_in(&ctx, "Save project timecode", |ui| {
        app.project_source_timecode(ui, &group)
    }));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "assets.timecode.update"
    );
    tc_report.original = source_timecode::Original::Missing;
    app.accept_project_source_timecode(json!(tc_report), &tc_req, None)
        .unwrap();
    run_once(&ctx, |ui| app.project_source_timecode(ui, &group));
    tc_report.original = source_timecode::Original::Unavailable {
        reason: source_timecode::Issue::ConflictingTags,
    };
    app.accept_project_source_timecode(json!(tc_report), &tc_req, None)
        .unwrap();
    run_once(&ctx, |ui| app.project_source_timecode(ui, &group));

    // Source availability bin + inspector + all Status labels.
    assert!(click_in(&ctx, "Source availability", |ui| {
        app.project_bin_availability(ui, &group)
    }));
    assert!(click_in(&ctx, "Check original file", |ui| {
        app.project_inspector_availability(ui, &group)
    }));
    let (av_req, _) = port.pop();
    reset_idle(&mut app);
    for status in [
        source_availability::Status::Available,
        source_availability::Status::Missing,
        source_availability::Status::Changed,
        source_availability::Status::Unavailable,
        source_availability::Status::Unsupported,
        source_availability::Status::ByteBudget,
    ] {
        let av_report = source_availability::Report {
            project_id: pid(PROJECT),
            selection: serde_json::from_value(av_req.params.clone()).unwrap(),
            items: vec![source_availability::Row {
                source_binding_id: eid(SOURCE),
                status,
            }],
        };
        app.accept_project_availability(json!(av_report), &av_req, None)
            .unwrap();
        run_once(&ctx, |ui| app.project_bin_availability(ui, &group));
        run_once(&ctx, |ui| app.project_inspector_availability(ui, &group));
    }
    assert!(
        app.accept_project_availability(json!({}), &av_req, Some("rcpt"))
            .is_err()
    );

    // Relink review -> mismatch rejection -> accept -> apply.
    app.projects.relink.candidate = ASSET_2.into();
    assert!(click_in(&ctx, "Relink registered source", |ui| {
        app.project_source_relink(ui, &group)
    }));
    assert!(click_in(&ctx, "Review exact relink", |ui| {
        app.project_source_relink(ui, &group)
    }));
    let (rl_req, _) = port.pop();
    reset_idle(&mut app);
    let rl_review = relink::Review {
        schema_version: 1,
        project_id: pid(PROJECT),
        revision: Revision(2),
        source_id: eid(SOURCE),
        original_asset_id: ASSET_ID.into(),
        candidate_asset_id: ASSET_2.into(),
        stream_index: 0,
        media_kind: TrackKind::Video,
        content_sha256: sha(0xaa),
        probe_sha256: sha(0xbb),
        affected_clip_ids: vec![eid(CLIP_1)],
        review_sha256: sha(0x22),
    };
    assert!(
        app.accept_project_relink(json!(rl_review), &rl_req, Some("rcpt"))
            .is_err()
    );
    app.accept_project_relink(json!(rl_review), &rl_req, None)
        .unwrap();
    assert!(click_in(&ctx, "Apply reviewed relink", |ui| {
        app.project_source_relink(ui, &group)
    }));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        relink::APPLY
    );
}

#[test]
fn through_edits_gaps_marker_csv_notes_log_presets_search_and_subsequence() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, group) = boot(port.clone());

    assert!(click_in(&ctx, "Through edits", |ui| {
        app.project_through_edit_controls(ui, &group)
    }));
    assert!(click_in(&ctx, "Find through edits in view", |ui| {
        app.project_through_edit_controls(ui, &group)
    }));
    let (te_req, _) = port.pop();
    reset_idle(&mut app);
    let te_matches = through_edits::Matches {
        project_id: pid(PROJECT),
        selection: serde_json::from_value(te_req.params.clone()).unwrap(),
        candidates: vec![through_edits::Candidate {
            left_id: eid(CLIP_1),
            right_id: eid(CLIP_2),
            boundary: r(1, 1),
        }],
    };
    app.accept_project_through_edits(json!(te_matches), &te_req, None)
        .unwrap();
    assert!(click_in(&ctx, "Join through edit", |ui| {
        app.project_through_edit_controls(ui, &group)
    }));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "clips.join_through_edit"
    );

    assert!(click_in(&ctx, "Gap navigation", |ui| {
        app.gap_navigation_controls(ui, &group)
    }));
    assert!(click_in(&ctx, "Next sequence gap", |ui| {
        app.gap_navigation_controls(ui, &group)
    }));
    let (gap_req, _) = port.pop();
    reset_idle(&mut app);
    let gap_sel: gap_navigation::Input = serde_json::from_value(gap_req.params.clone()).unwrap();
    let found = gap_navigation::Neighbor {
        project_id: pid(PROJECT),
        selection: gap_sel.clone(),
        gap: Some(TimeRange {
            start: r(4, 1),
            end: r(5, 1),
        }),
    };
    app.accept_project_gap_navigation(&gap_req, json!(found), None)
        .unwrap();
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), r(4, 1));
    app.projects.forms.preview_at = forms::ExactForm::new("0", "1");
    let none_gap = gap_navigation::Neighbor {
        project_id: pid(PROJECT),
        selection: gap_sel,
        gap: None,
    };
    app.accept_project_gap_navigation(&gap_req, json!(none_gap), None)
        .unwrap();
    assert!(app.status.contains("No later gap"));

    assert!(click_in(&ctx, "Export sequence markers as CSV", |ui| {
        app.project_marker_csv_panel(ui, &group)
    }));
    assert!(click_in(&ctx, "Prepare marker CSV", |ui| {
        app.project_marker_csv_panel(ui, &group)
    }));
    let (csv_req, _) = port.pop();
    reset_idle(&mut app);
    let doc = format!(
        "{CSV_HEADER}{SEQ},Main,{MARKER_1},Cue,,standard,blue,1,1,0,25,25,0,25/1,25,00:00:01:00,00:00:01:00\r\n"
    );
    let csv_res = marker_csv::Export {
        project_id: pid(PROJECT),
        selection: serde_json::from_value(csv_req.params.clone()).unwrap(),
        frame_rate: r(25, 1),
        nominal_frame_rate: 25,
        marker_ids: vec![eid(MARKER_1)],
        encoded_bytes: doc.len(),
        document_sha256: hash(doc.as_bytes()),
        document: doc,
    };
    app.accept_project_marker_csv(&csv_req, json!(csv_res), None)
        .unwrap();
    assert!(click_in(&ctx, "Save marker CSV…", |ui| {
        app.project_marker_csv_panel(ui, &group)
    }));
    assert_eq!(
        port.finish_saved(Ok("/tmp/m.csv".into())).filename,
        "markers.csv"
    );
    run_once(&ctx, |ui| app.project_marker_csv_panel(ui, &group));

    assert!(click_in(&ctx, "Project notes", |ui| {
        app.project_notes(ui, &group)
    }));
    assert!(click_in(&ctx, "Load project note", |ui| {
        app.project_notes(ui, &group)
    }));
    let (note_req, _) = port.pop();
    reset_idle(&mut app);
    assert!(
        app.receive_project_note(
            json!({"project_id": CLIP_2, "revision": "2", "body": ""}),
            &note_req
        )
        .is_err()
    );
    let note = notes::Note {
        project_id: pid(PROJECT),
        revision: Revision(2),
        body: "Initial note".into(),
    };
    app.receive_project_note(json!(note), &note_req).unwrap();
    run_once(&ctx, |ui| app.project_notes(ui, &group));

    assert!(click_in(&ctx, "Asset logging fields", |ui| {
        app.project_asset_log(ui, &group)
    }));
    assert!(click_in(&ctx, "Load logging fields", |ui| {
        app.project_asset_log(ui, &group)
    }));
    let (log_req, _) = port.pop();
    reset_idle(&mut app);
    let obs = asset_log::Observation {
        project_id: pid(PROJECT),
        asset_id: eid(ASSET_ID),
        revision: Revision(2),
        fields: asset_log::Fields {
            description: "Hero".into(),
            tape: "T1".into(),
            scene: "1".into(),
            take: "2".into(),
            comment: "Good".into(),
        },
    };
    app.receive_project_asset_log(json!(obs), &log_req).unwrap();
    run_once(&ctx, |ui| app.project_asset_log(ui, &group));

    app.edit_asset_preset(super::asset_presets::Edit::Load, &group, &ctx);
    let (preset_req, _) = port.pop();
    reset_idle(&mut app);
    let catalog = asset_presets::Catalog {
        revision: Revision(1),
        presets: vec![asset_presets::Preset {
            id: eid(PRESET_1),
            name: "Videos".into(),
            options: asset_presets::Options {
                filter: Some(Filter {
                    conditions: vec![Condition {
                        field: Field::Name,
                        operator: Operator::Contains,
                        text: "v".into(),
                    }],
                    match_all: true,
                    case_sensitive: false,
                }),
                sort: Sort::NameAsc,
            },
        }],
    };
    assert!(
        app.receive_asset_presets(json!(catalog), Some("bad"), &preset_req, &ctx)
            .is_err()
    );
    app.receive_asset_presets(json!(catalog), None, &preset_req, &ctx)
        .unwrap();
    assert!(click_in(&ctx, "Filter items", |ui| {
        app.project_asset_search(ui, &group, true);
    }));
    run_once(&ctx, |ui| {
        app.project_asset_search(ui, &group, true);
    });

    assert!(click_in(&ctx, "Make subsequence", |ui| {
        app.subsequence_controls(ui, &group)
    }));
    app.projects.forms.bin_rename = "Renamed Bin".into();
    reset_idle(&mut app);
    assert!(app.project_rename_current_bin(&ctx));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        nw_domain::projects::BIN_UPDATE
    );
    app.projects.forms.clip_rename = Some(clip_rename::Draft::new(
        &group,
        CLIP_1,
        "Renamed Clip".into(),
    ));
    assert!(app.project_rename_clip(&ctx));
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        nw_domain::projects::clip_rename::COMMAND
    );
}

#[test]
fn shortcut_editor_and_track_exchange_exports() {
    let port = Arc::new(PanelPort::default());
    let (ctx, mut app, group) = boot(port.clone());

    let saved = app.exercise_shortcut_editor(&ctx);
    assert_eq!(
        pop_mutation(&mut app, &port, &ctx).command.id,
        "shortcuts.update"
    );
    app.projects
        .shortcuts
        .accept(saved, Some("rcpt"), true)
        .unwrap();
    app.projects.shortcuts.open = true;
    run_once(&ctx, |ui| app.project_shortcut_settings(ui.ctx()));

    app.submit_project_track_export(TrackExchange::Otio, &group, &ctx);
    let (otio_req, _) = port.pop();
    reset_idle(&mut app);
    let doc = "{\"OTIO_SCHEMA\":\"Timeline.1\"}".to_owned();
    let otio_res = OtioExport {
        project_id: pid(PROJECT),
        sequence_id: eid(SEQ),
        track_id: eid(V_TRACK),
        revision: Revision(2),
        range: group.view.range,
        document_sha256: hash(doc.as_bytes()),
        document: doc,
        sources: Vec::new(),
    };
    app.accept_project_track_export(TrackExchange::Otio, &otio_req, json!(otio_res), None)
        .unwrap();
    let mut bad_otio = otio_res;
    bad_otio.document_sha256 = sha(0xff);
    assert!(
        app.accept_project_track_export(TrackExchange::Otio, &otio_req, json!(bad_otio), None)
            .is_err()
    );
    run_once(&ctx, |ui| {
        app.project_track_document_controls(TrackExchange::Otio, "Copy OTIO", true, ui)
    });

    reset_idle(&mut app);
    app.submit_project_track_export(TrackExchange::Aaf, &group, &ctx);
    let (aaf_req, _) = port.pop();
    reset_idle(&mut app);
    let aaf_bytes = b"AAF-FIXTURE";
    let aaf_res = BinaryTrackExport {
        project_id: pid(PROJECT),
        sequence_id: eid(SEQ),
        track_id: eid(V_TRACK),
        revision: Revision(2),
        range: group.view.range,
        document_base64: STANDARD.encode(aaf_bytes),
        document_sha256: hash(aaf_bytes),
        sources: Vec::new(),
    };
    app.accept_project_track_export(TrackExchange::Aaf, &aaf_req, json!(aaf_res), None)
        .unwrap();
    assert_eq!(
        app.projects.track_documents[&TrackExchange::Aaf].binary_sources_for_test(),
        json!([])
    );
    app.save_project_track_document(TrackExchange::Aaf, &ctx);
    assert_eq!(
        port.finish_saved(Ok("/tmp/t.aaf".into())).filename,
        "timeline.aaf"
    );
    app.poll_project_track_document_saves();
    run_once(&ctx, |ui| {
        app.project_track_document_controls(TrackExchange::Aaf, "Copy Base64", true, ui)
    });
}
