//! Exact timeline gap results and held project read authorization.
use super::*;
use nw_domain::{
    projects::gap_navigation::{COMMAND, Direction, Input, Neighbor, nearest_gap},
    time::{Rational, TimeRange},
};

fn seconds(num: i64) -> Rational {
    Rational::new(num, 1).unwrap()
}

fn range(start: i64, end: i64) -> TimeRange {
    TimeRange {
        start: seconds(start),
        end: seconds(end),
    }
}

pub(super) async fn cases() {
    let sample = Rational::new(48_001, 48_000).unwrap();
    let mut covering = [
        range(4, 6),
        range(0, 1),
        TimeRange {
            start: seconds(1),
            end: sample,
        },
        range(4, 5),
    ];
    let expected = TimeRange {
        start: sample,
        end: seconds(4),
    };
    assert_eq!(
        nearest_gap(&mut covering, seconds(1), Direction::Next).unwrap(),
        Some(expected)
    );
    assert_eq!(
        nearest_gap(&mut covering, sample, Direction::Next).unwrap(),
        None
    );
    assert_eq!(
        nearest_gap(&mut covering, seconds(8), Direction::Previous).unwrap(),
        Some(expected)
    );
    assert_eq!(
        nearest_gap(&mut [], seconds(1), Direction::Previous).unwrap(),
        None
    );
    assert_eq!(
        nearest_gap(
            &mut [range(0, 1); nw_domain::media::MAX_CLIPS + 1],
            seconds(0),
            Direction::Next
        )
        .unwrap_err()
        .code,
        "RESOURCE_LIMIT"
    );

    let fixture = Fixture::new().await;
    let clip: Clip = fixture.entity(&fixture.clips[0]).payload("clip").unwrap();
    let second: Clip = fixture.entity(&fixture.clips[2]).payload("clip").unwrap();
    let other: Clip = fixture.entity(&fixture.clips[3]).payload("clip").unwrap();
    fixture
        .accept(fixture.move_request(2, 8, "navigation-second-track"))
        .await;
    fixture
        .accept(fixture.request(
            "tracks.set_enabled",
            "navigation-disabled-track",
            json!({"track_id":second.track_id,"enabled":false}),
        ))
        .await;
    let revision = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap()
        .header()
        .revision;
    let history = fixture.history_hash();
    let request = |input: &Input| {
        let mut wire = Request::query(COMMAND, json!(input));
        wire.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        wire
    };
    for (at, direction, track_id, gap) in [
        (0, Direction::Next, None, Some(range(1, 2))),
        (1, Direction::Next, None, Some(range(3, 4))),
        (4, Direction::Previous, None, Some(range(3, 4))),
        (5, Direction::Next, None, None),
        (
            0,
            Direction::Next,
            Some(clip.track_id.clone()),
            Some(range(1, 4)),
        ),
        (
            1,
            Direction::Previous,
            Some(second.track_id.clone()),
            Some(range(0, 2)),
        ),
    ] {
        let input = Input {
            sequence_id: clip.sequence_id.clone(),
            track_id,
            revision,
            at: seconds(at),
            direction,
        };
        let response = fixture
            .service
            .dispatch(fixture.context.clone(), request(&input))
            .await;
        assert!(response.ok, "{:?}", response.error);
        assert!(response.receipt_id.is_none());
        let found: Neighbor = serde_json::from_value(response.result.unwrap()).unwrap();
        assert_eq!(
            found,
            Neighbor {
                project_id: fixture.project.clone(),
                selection: input,
                gap
            }
        );
    }
    let fresh = Input {
        sequence_id: clip.sequence_id,
        track_id: None,
        revision,
        at: seconds(0),
        direction: Direction::Next,
    };
    for (context, input, code) in [
        (
            fixture.context.clone(),
            Input {
                revision: Revision(revision.0 - 1),
                ..fresh.clone()
            },
            "STALE_REVISION",
        ),
        (
            fixture.context.clone(),
            Input {
                track_id: Some(other.track_id),
                ..fresh.clone()
            },
            "VALIDATION_ERROR",
        ),
        (
            fixture.context.clone(),
            Input {
                at: seconds(-1),
                ..fresh.clone()
            },
            "VALIDATION_ERROR",
        ),
        (
            fixture.service.profile_context("agent").unwrap(),
            fresh.clone(),
            "PERMISSION_DENIED",
        ),
        (
            fixture.service.profile_context("browser").unwrap(),
            fresh.clone(),
            "OBJECT_NOT_FOUND",
        ),
    ] {
        let response = fixture.service.dispatch(context, request(&input)).await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, code);
        assert!(response.receipt_id.is_none());
    }
    assert_eq!(fixture.history_hash(), history);
    browser_grants().await;
}

async fn browser_grants() {
    use nw_domain::access::{AccessProfile, GrantsDocument};

    let fixture = Fixture::with_profile(Some("browser")).await;
    let service = &fixture.service;
    let owner = service.owner();
    let owner_scope = service
        .store
        .issue_scope_with_clock(&owner.principal, || service.clock.now())
        .unwrap();
    let inspect = || Request::query("access.profiles.inspect", json!({"name":"browser"}));
    let original = service.dispatch(owner.clone(), inspect()).await;
    assert!(original.ok, "{:?}", original.error);
    let original: AccessProfile = serde_json::from_value(original.result.unwrap()).unwrap();
    assert_eq!(original.revision, 1);
    assert_eq!(original.principal, fixture.context.principal);
    assert!(original.allows_command(COMMAND));

    let clip: Clip = fixture.entity(&fixture.clips[0]).payload("clip").unwrap();
    let revision = service
        .store
        .project_read(fixture.project.as_str())
        .unwrap()
        .header()
        .revision;
    let history = fixture.history_hash();
    let selection = Input {
        sequence_id: clip.sequence_id,
        track_id: None,
        revision,
        at: seconds(0),
        direction: Direction::Next,
    };
    let project = Some(ProjectRef {
        id: fixture.project.to_string(),
        expected_revision: None,
    });
    let mut query = Request::query(COMMAND, json!(selection));
    query.project = project.clone();
    let accepted = service
        .dispatch(fixture.context.clone(), query.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_none());
    let expected = json!(Neighbor {
        project_id: fixture.project.clone(),
        selection: selection.clone(),
        gap: Some(range(1, 4)),
    });
    assert_eq!(accepted.result, Some(expected.clone()));

    let full = GrantsDocument::from(&original);
    let mut omitted = full.clone();
    assert!(omitted.allowed_command_ids.remove(COMMAND));
    let update = |grants: GrantsDocument, expected_revision, key: &str| {
        let mut request = Request::query(
            "access.profiles.update",
            json!(grants.replace("browser".into(), expected_revision)),
        );
        request.replay_scope = Some(owner_scope.clone());
        request.idempotency_key = Some(key.into());
        request
    };

    let changed = service
        .dispatch(
            owner.clone(),
            update(omitted.clone(), 1, "omit-browser-gap"),
        )
        .await;
    assert!(changed.ok, "{:?}", changed.error);
    assert!(changed.receipt_id.is_some());
    let stored = service.dispatch(owner.clone(), inspect()).await;
    assert!(stored.ok, "{:?}", stored.error);
    let stored: AccessProfile = serde_json::from_value(stored.result.unwrap()).unwrap();
    assert_eq!(stored.revision, 2);
    assert_eq!(stored.principal, original.principal);
    assert_eq!(json!(GrantsDocument::from(&stored)), json!(omitted));

    let denied = service
        .dispatch(fixture.context.clone(), query.clone())
        .await;
    assert!(!denied.ok);
    assert!(denied.receipt_id.is_none());
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");
    let mut read = Request::query(
        "sequences.inspect",
        json!({
            "projection":"entity","sequence_id":selection.sequence_id,"revision":revision,"limit":32
        }),
    );
    read.project = project;
    let readable = service.dispatch(fixture.context.clone(), read).await;
    assert!(readable.ok, "{:?}", readable.error);

    let regranted = service
        .dispatch(owner, update(full.clone(), 2, "regrant-browser-gap"))
        .await;
    assert!(regranted.ok, "{:?}", regranted.error);
    let accepted = service.dispatch(fixture.context.clone(), query).await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_none());
    assert_eq!(accepted.result, Some(expected));
    assert_eq!(fixture.history_hash(), history);
}
