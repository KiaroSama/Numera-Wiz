//! Check cancellation at the authorized delivery boundary and each capture cap.
use super::*;
use nw_domain::access::ObjectGrant;
use std::{
    future::Future as _,
    task::{Context as PollContext, Waker},
};

pub(in crate::runtime) async fn browser_delivery_cases(
    service: &Arc<Service>,
    project: &str,
    selection: ProgramSegmentInput,
) {
    let owner = service.owner();
    let mut timeline = Request::query(
        "timeline.preview_frame",
        json!({"sequence_id":selection.sequence_id,"revision":selection.revision,"at":selection.range.start}),
    );
    timeline.project = Some(commands::ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    let capture = service
        .browser_program_capture(&owner, project, &selection)
        .unwrap();
    let originals = service
        .bind_mixed_inputs(
            &owner,
            capture.tracks.iter().flat_map(|track| &track.clips),
            &CancellationToken::new(),
        )
        .unwrap();
    let authority = SegmentAuthority::Program {
        delivery: ProgramDelivery::Playback,
        project: project.into(),
        selection: selection.clone(),
        capture_sha256: capture_fingerprint(&capture).unwrap(),
        originals: Arc::new(originals),
    };

    let (send, receive) = tokio::sync::mpsc::channel(1);
    let cancel = CancellationToken::new();
    let mut transfer = BrowserProgramTransfer {
        service: service.clone(),
        context: owner.clone(),
        authority: authority.clone(),
        receive,
        worker: None,
        cancel: cancel.clone(),
        monitored: false,
    };
    assert!(send.try_send(BrowserMp4Part::Fragment(vec![1])).is_ok());
    assert!(
        matches!(transfer.next_part().await.unwrap(), Some(BrowserMp4Part::Fragment(bytes)) if bytes == [1])
    );
    assert!(send.try_send(BrowserMp4Part::Fragment(vec![2])).is_ok());
    let (ready, held) = tokio::sync::oneshot::channel();
    let (release, released) = std::sync::mpsc::channel();
    let shared = service.clone();
    let holder = std::thread::spawn(move || {
        let _publication = shared.mutation.lock().unwrap();
        let _ = ready.send(());
        let _ = released.recv();
    });
    held.await.unwrap();
    let mut waiting = std::pin::pin!(transfer.next_part());
    let mut task = PollContext::from_waker(Waker::noop());
    let pending = waiting.as_mut().poll(&mut task).is_pending();
    cancel.cancel();
    let settled = tokio::time::timeout(Duration::from_secs(2), waiting).await;

    let timeline_cancel = CancellationToken::new();
    let shared = service.clone();
    let context = owner.clone();
    let caller = timeline_cancel.clone();
    let frame = tokio::task::spawn_blocking(move || {
        let input = commands::parse(timeline.params.clone()).unwrap();
        // Exercise the final frame gate without the dispatcher's earlier cancellation check.
        shared.timeline_frame(&context, &timeline, input, caller)
    });
    timeline_cancel.cancel();
    let cancelled_frame = tokio::time::timeout(Duration::from_secs(2), frame).await;

    let shared = service.clone();
    let expired = tokio::time::timeout(
        Duration::from_secs(2),
        tokio::task::spawn_blocking(move || {
            let started = Instant::now();
            lock_media_mutation(&shared.mutation, &CancellationToken::new(), || {
                program_time_left(started, Duration::from_millis(25)).map(|_| ())
            })
            .map(|_| ())
        }),
    )
    .await;
    release.send(()).unwrap();
    holder.join().unwrap();
    assert!(pending);
    assert_eq!(settled.unwrap().err().unwrap().code, "CANCELLED");
    assert_eq!(
        cancelled_frame.unwrap().unwrap().unwrap_err().code,
        "CANCELLED"
    );
    assert_eq!(
        expired.unwrap().unwrap().unwrap_err().code,
        "PROCESS_TIMEOUT"
    );

    let other = service.profile_context("browser").unwrap();
    let mut retained = Vec::new();
    for _ in 0..MAX_SEGMENTS {
        retained.push(
            service
                .retain_browser_segment(&other, fixture_segment(), authority.clone())
                .unwrap()
                .segment_id,
        );
    }
    assert_eq!(
        service.browser_capture_slot(&owner).err().unwrap().code,
        "RESOURCE_LIMIT"
    );
    let first = service.browser_capture_permit().unwrap();
    let second = service.browser_capture_permit().unwrap();
    assert_eq!(
        service.browser_capture_permit().err().unwrap().code,
        "RESOURCE_LIMIT"
    );
    drop((first, second));

    {
        let mut segments = service.browser_segments.lock().unwrap();
        for id in retained {
            assert!(segments.remove(&id).is_some());
        }
    }
    program_delivery_grants(service, project, selection, authority).await;
}

fn fixture_segment() -> nw_engine::BrowserSegment {
    nw_engine::BrowserSegment {
        bytes: vec![1, 2],
        initialization: 0..1,
        fragments: std::iter::once(1..2).collect(),
        mime_type: "video/mp4".into(),
    }
}

async fn program_delivery_grants(
    service: &Arc<Service>,
    project: &str,
    selection: ProgramSegmentInput,
    authority: SegmentAuthority,
) {
    let profile = "program-delivery-fixture";
    let profile_key = named("profile", profile).unwrap();
    let mut policy: AccessProfile = service.store.get("profile/browser").unwrap().unwrap();
    policy.id = profile.into();
    policy.name = profile.into();
    policy.principal = profile.into();
    policy.owned_object_access = false;
    policy.object_grants = vec![ObjectGrant {
        kind: ObjectKind::Project,
        id: project.into(),
        actions: [ObjectAction::Read].into(),
    }];
    policy.allowed_command_ids = [PROGRAM_PLAYBACK_COMMAND.into()].into();
    service.store.put(&profile_key, &policy).unwrap();
    let context = service.profile_context(profile).unwrap();

    let manifest = service
        .browser_playback_manifest(&context, project, selection.clone())
        .unwrap();
    assert_eq!(
        service
            .prepare_browser_program_segment(
                &context,
                project,
                selection,
                CancellationToken::new(),
            )
            .err()
            .unwrap()
            .code,
        "PERMISSION_DENIED"
    );
    let mut segment_authority = authority.clone();
    let SegmentAuthority::Program { delivery, .. } = &mut segment_authority else {
        unreachable!("Program delivery fixture requires program authority");
    };
    *delivery = ProgramDelivery::Segment;
    let retained = service
        .retain_browser_segment(&context, fixture_segment(), segment_authority)
        .unwrap();
    assert_eq!(
        service
            .browser_segment_bytes(&context, &retained.segment_id)
            .err()
            .unwrap()
            .code,
        "PERMISSION_DENIED"
    );

    let (send, receive) = tokio::sync::mpsc::channel(1);
    let mut transfer = BrowserProgramTransfer {
        service: service.clone(),
        context: context.clone(),
        authority,
        receive,
        worker: None,
        cancel: CancellationToken::new(),
        monitored: false,
    };
    assert!(send.try_send(BrowserMp4Part::Fragment(vec![1])).is_ok());
    assert!(matches!(
        transfer.next_part().await.unwrap(),
        Some(BrowserMp4Part::Fragment(bytes)) if bytes == [1]
    ));
    let binding = [9; 32];
    let mut monitor = transfer
        .begin_monitor(binding, CancellationToken::new())
        .unwrap();
    monitor.delivered().unwrap();
    service
        .refresh_program_monitor(monitor.id(), &context, binding)
        .unwrap();

    {
        let _publication = service.mutation.lock().unwrap();
        policy.revision += 1;
        policy.allowed_command_ids = [PROGRAM_SEGMENT_COMMAND.into()].into();
        service.store.put(&profile_key, &policy).unwrap();
    }
    assert!(send.try_send(BrowserMp4Part::Fragment(vec![2])).is_ok());
    assert_eq!(
        transfer.next_part().await.err().unwrap().code,
        "PERMISSION_DENIED"
    );
    assert_eq!(
        service
            .refresh_program_monitor(monitor.id(), &context, binding)
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );
    assert_eq!(
        service
            .refresh_program_monitor(monitor.id(), &context, binding)
            .unwrap_err()
            .code,
        "OBJECT_NOT_FOUND"
    );
    assert_eq!(
        service
            .open_browser_program(context.clone(), manifest.request, CancellationToken::new())
            .await
            .err()
            .unwrap()
            .code,
        "PERMISSION_DENIED"
    );
    assert_eq!(
        service
            .browser_segment_bytes(&context, &retained.segment_id)
            .unwrap()
            .bytes,
        [1, 2]
    );
    assert!(
        service
            .browser_segments
            .lock()
            .unwrap()
            .remove(&retained.segment_id)
            .is_some()
    );
    service.store.remove(&profile_key).unwrap();
}
