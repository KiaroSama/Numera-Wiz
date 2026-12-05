//! Verify live paging through the registered owner dispatcher without durable project changes.
use super::*;
use nw_domain::{
    time::{Rational, TimeRange},
    viewport::{
        self, Ack, Attachment, Detach, Detached, HeightDirection, Page, ResizeTracks, State,
    },
};

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    let project_revision = read.header().revision;
    drop(read);
    let original_history = fixture.history_hash();
    let clip: Clip = fixture.entity(&fixture.clips[0]).payload("clip").unwrap();
    let seconds = |n| Rational::new(n, 1).unwrap();
    let range = TimeRange {
        start: seconds(1),
        end: seconds(3),
    };
    let mut open = Request::query(
        viewport::OPEN,
        json!({
            "sequence_id":clip.sequence_id,"project_revision":project_revision,
            "range":range,"viewport_width":400,
        }),
    );
    open.project = Some(ProjectRef {
        id: fixture.project.to_string(),
        expected_revision: None,
    });
    let state: State = commands::parse(send(&fixture, open).await).unwrap();
    assert_eq!(state.range, range);
    assert_ne!(state.session_generation, Revision(0));
    let target = json!({"session_id":state.session_id});
    let other_view = fixture
        .service
        .dispatch(
            Context {
                principal: "outside-viewport-fixture".into(),
                profile: None,
            },
            Request::query(viewport::INSPECT, target.clone()),
        )
        .await;
    assert!(!other_view.ok && other_view.result.is_none());
    let first: Attachment =
        commands::parse(send(&fixture, Request::query(viewport::ATTACH, target.clone())).await)
            .unwrap();
    let other: Attachment =
        commands::parse(send(&fixture, Request::query(viewport::ATTACH, target.clone())).await)
            .unwrap();
    assert_ne!(first.control_stream_id, other.control_stream_id);
    let data = |attachment: &Attachment, n, direction| Page {
        session_id: state.session_id.clone(),
        session_generation: state.session_generation,
        expected_session_revision: Revision(0),
        control_stream_id: attachment.control_stream_id.clone(),
        control_sequence: Revision(n),
        sequence_id: state.sequence_id.clone(),
        action: viewport::Action::Page,
        direction,
        viewport_width: 400,
        time_scale: state.time_scale,
    };
    let request = |input: &Page| Request::query(viewport::PAGE, json!(input));
    let moved = data(&first, 1, 1);
    let applied = send(&fixture, request(&moved)).await;
    assert_eq!(
        send(&fixture, request(&moved)).await,
        applied,
        "A lost acknowledgement must not move a second time"
    );
    let ack: Ack = commands::parse(applied).unwrap();
    assert_eq!(ack.applied_control_sequence, Revision(1));
    assert_eq!(ack.state.session_revision, Revision(1));
    assert_eq!(
        ack.state.range,
        TimeRange {
            start: seconds(3),
            end: seconds(5)
        }
    );
    rejected(
        &fixture,
        request(&data(&first, 1, -1)),
        "SESSION_CONTROL_CONFLICT",
    )
    .await;
    rejected(
        &fixture,
        request(&data(&other, 1, -1)),
        "SESSION_REVISION_CONFLICT",
    )
    .await;
    let mut previous = data(&other, 1, -1);
    previous.expected_session_revision = ack.state.session_revision;
    let ack: Ack = commands::parse(send(&fixture, request(&previous)).await).unwrap();
    assert_eq!(ack.state.range, range);
    let mut clamped = data(&other, 2, -1);
    clamped.expected_session_revision = ack.state.session_revision;
    let first_page: Ack = commands::parse(send(&fixture, request(&clamped)).await).unwrap();
    assert_eq!(
        first_page.state.range,
        TimeRange {
            start: seconds(0),
            end: seconds(2)
        }
    );
    assert_eq!(
        send(&fixture, Request::query(viewport::INSPECT, target.clone())).await,
        json!(first_page.state)
    );
    let mut impostor = clamped.clone();
    impostor.session_generation = Revision(0);
    rejected(&fixture, request(&impostor), "SESSION_CONTROL_CONFLICT").await;

    let height = |n, expected, media_kind, direction| ResizeTracks {
        session_id: state.session_id.clone(),
        session_generation: state.session_generation,
        expected_session_revision: expected,
        control_stream_id: other.control_stream_id.clone(),
        control_sequence: Revision(n),
        sequence_id: state.sequence_id.clone(),
        media_kind,
        direction,
    };
    let resize = |input: &ResizeTracks| Request::query(viewport::TRACK_HEIGHTS, json!(input));
    let higher = height(
        3,
        first_page.state.session_revision,
        TrackKind::Video,
        HeightDirection::Increase,
    );
    let higher_ack = send(&fixture, resize(&higher)).await;
    assert_eq!(send(&fixture, resize(&higher)).await, higher_ack);
    let higher_ack: Ack = commands::parse(higher_ack).unwrap();
    assert_eq!(higher_ack.state.range, first_page.state.range);
    assert_eq!(higher_ack.state.track_heights.video, 44);
    assert_eq!(
        higher_ack.state.track_heights.audio,
        viewport::DEFAULT_TRACK_HEIGHT
    );
    assert_eq!(
        higher_ack.state.session_revision,
        first_page.state.session_revision.next().unwrap()
    );
    let mut stale_page = data(&first, 2, 1);
    stale_page.expected_session_revision = first_page.state.session_revision;
    rejected(&fixture, request(&stale_page), "SESSION_REVISION_CONFLICT").await;
    let wrong = height(
        3,
        first_page.state.session_revision,
        TrackKind::Audio,
        HeightDirection::Increase,
    );
    rejected(&fixture, resize(&wrong), "SESSION_CONTROL_CONFLICT").await;
    let lower = height(
        4,
        higher_ack.state.session_revision,
        TrackKind::Audio,
        HeightDirection::Decrease,
    );
    let lower_ack: Ack = commands::parse(send(&fixture, resize(&lower)).await).unwrap();
    assert_eq!(lower_ack.state.track_heights.audio, 24);
    let at_bound = height(
        5,
        lower_ack.state.session_revision,
        TrackKind::Audio,
        HeightDirection::Decrease,
    );
    let at_bound: Ack = commands::parse(send(&fixture, resize(&at_bound)).await).unwrap();
    assert_eq!(at_bound.applied_control_sequence, Revision(5));
    assert_eq!(at_bound.state, lower_ack.state);

    let detach = Detach {
        session_id: state.session_id.clone(),
        session_generation: state.session_generation,
        sequence_id: state.sequence_id.clone(),
        control_stream_id: first.control_stream_id.clone(),
    };
    let detach_request = |input: &Detach| Request::query(viewport::DETACH, json!(input));
    let mut profile = Request::query(
        "access.profiles.put",
        json!({"name":"viewport-reader","expected_revision":null,"enabled":true,
            "mode":"operate","owned_object_access":false,"allowed_command_ids":[viewport::DETACH],
            "object_grants":[{"kind":"project","id":fixture.project,"actions":["read"]}],
            "read_roots":[],"write_roots":[]}),
    );
    profile.replay_scope = Some(fixture.scope.clone());
    profile.idempotency_key = Some("viewport-reader-profile".into());
    let configured = fixture
        .service
        .dispatch(fixture.context.clone(), profile)
        .await;
    assert!(configured.ok, "{:?}", configured.error);
    let outside = fixture.service.profile_context("viewport-reader").unwrap();
    let denied = fixture
        .service
        .dispatch(outside, detach_request(&detach))
        .await;
    assert_eq!(denied.error.unwrap().code, "SESSION_UNAVAILABLE");

    let other_clip: Clip = fixture.entity(&fixture.clips[3]).payload("clip").unwrap();
    for incorrect in [
        Detach {
            session_generation: Revision(0),
            ..detach.clone()
        },
        Detach {
            sequence_id: other_clip.sequence_id,
            ..detach.clone()
        },
    ] {
        rejected(
            &fixture,
            detach_request(&incorrect),
            "SESSION_CONTROL_CONFLICT",
        )
        .await;
    }
    for _ in 0..6 {
        send(&fixture, Request::query(viewport::ATTACH, target.clone())).await;
    }
    rejected(
        &fixture,
        Request::query(viewport::ATTACH, target.clone()),
        "RESOURCE_LIMIT",
    )
    .await;
    let released: Detached =
        commands::parse(send(&fixture, detach_request(&detach)).await).unwrap();
    assert_eq!(released.controller, detach);
    assert!(released.released);
    let repeated: Detached =
        commands::parse(send(&fixture, detach_request(&detach)).await).unwrap();
    assert!(!repeated.released);
    let replacement: Attachment =
        commands::parse(send(&fixture, Request::query(viewport::ATTACH, target)).await).unwrap();
    assert_ne!(replacement.control_stream_id, first.control_stream_id);
    assert_eq!(replacement.state, at_bound.state);
    rejected(&fixture, request(&moved), "SESSION_CONTROL_CONFLICT").await;
    assert_eq!(
        send(&fixture, request(&clamped)).await,
        json!(first_page),
        "A different controller's acknowledgement survives detach"
    );

    let current_project_revision = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap()
        .header()
        .revision;
    assert_eq!(current_project_revision, project_revision);
    assert_eq!(fixture.history_hash(), original_history);
}

async fn send(fixture: &Fixture, request: Request) -> Value {
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert!(response.ok, "{:?}", response.error);
    assert!(response.receipt_id.is_none());
    response.result.unwrap()
}

async fn rejected(fixture: &Fixture, request: Request, expected: &str) {
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert!(!response.ok && response.receipt_id.is_none());
    assert_eq!(response.error.unwrap().code, expected);
}
