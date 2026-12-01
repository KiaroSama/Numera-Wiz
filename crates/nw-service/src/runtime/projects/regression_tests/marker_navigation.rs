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
}
