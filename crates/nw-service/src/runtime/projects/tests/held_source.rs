//! Verify held source rights, intake bounds and original video clock placement.
use super::*;

pub(in crate::runtime) async fn held_source_current_grants() {
    let mut conformance = crate::project_schema_batch(3, &[1, 2, 3, 4, 5, 6]);
    let temporary = tempfile::tempdir().unwrap();
    let file = temporary.path().join("registered-model-source.bin");
    std::fs::write(&file, b"bounded held-source test content").unwrap();
    let service = Service::open(temporary.path().join("data"), None)
        .await
        .unwrap();
    let actor = service.profile_context("browser").unwrap();
    let mut profile: AccessProfile = service.store.get("profile/browser").unwrap().unwrap();
    // Stored grants use canonical roots, as the profile command does in production.
    let grant_root = std::fs::canonicalize(temporary.path()).unwrap();
    profile.read_roots = vec![files::path_text(&grant_root).unwrap()];
    profile.revision += 1;
    service.store.put("profile/browser", &profile).unwrap();
    let cancel = CancellationToken::new();
    let identity = files::identity(&file, &cancel).unwrap();
    assert!(Path::new(&identity.path).starts_with(&grant_root));
    let asset = Asset {
        id: Uuid::new_v4().to_string(),
        creator: actor.principal.clone(),
        display_name: "Held model source".into(),
        identity,
        source_object: Some(files::source_object(&file).unwrap()),
        probe: nw_domain::records::MediaProbe {
            probe_timeout: None,
            streams: vec![nw_domain::mux::Stream {
                index: 7,
                kind: nw_domain::mux::StreamKind::Video,
                codec: "model-only".into(),
                tags: Default::default(),
                dispositions: Default::default(),
            }],
            stream_details: [(
                7,
                json!({"time_base":"1/4","start_pts":-4,"duration_ts":16}),
            )]
            .into_iter()
            .collect(),
            format: "model-only-no-decoder".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope:
                "Storage/rights fixture; real registered media is exercised by owner_media".into(),
        },
    };
    service
        .store
        .put(&format!("asset/{}", asset.id), &asset)
        .unwrap();
    let scope = service
        .store
        .issue_scope_with_clock(&actor.principal, || service.clock.now())
        .unwrap();
    let created = good(
        write(
            &service,
            &actor,
            &scope,
            None,
            "projects.create",
            "held-create",
            json!({"name":"Held source"}),
        )
        .await,
    );
    let project = created["project_id"].as_str().unwrap();
    let sequence=good(write(&service,&actor,&scope,Some((project,"0")),"sequences.create","held-sequence",json!({"name":"Sequence","settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"Video"}]})).await);
    let params = json!({"sequence_id":sequence["created"]["sequence_id"],"track_id":sequence["created"]["tracks"][0]["id"],"source":{"kind":"registered","asset_id":asset.id,"stream_index":7},"source_range":{"start":{"num":"-1","den":"1"},"end":{"num":"0","den":"1"}},"sequence_start":{"num":"0","den":"1"},"collision":"reject"});
    let weak = Arc::downgrade(&service);
    let preflight_observed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hook_observed = preflight_observed.clone();
    let mut revoked = profile.clone();
    revoked.read_roots.clear();
    revoked.revision += 1;
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        let service = weak.upgrade().unwrap();
        service.store.put("profile/browser", &revoked).unwrap();
        hook_observed.store(true, std::sync::atomic::Ordering::SeqCst);
    }));
    failed(
        write(
            &service,
            &actor,
            &scope,
            Some((project, "1")),
            "clips.place",
            "held-placement",
            params.clone(),
        )
        .await,
        "PATH_DENIED",
    );
    *service.preflight_hook.lock().unwrap() = None;
    assert!(preflight_observed.load(std::sync::atomic::Ordering::SeqCst));
    profile.revision += 2;
    service.store.put("profile/browser", &profile).unwrap();
    assert_eq!(
        service
            .store
            .project_read(project)
            .unwrap()
            .header()
            .revision,
        Revision(1)
    );
    let accepted = good(
        conformance.capture(
            1,
            "clips.place",
            write(
                &service,
                &actor,
                &scope,
                Some((project, "1")),
                "clips.place",
                "held-placement",
                params,
            )
            .await,
        ),
    );
    let source = accepted["created"]["source_id"].as_str().unwrap();
    let clip = accepted["created"]["clip_ids"][0].as_str().unwrap();
    let binding = view(
        conformance.capture(
            2,
            "projects.inspect",
            query(
                &service,
                &actor,
                project,
                "projects.inspect",
                json!({"projection":"entity","entity_id":source}),
            )
            .await,
        ),
    );
    assert_eq!(binding["entity"]["stream_index"], 7);
    assert_eq!(binding["entity"]["content_sha256"], asset.identity.sha256);
    assert!(!binding.to_string().contains(file.to_str().unwrap()));
    assert_eq!(binding["entity"]["source_clock"]["axis"], "original_pts");
    assert_eq!(
        binding["entity"]["source_clock"]["asset_origin"],
        json!({"num":"-1","den":"1"})
    );
    {
        let read = service.store.project_read(project).unwrap();
        let sequence_id = EntityId::parse(
            sequence["created"]["sequence_id"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
        .unwrap();
        let captured = nw_domain::media::capture_mixed_frame(
            &read,
            &sequence_id,
            Revision(2),
            nw_domain::time::Rational::ZERO,
        )
        .unwrap();
        let clip = &captured.tracks[0].clips[0];
        assert_eq!(clip.source_range.start, nw_domain::time::Rational::ZERO);
        assert_eq!(
            clip.editor_source_time(clip.source_range.start).unwrap(),
            nw_domain::time::Rational::new(-1, 1).unwrap()
        );
    }
    let mut different = Request::query("clips.place", json!({"bad":"changed"}));
    different.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some("1".into()),
    });
    different.replay_scope = Some(scope.clone());
    different.idempotency_key = Some("held-placement".into());
    failed(
        service.dispatch(actor.clone(), different).await,
        "IDEMPOTENCY_CONFLICT",
    );
    let slip = |num: &str, den: &str| json!({"clip_ids":[clip],"delta":{"num":num,"den":den},"link_policy":"expand"});
    failed(
        write(
            &service,
            &actor,
            &scope,
            Some((project, "2")),
            "clips.slip",
            "held-slip-outside",
            slip("-1", "4"),
        )
        .await,
        "VALIDATION_ERROR",
    );
    let slipped = good(
        write(
            &service,
            &actor,
            &scope,
            Some((project, "2")),
            "clips.slip",
            "held-slip-later",
            slip("1", "1"),
        )
        .await,
    );
    assert_eq!(slipped["changed_ids"], json!([clip]));
    {
        let read = service.store.project_read(project).unwrap();
        let clip: Clip = read
            .entity(&EntityId::parse(clip.to_owned()).unwrap())
            .unwrap()
            .payload("clip")
            .unwrap();
        assert_eq!(clip.source_range.start, nw_domain::time::Rational::ZERO);
        assert_eq!(
            clip.source_range.end,
            nw_domain::time::Rational::new(1, 1).unwrap()
        );
        assert_eq!(clip.sequence_start, nw_domain::time::Rational::ZERO);
    }
    good(
        write(
            &service,
            &actor,
            &scope,
            Some((project, "3")),
            "history.undo",
            "held-slip-undo",
            json!({}),
        )
        .await,
    );
    good(
        conformance.capture(
            4,
            "clips.remove",
            write(
                &service,
                &actor,
                &scope,
                Some((project, "4")),
                "clips.remove",
                "held-remove",
                json!({"clip_ids":[clip],"mode":"lift","link_policy":"expand"}),
            )
            .await,
        ),
    );
    std::fs::remove_file(&file).unwrap();
    profile.read_roots.clear();
    profile.revision += 1;
    service.store.put("profile/browser", &profile).unwrap();
    // Undo restores the relationship and ID even when the source file is absent and path rights were withdrawn.
    good(
        conformance.capture(
            5,
            "history.undo",
            write(
                &service,
                &actor,
                &scope,
                Some((project, "5")),
                "history.undo",
                "held-undo",
                json!({}),
            )
            .await,
        ),
    );
    let restored=view(conformance.capture(3, "projects.inspect", query(&service,&actor,project,"projects.inspect",json!({"projection":"entity","entity_id":clip,"replace_snapshot":binding["snapshot_id"]})).await));
    assert_eq!(restored["entity"]["source_id"], source);
    assert_eq!(
        restored["entity"]["source_range"]["start"],
        json!({"num":"-1","den":"1"})
    );
    conformance.reject_copy(6, 2, |v| {
        v["entity"]["stream_index"] = json!(4294967296u64);
    });
    conformance.finish().await;

    // The asset starts at 3/2 seconds; its picture starts at 2 seconds.
    // The new explicit clock therefore accepts picture at 1/2, but never at zero.
    std::fs::write(&file, b"held delayed-source test content").unwrap();
    profile.read_roots = vec![files::path_text(&grant_root).unwrap()];
    profile.revision += 1;
    service.store.put("profile/browser", &profile).unwrap();
    let mut delayed = asset;
    delayed.id = Uuid::new_v4().to_string();
    delayed.identity = files::identity(&file, &cancel).unwrap();
    delayed.source_object = Some(files::source_object(&file).unwrap());
    delayed.probe.stream_details.get_mut(&7).unwrap()["start_pts"] = json!(8);
    delayed.probe.streams.push(nw_domain::mux::Stream {
        index: 8,
        kind: nw_domain::mux::StreamKind::Audio,
        codec: "model-only".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    });
    delayed
        .probe
        .stream_details
        .insert(8, json!({"time_base":"1/4","start_pts":6,"duration_ts":16}));
    service
        .store
        .put(&format!("asset/{}", delayed.id), &delayed)
        .unwrap();
    let delayed_params = json!({"sequence_id":sequence["created"]["sequence_id"],"track_id":sequence["created"]["tracks"][0]["id"],
        "source":{"kind":"registered","asset_id":delayed.id,"stream_index":7},"source_clock":"asset_relative",
        "source_range":{"start":{"num":"1","den":"2"},"end":{"num":"3","den":"2"}},
        "sequence_start":{"num":"2","den":"1"},"collision":"reject"});
    let mut unresolved = delayed.clone();
    unresolved.id = Uuid::new_v4().to_string();
    unresolved
        .probe
        .stream_details
        .get_mut(&7)
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("duration_ts");
    unresolved
        .probe
        .stream_details
        .get_mut(&8)
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("start_pts");
    service
        .store
        .put(&format!("asset/{}", unresolved.id), &unresolved)
        .unwrap();
    let mut unknown_axis = delayed_params.clone();
    unknown_axis["source"]["asset_id"] = json!(unresolved.id);
    let refused = write(
        &service,
        &actor,
        &scope,
        Some((project, "6")),
        "clips.place",
        "unobserved-relative-clock",
        unknown_axis,
    )
    .await;
    assert!(refused.receipt_id.is_none());
    failed(refused, "UNSUPPORTED_SOURCE_CLOCK");

    let mut before_picture = delayed_params.clone();
    before_picture["source_range"]["start"] = json!({"num":"0","den":"1"});
    failed(
        write(
            &service,
            &actor,
            &scope,
            Some((project, "6")),
            "clips.place",
            "delayed-outside",
            before_picture,
        )
        .await,
        "VALIDATION_ERROR",
    );
    let result = good(
        write(
            &service,
            &actor,
            &scope,
            Some((project, "6")),
            "clips.place",
            "delayed-picture",
            delayed_params.clone(),
        )
        .await,
    );
    let delayed_id = EntityId::parse(result["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
    let retained: Clip = service
        .store
        .project_read(project)
        .unwrap()
        .entity(&delayed_id)
        .unwrap()
        .payload("clip")
        .unwrap();
    assert_eq!(
        retained.source_range.start,
        nw_domain::time::Rational::new(1, 2).unwrap()
    );
    assert_eq!(
        retained.source_range.end,
        nw_domain::time::Rational::new(3, 2).unwrap()
    );
    let span = retained.source_range;
    let checks = [7, 8].map(|index| {
        let mut binding = registered_binding(&delayed, index).unwrap();
        record_placement_clock(
            &mut binding,
            &delayed,
            &span,
            Some(PlaceSourceClock::AssetRelative),
        )
        .unwrap();
        (binding, span)
    });
    let validations = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = validations.clone();
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        count.fetch_add(1, Ordering::AcqRel);
    }));
    let held = service
        .prepare_window_sources(&actor, checks.into(), &cancel)
        .unwrap();
    *service.preflight_hook.lock().unwrap() = None;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].asset.id, delayed.id);
    assert_eq!(validations.load(Ordering::Acquire), 1);

    linked_clock_axes(
        &service,
        &actor,
        &scope,
        project,
        &delayed_id,
        delayed_params,
    )
    .await;
}

async fn linked_clock_axes(
    service: &Arc<Service>,
    actor: &Context,
    scope: &str,
    project: &str,
    relative: &EntityId,
    mut original_params: Value,
) {
    use nw_domain::time::{Rational, TimeRange};

    let t = |num: i64, den: i64| json!({"num":num.to_string(),"den":den.to_string()});
    let sequence_id =
        EntityId::parse(original_params["sequence_id"].as_str().unwrap().to_owned()).unwrap();
    original_params
        .as_object_mut()
        .unwrap()
        .remove("source_clock");
    original_params["source_range"] = json!({"start":t(2,1),"end":t(3,1)});
    original_params["sequence_start"] = t(4, 1);
    let placed = good(
        write(
            service,
            actor,
            scope,
            Some((project, "7")),
            "clips.place",
            "delayed-original-clock",
            original_params,
        )
        .await,
    );
    let original = EntityId::parse(
        placed["created"]["clip_ids"][0]
            .as_str()
            .unwrap()
            .to_owned(),
    )
    .unwrap();
    let original_source =
        EntityId::parse(placed["created"]["source_id"].as_str().unwrap().to_owned()).unwrap();
    let slip = |num, den| json!({"clip_ids":[original],"delta":t(num,den),"link_policy":"expand"});
    failed(
        write(
            service,
            actor,
            scope,
            Some((project, "8")),
            "clips.slip",
            "original-before-declared-start",
            slip(-1, 4),
        )
        .await,
        "VALIDATION_ERROR",
    );
    good(
        write(
            service,
            actor,
            scope,
            Some((project, "8")),
            "clips.link",
            "link-different-clock-axes",
            json!({"clip_ids":[relative,original],"link_policy":"expand"}),
        )
        .await,
    );
    let ids = [&original, relative];
    let originals = {
        let read = service.store.project_read(project).unwrap();
        let relative_clip = read
            .entity(relative)
            .unwrap()
            .payload::<Clip>("clip")
            .unwrap();
        assert_ne!(relative_clip.source_id, original_source);
        let binding: SourceBinding = read
            .entity(&relative_clip.source_id)
            .unwrap()
            .payload("source_binding")
            .unwrap();
        assert!(matches!(
            binding,
            SourceBinding::Registered {
                source_clock: Some(clock),
                ..
            } if clock.axis == nw_domain::projects::source_clock::Axis::AssetRelative
        ));
        ids.map(|id| read.raw_entity(id).unwrap().unwrap())
    };
    let slipped = good(
        write(
            service,
            actor,
            scope,
            Some((project, "9")),
            "clips.slip",
            "linked-axes-slide",
            slip(2, 1),
        )
        .await,
    );
    assert_eq!(slipped["changed_ids"].as_array().unwrap().len(), 2);
    let interval = TimeRange {
        start: Rational::new(2, 1).unwrap(),
        end: Rational::new(5, 1).unwrap(),
    };
    {
        let read = service.store.project_read(project).unwrap();
        let captured =
            nw_domain::media::capture_mixed(&read, &sequence_id, Revision(10), interval).unwrap();
        let clips = &captured.tracks[0].clips;
        let normalized = TimeRange {
            start: Rational::new(5, 2).unwrap(),
            end: Rational::new(7, 2).unwrap(),
        };
        assert_eq!(clips.len(), 2);
        assert!(clips.iter().all(|clip| clip.source_range == normalized));
        assert_eq!(
            clips[1].editor_source_time(normalized.start).unwrap(),
            Rational::new(4, 1).unwrap()
        );
    }
    good(
        write(
            service,
            actor,
            scope,
            Some((project, "10")),
            "history.undo",
            "undo-linked-clock-axes",
            json!({}),
        )
        .await,
    );
    let mut retained_binding = {
        let read = service.store.project_read(project).unwrap();
        assert_eq!(
            ids.map(|id| read.raw_entity(id).unwrap().unwrap()),
            originals
        );
        read.entity(&original_source).unwrap()
    };
    let mut old_payload: Value = serde_json::from_str(&retained_binding.payload_json).unwrap();
    assert!(
        old_payload
            .as_object_mut()
            .unwrap()
            .remove("source_clock")
            .is_some()
    );
    retained_binding.payload_json = old_payload.to_string();
    retained_binding.payload_sha256 = domain::hash(retained_binding.payload_json.as_bytes());
    service
        .store
        .put(
            &format!("project-entity/{project}/{original_source}"),
            &retained_binding,
        )
        .unwrap();
    let retained_bytes = {
        let read = service.store.project_read(project).unwrap();
        let stored = read.entity(&original_source).unwrap();
        assert_eq!(stored.payload_json, retained_binding.payload_json);
        assert_eq!(stored.payload_sha256, retained_binding.payload_sha256);
        read.raw_entity(&original_source).unwrap().unwrap()
    };
    failed(
        write(
            service,
            actor,
            scope,
            Some((project, "11")),
            "clips.slip",
            "unrecorded-axes-review",
            slip(2, 1),
        )
        .await,
        "SOURCE_CLOCK_REVIEW_REQUIRED",
    );
    let read = service.store.project_read(project).unwrap();
    assert_eq!(read.header().revision, Revision(11));
    assert_eq!(
        read.raw_entity(&original_source).unwrap().unwrap(),
        retained_bytes
    );
    assert_eq!(
        ids.map(|id| read.raw_entity(id).unwrap().unwrap()),
        originals
    );
    let captured =
        nw_domain::media::capture_mixed(&read, &sequence_id, Revision(11), interval).unwrap();
    assert_eq!(
        captured.tracks[0].clips[1].source_range.start,
        Rational::new(2, 1).unwrap()
    );
}
