//! Check cancellation at the authorized delivery boundary and each capture cap.
use super::*;
use nw_domain::{access::ObjectGrant, preview::ProgramPreviewResolution};
use std::task::{Context as PollContext, Waker};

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
        handoff_generation: None,
    };
    assert!(send.try_send(BrowserMp4Part::Fragment(vec![1])).is_ok());
    let Some(BrowserMp4Part::Fragment(buffered)) = transfer.next_part().await.unwrap() else {
        panic!("Expected the first program fragment");
    };
    {
        let publication = service.mutation.lock().unwrap();
        service
            .advance_program_project_generation(&publication)
            .unwrap();
    }
    let retained = transfer
        .try_handoff(
            buffered,
            |_| -> Result<std::result::Result<usize, Vec<u8>>> {
                panic!("An old capture generation must not hand off media");
            },
        )
        .unwrap()
        .unwrap_err();
    assert_eq!(retained, [1]);
    transfer.authorize_handoff().await.unwrap();
    assert_eq!(
        transfer
            .try_handoff(retained, |part| Ok(Ok(part.len())))
            .unwrap(),
        Ok(1)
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

    let waiting_request = timeline.clone();
    let timeline_cancel = CancellationToken::new();
    let shared = service.clone();
    let context = owner.clone();
    let caller = timeline_cancel.clone();
    let (contended, contention) = tokio::sync::oneshot::channel();
    let first_wait = Mutex::new(Some(contended));
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        if let Some(observed) = first_wait.lock().unwrap().take() {
            let _ = observed.send(());
        }
    }));
    let frame = tokio::task::spawn_blocking(move || {
        let input = commands::parse(waiting_request.params.clone()).unwrap();
        shared.timeline_frame(&context, &waiting_request, input, caller)
    });
    let contended = tokio::time::timeout(Duration::from_secs(2), contention).await;
    timeline_cancel.cancel();
    let cancelled_frame = tokio::time::timeout(Duration::from_secs(2), frame).await;
    *service.preflight_hook.lock().unwrap() = None;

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
    contended.unwrap().unwrap();
    let wait_error = cancelled_frame.unwrap().unwrap().unwrap_err();
    assert_eq!(wait_error.code, "CANCELLED");
    assert_eq!(wait_error.message, "Media delivery stopped");

    let shared = service.clone();
    let context = owner.clone();
    let late_error = tokio::time::timeout(
        Duration::from_secs(2),
        tokio::task::spawn_blocking(move || {
            let input = commands::parse(timeline.params.clone()).unwrap();
            let project = &timeline.project.as_ref().unwrap().id;
            let cancel = CancellationToken::new();
            let error = shared
                .timeline_frame_delivery_for_test(&context, project, input, cancel.clone(), || {
                    assert!(matches!(
                        shared.mutation.try_lock(),
                        Err(std::sync::TryLockError::WouldBlock)
                    ));
                    assert!(!cancel.is_cancelled());
                    cancel.cancel();
                })
                .unwrap_err();
            let control_input = commands::parse(timeline.params.clone()).unwrap();
            let control = shared
                .timeline_frame(&context, &timeline, control_input, CancellationToken::new())
                .unwrap();
            assert!(!control.rgba_base64.is_empty());
            error
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(late_error.code, "CANCELLED");
    assert_eq!(
        late_error.message,
        "Timeline preview cancelled before delivery"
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
    withheld_segments_stay_unavailable(service, &owner, &authority).await;
    scoped_source_generation_fences_direct_bytes(service, &owner).await;
    program_delivery_grants(service, project, selection, authority).await;
}

async fn scoped_source_generation_fences_direct_bytes(service: &Arc<Service>, owner: &Context) {
    let directory = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(directory.path()).unwrap();
    let source = root.join("source-preview-fixture.mkv");
    std::fs::write(&source, b"Retained source custody fixture").unwrap();
    let cancel = CancellationToken::new();
    let identity = files::identity(&source, &cancel).unwrap();
    let profile_key = "profile/source-delivery-fixture";
    let mut policy: AccessProfile = service.store.get("profile/browser").unwrap().unwrap();
    policy.id = "source-delivery-fixture".into();
    policy.name = policy.id.clone();
    policy.principal = policy.id.clone();
    policy.owned_object_access = true;
    policy.object_grants.clear();
    policy.read_roots = vec![root.to_str().unwrap().into()];
    policy.write_roots.clear();
    policy.allowed_command_ids = [SOURCE_COMMAND.into()].into();
    service.store.put(profile_key, &policy).unwrap();
    let context = service.profile_context(&policy.id).unwrap();
    let asset = Asset {
        id: Uuid::new_v4().to_string(),
        creator: context.principal.clone(),
        source_object: Some(files::source_object(&source).unwrap()),
        display_name: "source-preview-fixture.mkv".into(),
        identity,
        probe: serde_json::from_value(json!({"streams":[],"format":"fixture-only",
            "global_tags":{},"chapters":[],"verification_scope":"lease-only"}))
        .unwrap(),
    };
    let asset_key = named("asset", &asset.id).unwrap();
    service.store.put(&asset_key, &asset).unwrap();
    let authority = SegmentAuthority::Source {
        asset_id: asset.id,
        sha256: asset.identity.sha256,
        stamp: Arc::new(files::SourceStamp::capture_resolved(&source).unwrap()),
    };
    let id = service
        .retain_browser_segment(&context, fixture_segment(), authority)
        .unwrap()
        .segment_id;
    assert_eq!(
        service
            .browser_segment_bytes_cancellable(&context, &id, &cancel)
            .unwrap()
            .bytes,
        [1, 2]
    );
    let prepared = service
        .prepare_browser_segment_delivery(&context, &id, &cancel)
        .unwrap();
    let scope = service
        .store
        .issue_scope(&owner.principal, nw_platform::epoch_seconds())
        .unwrap();
    let mut update = Request::query(
        "access.profiles.update",
        json!({
            "name":policy.id,"expected_revision":policy.revision,"enabled":true,
            "client_sessions":policy.client_sessions,"mode":policy.mode,"owned_object_access":policy.owned_object_access,
            "allowed_command_ids":["commands.list"],"object_grants":policy.object_grants,
            "read_roots":policy.read_roots,"write_roots":policy.write_roots,
        }),
    );
    update.request_id = "browser-direct-source-revoke".into();
    update.idempotency_key = Some(update.request_id.clone());
    update.replay_scope = Some(scope);
    let result = service.dispatch(owner.clone(), update).await;
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(
        service
            .finish_browser_segment_bytes(&context, &id, &cancel, prepared)
            .err()
            .unwrap()
            .code,
        "PERMISSION_DENIED"
    );
    assert_eq!(
        service
            .browser_segment_bytes_cancellable(&context, &id, &cancel)
            .err()
            .unwrap()
            .code,
        "PERMISSION_DENIED"
    );
    assert!(
        service
            .browser_segments
            .lock()
            .unwrap()
            .remove(&id)
            .is_some()
    );
    service.store.remove(&asset_key).unwrap();
    service.store.remove(profile_key).unwrap();
}

async fn withheld_segments_stay_unavailable(
    service: &Arc<Service>,
    context: &Context,
    authority: &SegmentAuthority,
) {
    for (evict, cancel_delivery) in [(false, false), (true, false), (false, true)] {
        let retained = service
            .retain_browser_segment(context, fixture_segment(), authority.clone())
            .unwrap();
        let id = retained.segment_id;
        assert_eq!(
            service.browser_segment_bytes(context, &id).unwrap().bytes,
            [1, 2]
        );
        let (locked, ready) = tokio::sync::oneshot::channel();
        let (release, released) = std::sync::mpsc::channel();
        let shared = service.clone();
        let holder = tokio::task::spawn_blocking(move || {
            let _publication = shared.mutation.lock().unwrap();
            locked.send(()).unwrap();
            released.recv().unwrap();
        });
        tokio::time::timeout(Duration::from_secs(2), ready)
            .await
            .unwrap()
            .unwrap();
        let (captured, capture) = tokio::sync::oneshot::channel();
        let shared = service.clone();
        let context = context.clone();
        let requested_id = id.clone();
        let cancel = CancellationToken::new();
        let worker_cancel = cancel.clone();
        let mut reader = tokio::task::spawn_blocking(move || {
            shared.prepare_browser_segment_observing(
                &context,
                &requested_id,
                &worker_cancel,
                || captured.send(()).unwrap(),
            )
        });
        tokio::time::timeout(Duration::from_secs(2), capture)
            .await
            .expect("Delivery must capture its lease while publication is locked")
            .unwrap();
        let cancelled = if cancel_delivery {
            cancel.cancel();
            Some(tokio::time::timeout(Duration::from_secs(2), &mut reader).await)
        } else {
            let mut segments = service.browser_segments.lock().unwrap();
            if evict {
                assert!(segments.remove(&id).is_some());
            } else {
                segments.get_mut(&id).unwrap().expires = Instant::now();
            }
            None
        };
        release.send(()).unwrap();
        holder.await.unwrap();
        let result = match cancelled {
            Some(result) => {
                result.expect("Cancelled delivery must finish before publication releases its lock")
            }
            None => tokio::time::timeout(Duration::from_secs(2), reader)
                .await
                .unwrap(),
        }
        .unwrap();
        let expected = if cancel_delivery {
            "CANCELLED"
        } else {
            "OBJECT_NOT_FOUND"
        };
        assert_eq!(result.err().unwrap().code, expected);
    }

    for evict in [false, true] {
        let retained = service
            .retain_browser_segment(context, fixture_segment(), authority.clone())
            .unwrap();
        let id = retained.segment_id;
        let prepared = service
            .prepare_browser_segment_delivery(context, &id, &CancellationToken::new())
            .unwrap();
        assert_eq!(
            service
                .try_handoff_browser_segment(context, &id, &prepared, || Ok(Some(2)))
                .unwrap(),
            Some(prepared.bytes().len()),
        );
        {
            let mut segments = service.browser_segments.lock().unwrap();
            if evict {
                assert!(segments.remove(&id).is_some());
            } else {
                segments.get_mut(&id).unwrap().expires = Instant::now();
            }
        }
        let error = service
            .try_handoff_browser_segment::<()>(context, &id, &prepared, || {
                panic!("An invalidated prepared segment reached the callback")
            })
            .unwrap_err();
        assert_eq!(error.code, "OBJECT_NOT_FOUND");
    }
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
    assert!(manifest.request.selection.resolution.is_compact());
    let mut hd_selection = selection.clone();
    hd_selection.resolution = ProgramPreviewResolution::Hd720p;
    let hd_manifest = service
        .browser_playback_manifest(&context, project, hd_selection.clone())
        .unwrap();
    assert_eq!(hd_manifest.request.selection, hd_selection);
    hd_selection.range.end = hd_selection
        .range
        .start
        .checked_add(Rational::new(3, 1).unwrap())
        .unwrap();
    assert_eq!(
        service
            .browser_playback_manifest(&context, project, hd_selection.clone())
            .err()
            .unwrap()
            .code,
        "RESOURCE_LIMIT"
    );
    let overlong = ProgramPlaybackRequest {
        project_id: hd_manifest.request.project_id,
        selection: hd_selection,
    };
    let refused = tokio::time::timeout(
        Duration::from_secs(2),
        service.open_browser_program(context.clone(), overlong, CancellationToken::new()),
    )
    .await
    .unwrap();
    assert_eq!(refused.err().unwrap().code, "RESOURCE_LIMIT");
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

    let elapsed = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let clock = elapsed.clone();
    let started = Instant::now();
    let mut expiry_transfer = BrowserProgramTransfer {
        service: service.clone(),
        context: context.clone(),
        authority: authority.clone(),
        receive: tokio::sync::mpsc::channel(1).1,
        worker: None,
        cancel: CancellationToken::new(),
        monitored: false,
        handoff_generation: None,
    };
    let expiry_binding = [7; 32];
    let mut expiry = expiry_transfer
        .begin_monitor_with_clock(expiry_binding, CancellationToken::new(), move || {
            started + Duration::from_millis(clock.load(std::sync::atomic::Ordering::SeqCst))
        })
        .unwrap();
    expiry.delivered().unwrap();
    service
        .refresh_program_monitor(expiry.id(), &context, expiry_binding)
        .unwrap();
    elapsed.store(3999, std::sync::atomic::Ordering::SeqCst);
    service
        .refresh_program_monitor(expiry.id(), &context, expiry_binding)
        .unwrap();
    elapsed.store(7999, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        service
            .refresh_program_monitor(expiry.id(), &context, expiry_binding)
            .unwrap_err()
            .code,
        "OBJECT_NOT_FOUND"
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
        handoff_generation: None,
    };
    let token = service.credential(profile).unwrap();
    let transport = service
        .authenticate_artifact_frame(&token, None, &context)
        .unwrap();
    assert!(send.try_send(BrowserMp4Part::Fragment(vec![1])).is_ok());
    let Some(BrowserMp4Part::Fragment(buffered)) = transfer.next_part().await.unwrap() else {
        panic!("Expected the previously admitted fragment");
    };
    assert_eq!(buffered, [1]);
    assert_eq!(
        transfer
            .try_handoff(buffered.clone(), |part| {
                service.try_handoff_artifact_frame(&transport, part, |bytes| bytes.len())
            })
            .unwrap(),
        Ok(1)
    );
    transfer.authorize_handoff().await.unwrap();
    let binding = [9; 32];
    let mut monitor = transfer
        .begin_monitor(binding, CancellationToken::new())
        .unwrap();
    assert_eq!(
        service
            .refresh_program_monitor(monitor.id(), &context, binding)
            .unwrap_err()
            .code,
        "OBJECT_NOT_FOUND"
    );
    monitor.delivered().unwrap();
    assert_eq!(monitor.delivered().unwrap_err().code, "OBJECT_NOT_FOUND");
    assert_eq!(
        service
            .refresh_program_monitor(monitor.id(), &context, [8; 32])
            .unwrap_err()
            .code,
        "OBJECT_NOT_FOUND"
    );
    service
        .refresh_program_monitor(monitor.id(), &context, binding)
        .unwrap();

    let owner = service.owner();
    let scope = service
        .store
        .issue_scope(&owner.principal, nw_platform::epoch_seconds())
        .unwrap();
    let mut update = Request::query(
        "access.profiles.update",
        json!({"name":profile,"expected_revision":policy.revision,"enabled":true,
            "client_sessions":policy.client_sessions,"mode":policy.mode,
            "owned_object_access":policy.owned_object_access,
            "allowed_command_ids":[PROGRAM_SEGMENT_COMMAND],"object_grants":policy.object_grants,
            "read_roots":policy.read_roots,"write_roots":policy.write_roots}),
    );
    update.request_id = "browser-program-revoke-playback".into();
    update.idempotency_key = Some(update.request_id.clone());
    update.replay_scope = Some(scope);
    let updated = service.dispatch(owner, update).await;
    assert!(updated.ok, "{:?}", updated.error);
    // A current transport grant must not mask a withdrawn Program permission.
    let current_transport = service
        .authenticate_artifact_frame(&token, None, &context)
        .unwrap();
    let refused_fragment = transfer
        .try_handoff(buffered, |part| {
            service.try_handoff_artifact_frame(&current_transport, part, |_| -> usize {
                panic!("A buffered fragment crossed a revoked program policy")
            })
        })
        .unwrap()
        .unwrap_err();
    assert_eq!(refused_fragment, [1]);
    assert_eq!(
        transfer.authorize_handoff().await.unwrap_err().code,
        "PERMISSION_DENIED"
    );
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
