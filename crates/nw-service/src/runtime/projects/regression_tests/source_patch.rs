//! Verify linked placement and destination changes through the same durable owner command.
use super::*;
use nw_domain::{
    mux::{Stream, StreamKind},
    time::Rational,
};

fn time(num: i64, den: i64) -> Rational {
    Rational::new(num, den).unwrap()
}

fn id(value: &Value) -> EntityId {
    EntityId::parse(value.as_str().unwrap()).unwrap()
}

fn created(result: &Value) -> Vec<EntityId> {
    result["created"]["clip_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(id)
        .collect()
}

pub(super) fn registered_asset(fixture: &Fixture) -> (String, std::path::PathBuf) {
    let path = fixture._root.path().join("linked-source-model");
    std::fs::write(&path, b"held linked source model").unwrap();
    let asset = Asset {
        id: Uuid::new_v4().to_string(),
        creator: fixture.context.principal.clone(),
        identity: files::identity(&path, &CancellationToken::new()).unwrap(),
        source_object: Some(files::source_object(&path).unwrap()),
        display_name: "Linked source model".into(),
        probe: nw_domain::records::MediaProbe {
            probe_timeout: None,
            streams: [(2, StreamKind::Video), (5, StreamKind::Audio)]
                .into_iter()
                .map(|(index, kind)| Stream {
                    index,
                    kind,
                    codec: "model-only".into(),
                    tags: Default::default(),
                    dispositions: Default::default(),
                })
                .collect(),
            stream_details: [2, 5]
                .into_iter()
                .map(|index| {
                    (
                        index,
                        json!({"time_base":"1/4","start_pts":0,"duration_ts":32}),
                    )
                })
                .collect(),
            format: "model-only".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: "Placement clock and rights fixture".into(),
        },
    };
    fixture
        .service
        .store
        .put(&format!("asset/{}", asset.id), &asset)
        .unwrap();
    (asset.id, path)
}

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let graph = fixture.accept(fixture.request("sequences.create", "patch-sequence", json!({
        "name":"Source patch sequence",
        "settings":{"width":64,"height":48,"frame_rate":time(4,1),"sample_rate":48000,"audio_layout":"stereo"},
        "tracks":[{"kind":"video","name":"Picture"},{"kind":"audio","name":"Sound"},{"kind":"video","name":"Sync"}]
    }))).await;
    let sequence = id(&graph["created"]["sequence_id"]);
    let tracks: Vec<_> = graph["created"]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|track| id(&track["id"]))
        .collect();
    let clip = |id: &EntityId| fixture.entity(id).payload::<Clip>("clip").unwrap();
    let count = |id: &EntityId| {
        fixture
            .entity(id)
            .payload::<Track>("track")
            .unwrap()
            .clip_count
    };
    let (asset, _) = registered_asset(&fixture);
    let patch = |slot: usize, start: Rational, end: Rational, offset: Rational| {
        let stream_index = [2, 5][slot];
        json!({
            "track_id": tracks[slot],
            "stream_index":stream_index,
            "source_range": {"start":start,"end":end},
            "offset":offset,
        })
    };
    let request = |key: &str, at: Rational, collision: &str, patches: Vec<Value>| {
        fixture.request("clips.place_patched",key,json!({
        "sequence_id":sequence,"asset_id":asset,"sequence_start":at,"patches":patches,"collision":collision
    }))
    };
    let baseline = fixture
        .accept(request(
            "patch-link",
            time(0, 1),
            "reject",
            (0..2)
                .map(|slot| patch(slot, time(1, 1), time(4, 1), time(0, 1)))
                .collect(),
        ))
        .await;
    let originals = created(&baseline);
    let group = id(&baseline["created"]["link_group_id"]);
    assert_eq!(originals.len(), 2);
    for original in &originals {
        assert_eq!(clip(original).link_group_id.as_ref(), Some(&group));
    }
    assert_eq!(tracks.iter().map(count).collect::<Vec<_>>(), [1, 1, 0]);
    fixture
        .reject_unchanged(
            request(
                "patch-collision",
                time(1, 1),
                "reject",
                vec![patch(0, time(0, 1), time(1, 1), time(0, 1))],
            ),
            "CLIP_COLLISION",
        )
        .await;
    fixture
        .reject_unchanged(
            request(
                "patch-incomplete-link",
                time(1, 1),
                "insert",
                vec![patch(0, time(0, 1), time(1, 1), time(0, 1))],
            ),
            "LINKED_TRACKS_REQUIRED",
        )
        .await;

    let sync = fixture.accept(fixture.request("clips.place","patch-unrelated",json!({
        "sequence_id":sequence,"track_id":tracks[2],"source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":time(2,1)},
        "source_range":{"start":time(0,1),"end":time(1,1)},"sequence_start":time(4,1),"collision":"reject"
    }))).await;
    let sync_clip = &created(&sync)[0];
    let marker = fixture.accept(fixture.request("markers.place","patch-marker",json!({
        "sequence_id":sequence,"name":"Cut note","at":time(3,1),"length":time(0,1),"color":"blue"
    }))).await;
    let marker = id(&marker["created"]["marker_id"]);
    let read_marker = || {
        fixture
            .entity(&marker)
            .payload::<SequenceMarker>("sequence_marker")
            .unwrap()
    };
    let plan = |key, mode| {
        request(
            key,
            time(1, 1),
            mode,
            vec![
                patch(0, time(0, 1), time(1, 1), time(0, 1)),
                patch(1, time(0, 1), time(1, 2), time(1, 2)),
            ],
        )
    };
    let capture_insert = |key| {
        let mut request = plan(key, "insert");
        request.params["sync_track_ids"] = json!([tracks[2]]);
        request.params["shift_marker_ids"] = json!([marker]);
        request
    };
    let stale = capture_insert("patch-stale");
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "patch-lock",
            json!({"track_id":tracks[2],"locked":true}),
        ))
        .await;
    fixture
        .reject_unchanged(capture_insert("patch-locked"), "ENTITY_LOCKED")
        .await;
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "patch-unlock",
            json!({"track_id":tracks[2],"locked":false}),
        ))
        .await;
    fixture.reject_unchanged(stale, "STALE_REVISION").await;

    let insert = capture_insert("patch-insert");
    let insert_result = fixture.accept(insert.clone()).await;
    assert_eq!(fixture.accept(insert).await, insert_result);
    let inserted = created(&insert_result);
    assert_eq!(clip(&inserted[0]).sequence_start, time(1, 1));
    assert_eq!(clip(&inserted[1]).sequence_start, time(3, 2));
    assert_eq!(clip(&inserted[1]).duration, time(1, 2));
    assert_eq!(
        clip(&inserted[0]).link_group_id,
        clip(&inserted[1]).link_group_id
    );
    assert_eq!(clip(sync_clip).sequence_start, time(5, 1));
    assert_eq!(read_marker().at, time(4, 1));
    let mut rights = Vec::new();
    for (slot, original) in originals.iter().enumerate() {
        let left = clip(original);
        assert_eq!(left.duration, time(1, 1));
        assert_eq!(
            left.source_range,
            SourceSpan {
                start: time(1, 1),
                end: time(2, 1)
            }
        );
        assert_eq!(left.link_group_id.as_ref(), Some(&group));
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        let rows = read
            .intersecting(&sequence, &tracks[slot], time(2, 1), time(4, 1), 8)
            .unwrap();
        assert_eq!(rows.len(), 1);
        let right = rows[0].payload::<Clip>("clip").unwrap();
        assert_eq!(right.sequence_start, time(2, 1));
        assert_eq!(
            right.source_range,
            SourceSpan {
                start: time(2, 1),
                end: time(4, 1)
            }
        );
        assert_ne!(right.link_group_id.as_ref(), Some(&group));
        rights.push((rows[0].id.clone(), right.link_group_id));
    }
    assert!(rights[0].1.is_some());
    assert_eq!(rights[0].1, rights[1].1);
    fixture
        .accept(fixture.request("history.undo", "patch-undo", json!({})))
        .await;
    assert_eq!(clip(sync_clip).sequence_start, time(4, 1));
    assert_eq!(read_marker().at, time(3, 1));
    assert_eq!(clip(&originals[0]).duration, time(3, 1));
    fixture
        .accept(fixture.request("history.redo", "patch-redo", json!({})))
        .await;
    assert_eq!(clip(sync_clip).sequence_start, time(5, 1));
    assert_eq!(read_marker().at, time(4, 1));

    let overwrite = fixture
        .accept(request(
            "patch-middle-overwrite",
            time(5, 2),
            "overwrite",
            (0..2)
                .map(|slot| patch(slot, time(0, 1), time(1, 2), time(0, 1)))
                .collect(),
        ))
        .await;
    let overwritten = created(&overwrite);
    assert_eq!(clip(&overwritten[0]).sequence_start, time(5, 2));
    assert_eq!(clip(&overwritten[1]).sequence_start, time(5, 2));
    assert_eq!(clip(sync_clip).sequence_start, time(5, 1));
    assert_eq!(read_marker().at, time(4, 1));
    for (slot, (right, _)) in rights.iter().enumerate() {
        let left = clip(right);
        assert_eq!(
            left.source_range,
            SourceSpan {
                start: time(2, 1),
                end: time(5, 2)
            }
        );
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        let rows = read
            .intersecting(&sequence, &tracks[slot], time(3, 1), time(4, 1), 8)
            .unwrap();
        assert_eq!(rows.len(), 1);
        let tail = rows[0].payload::<Clip>("clip").unwrap();
        assert_eq!(tail.sequence_start, time(3, 1));
        assert_eq!(
            tail.source_range,
            SourceSpan {
                start: time(3, 1),
                end: time(4, 1)
            }
        );
    }
    let counts = tracks.iter().map(count).collect::<Vec<_>>();
    assert_eq!(counts, [5, 5, 1]);
    fixture
        .accept(plan("patch-whole-overwrite", "overwrite"))
        .await;
    assert_eq!(tracks.iter().map(count).collect::<Vec<_>>(), counts);
    fixture
        .accept(fixture.request("history.undo", "patch-overwrite-undo", json!({})))
        .await;
    assert_eq!(clip(&inserted[0]).sequence_start, time(1, 1));
    assert_eq!(clip(&inserted[1]).sequence_start, time(3, 2));

    let previous = read_marker();
    let update = |key: &str, at: Rational, comment: Option<&str>| {
        fixture.request(
            MARKER_UPDATE,
            key,
            json!({
                "sequence_id":sequence,"marker_id":marker,"at":at,
                "name":"Dialogue pickup","length":time(1,2),"color":"violet","comment":comment,
            }),
        )
    };
    let comment = "هماهنگی صدا
Dialogue pickup";
    let request = update("marker-edit", time(5, 4), Some(comment));
    let response = fixture.accept(request.clone()).await;
    assert_eq!(response["created"]["marker_id"], marker.as_str());
    assert_eq!(fixture.accept(request).await, response);
    let edited = read_marker();
    assert_eq!(edited.at, time(5, 4));
    assert_eq!(edited.length, time(1, 2));
    assert_eq!(edited.comment.as_deref(), Some(comment));
    let unchanged = fixture
        .accept(update("marker-edit-noop", time(5, 4), Some(comment)))
        .await;
    assert_eq!(unchanged["no_change"], true);
    assert_eq!(unchanged["revision"], response["revision"]);
    let bad_time = fixture
        .service
        .dispatch(
            fixture.context.clone(),
            update("marker-edit-off-grid", time(1, 10), Some(comment)),
        )
        .await;
    assert!(!bad_time.ok);
    assert_eq!(read_marker(), edited);
    fixture
        .accept(fixture.request("history.undo", "marker-edit-undo", json!({})))
        .await;
    assert_eq!(read_marker(), previous);
    fixture
        .accept(fixture.request("history.redo", "marker-edit-redo", json!({})))
        .await;
    assert_eq!(read_marker(), edited);
    fixture
        .accept(update("marker-edit-clear", time(5, 4), None))
        .await;
    let ordinary = read_marker();
    assert!(ordinary.comment.is_none());
    assert_eq!(ordinary.kind, MarkerKind::Standard);
    assert!(
        serde_json::to_value(&ordinary)
            .unwrap()
            .get("marker_kind")
            .is_none()
    );

    let cue = fixture.request(
        "markers.place",
        "timed-cue",
        json!({"sequence_id":sequence,"name":"Dialogue cue","at":time(3,2),
            "length":time(1,2),"color":"green","kind":"cue","comment":comment}),
    );
    let created = fixture.accept(cue.clone()).await;
    assert_eq!(fixture.accept(cue).await, created);
    let cue_id = id(&created["created"]["marker_id"]);
    let read_cue = || {
        fixture
            .entity(&cue_id)
            .payload::<SequenceMarker>("sequence_marker")
            .unwrap()
    };
    let original = read_cue();
    assert_eq!(original.kind, MarkerKind::Cue);
    assert_eq!(original.at, time(3, 2));
    assert_eq!(original.length, time(1, 2));
    assert_eq!(original.comment.as_deref(), Some(comment));
    let mut page = Request::query(
        "sequences.inspect",
        json!({"sequence_id":sequence,"projection":"marker_page","limit":16}),
    );
    page.project = Some(ProjectRef {
        id: fixture.project.to_string(),
        expected_revision: None,
    });
    let page = fixture
        .service
        .dispatch(fixture.context.clone(), page)
        .await;
    assert!(page.ok, "{:?}", page.error);
    let page = page.result.unwrap();
    let row = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == cue_id.as_str())
        .unwrap();
    assert_eq!(row["marker_kind"], "cue");
    assert_eq!(row["comment"], comment);
    let mut detail = Request::query(
        "projects.inspect",
        json!({"projection":"entity","entity_id":cue_id,"revision":page["project_revision"]}),
    );
    detail.project = Some(ProjectRef {
        id: fixture.project.to_string(),
        expected_revision: None,
    });
    let detail = fixture
        .service
        .dispatch(fixture.context.clone(), detail)
        .await;
    assert!(detail.ok, "{:?}", detail.error);
    let detail = detail.result.unwrap();
    assert_eq!(detail["entity"]["kind"], "sequence_marker");
    assert_eq!(detail["entity"]["marker_kind"], "cue");
    assert_eq!(detail["entity"]["comment"], comment);
    let change = fixture.request(
        MARKER_UPDATE,
        "cue-comment",
        json!({"sequence_id":sequence,"marker_id":cue_id,"name":"Dialogue cue","at":time(3,2),
            "length":time(1,2),"color":"green","comment":"Updated dialogue cue"}),
    );
    let mut convert = change.params.clone();
    fixture.accept(change).await;
    assert_eq!(read_cue().kind, MarkerKind::Cue);
    convert["kind"] = json!("standard");
    fixture
        .accept(fixture.request(MARKER_UPDATE, "cue-to-standard", convert))
        .await;
    assert_eq!(read_cue().kind, MarkerKind::Standard);
    fixture
        .accept(fixture.request("history.undo", "cue-kind-undo", json!({})))
        .await;
    assert_eq!(read_cue().kind, MarkerKind::Cue);
}
