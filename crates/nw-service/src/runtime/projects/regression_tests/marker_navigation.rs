//! Exercise actual index rows and authorization through the public marker query.
use super::*;
use nw_domain::{projects::marker_navigation as model, time::Rational};

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let sequence_for = |index: usize| {
        fixture
            .entity(&fixture.clips[index])
            .payload::<Clip>("clip")
            .unwrap()
            .sequence_id
    };
    let sequence = sequence_for(0);
    let other = sequence_for(3);
    assert_ne!(sequence, other);

    let mut ids = Vec::new();
    for (offset, selected, ticks, length) in [
        (0, &sequence, 1, 16),
        (1, &sequence, 1, 0),
        (2, &sequence, 4, 0),
        (3, &sequence, 7, 0),
        (4, &sequence, 7, 0),
        (5, &other, 2, 0),
        (6, &other, 6, 0),
    ] {
        let marker = fixture
            .accept(fixture.request(
                "markers.place",
                &format!("navigate-marker-{offset}"),
                json!({
                    "sequence_id": selected, "name":format!("Marker {offset}"), "color":"blue",
                    "at":Rational::new(ticks,4).unwrap(), "length":Rational::new(length,4).unwrap(),
                }),
            ))
            .await;
        ids.push(EntityId::parse(marker["created"]["marker_id"].as_str().unwrap()).unwrap());
    }
    ids[..2].sort();
    ids[3..5].sort();
    let revision_now = || {
        fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap()
            .header()
            .revision
    };
    let revision = revision_now();
    let before = fixture.history_hash();
    let make = |at, direction, id: &EntityId, revision| {
        let mut request = Request::query(
            model::COMMAND,
            json!({
                "sequence_id":id, "revision":revision, "at":at, "direction":direction
            }),
        );
        request.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        request
    };

    use model::Direction::{Next, Previous};
    for (num, den, direction, id, expected) in [
        (1, 1, Previous, &sequence, Some((&ids[1], 1))),
        (1, 1, Next, &sequence, Some((&ids[3], 7))),
        (3, 8, Previous, &sequence, Some((&ids[1], 1))),
        (3, 8, Next, &sequence, Some((&ids[2], 4))),
        (7, 4, Next, &sequence, None),
        (1, 4, Previous, &sequence, None),
        (0, 1, Previous, &sequence, None),
        (i64::MAX, 1, Next, &sequence, None),
        (i64::MAX, 1, Previous, &sequence, Some((&ids[4], 7))),
        (1, 1, Next, &other, Some((&ids[6], 6))),
    ] {
        let at = Rational::new(num, den).unwrap();
        let request = make(at, direction, id, revision);
        let response = fixture
            .service
            .dispatch(fixture.context.clone(), request)
            .await;
        assert!(response.ok, "{:?}", response.error);
        assert!(response.receipt_id.is_none());
        let target = expected
            .map(|(marker, ticks)| json!({"id":marker,"at":Rational::new(ticks,4).unwrap()}));
        assert_eq!(
            response.result.unwrap(),
            json!({
                "project_id":fixture.project,"selection":{"sequence_id":id,"revision":revision,
                "at":at,"direction":direction},"frame_rate":{"num":"4","den":"1"},"marker":target
            })
        );
    }
    let fresh = || make(Rational::ZERO, Next, &sequence, revision);
    let stale = make(Rational::ZERO, Next, &sequence, Revision(revision.0 - 1));
    let negative = make(Rational::new(-1, 4).unwrap(), Next, &sequence, revision);
    for (context, request, code) in [
        (fixture.context.clone(), stale, "STALE_REVISION"),
        (fixture.context.clone(), negative, "VALIDATION_ERROR"),
        (
            fixture.service.profile_context("agent").unwrap(),
            fresh(),
            "PERMISSION_DENIED",
        ),
        (
            fixture.service.profile_context("browser").unwrap(),
            fresh(),
            "OBJECT_NOT_FOUND",
        ),
    ] {
        let rejected = fixture.service.dispatch(context, request).await;
        assert!(!rejected.ok);
        assert!(rejected.receipt_id.is_none());
        assert_eq!(rejected.error.unwrap().code, code);
    }
    assert_eq!(revision_now(), revision);
    assert_eq!(fixture.history_hash(), before);
    exercise_marker_snapshot_tickets(&fixture, &sequence, revision, [&ids[0], &ids[1]]).await;
}

async fn exercise_marker_snapshot_tickets(
    fixture: &Fixture,
    sequence: &EntityId,
    revision: Revision,
    tied_markers: [&EntityId; 2],
) {
    let dispatch = |request: Request| {
        let request_id = request.request_id.clone();
        fixture
            .service
            .dispatch_sync(fixture.context.clone(), request, CancellationToken::new())
            .unwrap_or_else(|error| Response::error(&request_id, error))
    };
    let inspect = |params| {
        let mut request = Request::query("sequences.inspect", params);
        request.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        dispatch(request)
    };
    let page = |projection: &str, revision: Revision, limit: usize, cursor: Option<&str>| {
        json!({
            "projection":projection, "sequence_id":sequence, "revision":revision,
            "limit":limit, "cursor":cursor,
        })
    };
    let marker_page = |revision: Revision, limit: usize, cursor: Option<&str>| {
        let mut params = page("marker_page", revision, limit, cursor);
        params["marker_snapshot"] = json!(true);
        params
    };
    let view = |response: Response| {
        assert!(response.ok, "{response:?}");
        assert!(response.receipt_id.is_none());
        response.result.unwrap()
    };
    let rejected = |response: Response, code: &str| {
        assert!(!response.ok, "{response:?}");
        assert!(response.receipt_id.is_none());
        assert_eq!(response.error.unwrap().code, code);
    };
    let retire = |id: &Value| {
        let catalog = view(dispatch(Request::query(
            "projects.list",
            json!({"limit":64,"replace_snapshot":id}),
        )));
        assert!(catalog["next_cursor"].is_null());
    };

    let ordinary = view(inspect(page("track_page", revision, 1, None)));
    for limit in 2..=8 {
        let bound = view(inspect(page("track_page", revision, limit, None)));
        assert_eq!(bound["snapshot_id"], ordinary["snapshot_id"]);
    }
    rejected(
        inspect(page("track_page", revision, 9, None)),
        "RESOURCE_LIMIT",
    );
    rejected(
        inspect(page("marker_page", revision, 1, None)),
        "RESOURCE_LIMIT",
    );
    for (field, value) in [
        ("revision", Value::Null),
        ("projection", json!("track_page")),
    ] {
        let mut invalid = marker_page(revision, 1, None);
        invalid[field] = value;
        rejected(inspect(invalid), "VALIDATION_ERROR");
    }

    let first = view(inspect(marker_page(revision, 1, None)));
    let second = view(inspect(marker_page(revision, 2, None)));
    let third = view(inspect(marker_page(revision, 3, None)));
    assert_ne!(first["snapshot_id"], ordinary["snapshot_id"]);
    assert_ne!(second["snapshot_id"], ordinary["snapshot_id"]);
    assert_ne!(third["snapshot_id"], ordinary["snapshot_id"]);
    assert_ne!(first["snapshot_id"], second["snapshot_id"]);
    assert_ne!(first["snapshot_id"], third["snapshot_id"]);
    assert_ne!(second["snapshot_id"], third["snapshot_id"]);
    rejected(inspect(marker_page(revision, 4, None)), "RESOURCE_LIMIT");
    let repeated = view(inspect(marker_page(revision, 1, None)));
    assert_eq!(repeated, first);
    let cursor = first["next_cursor"].as_str().unwrap();
    let retained = view(inspect(marker_page(revision, 1, Some(cursor))));
    assert_eq!(retained["snapshot_id"], first["snapshot_id"]);
    for (page, expected) in [(&first, tied_markers[0]), (&retained, tied_markers[1])] {
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], json!(expected));
        assert_eq!(items[0]["at"], json!(Rational::new(1, 4).unwrap()));
    }
    rejected(
        inspect(marker_page(revision, 2, Some(cursor))),
        "SNAPSHOT_EXPIRED",
    );
    rejected(
        inspect(page("marker_page", revision, 1, Some(cursor))),
        "SNAPSHOT_EXPIRED",
    );
    let changed_cursor = format!("{cursor}x");
    rejected(
        inspect(marker_page(revision, 1, Some(&changed_cursor))),
        "SNAPSHOT_EXPIRED",
    );

    let third_cursor = third["next_cursor"].as_str().unwrap();
    let before_replacement = view(inspect(marker_page(revision, 3, Some(third_cursor))));
    let mut missing = marker_page(revision, 4, None);
    missing["sequence_id"] = json!(Uuid::new_v4().to_string());
    missing["replace_snapshot"] = third["snapshot_id"].clone();
    rejected(inspect(missing), "OBJECT_NOT_FOUND");
    assert_eq!(
        view(inspect(marker_page(revision, 3, Some(third_cursor)))),
        before_replacement
    );

    let mut wrong_class = marker_page(revision, 4, None);
    wrong_class["replace_snapshot"] = ordinary["snapshot_id"].clone();
    rejected(inspect(wrong_class), "RESOURCE_LIMIT");

    let mut replace_third = marker_page(revision, 3, None);
    replace_third["replace_snapshot"] = third["snapshot_id"].clone();
    let successor = view(inspect(replace_third));
    assert_ne!(successor["snapshot_id"], third["snapshot_id"]);
    rejected(
        inspect(marker_page(revision, 3, Some(third_cursor))),
        "SNAPSHOT_EXPIRED",
    );
    let successor_cursor = successor["next_cursor"].as_str().unwrap();
    assert_eq!(
        view(inspect(marker_page(revision, 3, Some(successor_cursor))))["snapshot_id"],
        successor["snapshot_id"]
    );
    rejected(inspect(marker_page(revision, 4, None)), "RESOURCE_LIMIT");

    let mut reuse_second = marker_page(revision, 2, None);
    reuse_second["replace_snapshot"] = successor["snapshot_id"].clone();
    assert_eq!(view(inspect(reuse_second)), second);
    rejected(
        inspect(marker_page(revision, 3, Some(successor_cursor))),
        "SNAPSHOT_EXPIRED",
    );
    let placed = fixture
        .accept(fixture.request(
            "markers.place",
            "latest-marker-snapshot",
            json!({
                "sequence_id":sequence,"name":"New earliest marker","color":"blue",
                "at":Rational::ZERO,"length":Rational::ZERO,
            }),
        ))
        .await;
    let current = Revision(revision.0 + 1);
    assert_eq!(placed["revision"], json!(current));
    rejected(
        inspect(marker_page(revision, 1, None)),
        "REVISION_NOT_RETAINED",
    );
    rejected(
        inspect(marker_page(current, 1, Some(cursor))),
        "SNAPSHOT_EXPIRED",
    );
    let mut expected = retained;
    expected["authorization"]["observed_project_revision"] = json!(current);
    assert_eq!(
        view(inspect(marker_page(revision, 1, Some(cursor)))),
        expected
    );
    let latest = view(inspect(marker_page(current, 1, None)));
    assert_ne!(latest["snapshot_id"], first["snapshot_id"]);
    assert_eq!(latest["project_revision"], json!(current));
    assert_eq!(latest["items"][0]["id"], placed["created"]["marker_id"]);

    retire(&first["snapshot_id"]);
    rejected(
        inspect(marker_page(revision, 1, Some(cursor))),
        "SNAPSHOT_EXPIRED",
    );
    let ordinary_cursor = ordinary["next_cursor"].as_str().unwrap();
    let continued = view(inspect(page(
        "track_page",
        revision,
        1,
        Some(ordinary_cursor),
    )));
    assert_eq!(continued["snapshot_id"], ordinary["snapshot_id"]);
}
