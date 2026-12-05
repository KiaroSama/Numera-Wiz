//! Exercise asset, path and delegated object rights independently.
use super::super::*;
use super::{mutate, preflight_fixture};

mod batch_source;
mod cancellation;
mod plan_inspect;

pub(super) async fn selection_report_requires_current_asset_and_path_rights_and_rejects_mixed_disclosure()
 {
    batch_source::exercise().await;
    let (_root, service, context, request, _) = preflight_fixture().await;
    let plan = service
        .store
        .get_plan(request.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let mut profile: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
    profile
        .allowed_command_ids
        .insert("streams.clean.report".into());
    service.store.put("profile/preflight", &profile).unwrap();
    let asset = plan.source.clone();
    service.store.put("asset/preflight-asset", &asset).unwrap();
    let mut foreign = asset.clone();
    foreign.id = "foreign-report-asset".into();
    foreign.creator = "another-principal".into();
    foreign.display_name = "PRIVATE-REPORT-FILENAME".into();
    service
        .store
        .put("asset/foreign-report-asset", &foreign)
        .unwrap();
    let intent = json!({
        "audio_selection":{"selector":{"mode":"all"},"no_match":"skip_file"},
        "subtitle_selection":{"selector":{"mode":"none"},"no_match":"allow_empty"},
        "preservation":nw_domain::mux::Preservation::default()
    });
    let query = |ids: Value| {
        Request::query(
            "streams.clean.report",
            json!({"asset_ids":ids,"intent":intent}),
        )
    };
    let response = service
        .dispatch(context.clone(), query(json!([asset.id])))
        .await;
    assert!(response.ok, "{response:?}");
    let report = response.result.unwrap();
    assert_eq!(report["resolved_files"], 1);
    assert_eq!(
        report["files"][0]["selected_original_indices"],
        json!([0, 1])
    );
    let foreign_response = service
        .dispatch(context.clone(), query(json!([asset.id, foreign.id])))
        .await;
    let absent_response = service
        .dispatch(
            context.clone(),
            query(json!([asset.id, "missing-report-asset"])),
        )
        .await;
    assert_eq!(
        foreign_response.error.as_ref().unwrap().code,
        "OBJECT_NOT_FOUND"
    );
    assert_eq!(
        serde_json::to_value(foreign_response.error).unwrap(),
        serde_json::to_value(absent_response.error).unwrap()
    );
    assert!(foreign_response.result.is_none());
    profile.revision += 1;
    profile.read_roots.clear();
    service.store.put("profile/preflight", &profile).unwrap();
    let denied = service
        .dispatch(context.clone(), query(json!([asset.id])))
        .await;
    assert_eq!(denied.error.unwrap().code, "PATH_DENIED");
    profile.revision += 1;
    profile.allowed_command_ids.remove("streams.clean.report");
    service.store.put("profile/preflight", &profile).unwrap();
    let denied = service.dispatch(context, query(json!([asset.id]))).await;
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");
}

pub(super) async fn captured_managed_purpose_cannot_be_delegated_or_borrow_creator_rights() {
    let (root, service, context, request, _) = preflight_fixture().await;
    let mut plan = service
        .store
        .get_plan(request.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let managed = service
        .root
        .join("assets")
        .join("synthetic-managed")
        .join("source.mkv");
    std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
    std::fs::copy(root.path().join("source.mkv"), &managed).unwrap();
    plan.source.identity = files::identity(&managed, &CancellationToken::new()).unwrap();
    plan.source.source_object = Some(files::source_object(&managed).unwrap());
    let rights = plan.required_rights.as_mut().unwrap();
    rights.source_read.object = plan.source.source_object.clone();
    rights.source_read.identity = plan.source.identity.clone();
    rights.source_read.purpose = nw_domain::plans::SourcePurpose::CreatorBoundManaged {
        principal: context.principal.clone(),
    };
    plan.hash = nw_engine::plan_digest(&plan).unwrap();
    let purpose = format!(
        "managed-read/{}/{}",
        hex::encode(Sha256::digest(plan.source.identity.path.as_bytes())),
        context.principal
    );
    service.store.put(&purpose, &true).unwrap();
    assert!(service.plan_source_path(&context, &plan).is_ok());
    let mut policy: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
    policy.name = "second".into();
    policy.id = "second".into();
    policy.principal = "second-principal".into();
    policy.object_grants = vec![nw_domain::access::ObjectGrant {
        kind: ObjectKind::Plan,
        id: plan.id.clone(),
        actions: [ObjectAction::Read, ObjectAction::Submit].into(),
    }];
    service.store.put("profile/second", &policy).unwrap();
    let second = service.profile_context("second").unwrap();
    assert!(
        service
            .object_action(
                &second,
                ObjectKind::Plan,
                &plan.id,
                &plan.creator,
                ObjectAction::Submit
            )
            .is_ok()
    );
    assert_eq!(
        service.plan_source_path(&second, &plan).unwrap_err().code,
        "INVALID_PLAN"
    );
    let mut own: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
    own.owned_object_access = false;
    own.revision += 1;
    service.store.put("profile/preflight", &own).unwrap();
    assert_eq!(
        service.plan_source_path(&context, &plan).unwrap_err().code,
        "OBJECT_NOT_FOUND"
    );
    assert!(!Path::new(&plan.output).exists());
}

pub(super) async fn reviewed_native_rights_revalidate_current_roots_without_rehashing_audit() {
    let (_root, service, context, request, _) = preflight_fixture().await;
    let mut plan = service
        .store
        .get_plan(request.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let hash = plan.hash.clone();
    let mut policy: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
    policy.revision += 1;
    policy.allowed_command_ids.insert("commands.list".into());
    service.store.put("profile/preflight", &policy).unwrap();
    assert!(service.plan_source_path(&context, &plan).is_ok());
    assert_eq!(nw_engine::plan_digest(&plan).unwrap(), hash);
    policy.read_roots.clear();
    policy.revision += 1;
    service.store.put("profile/preflight", &policy).unwrap();
    assert_eq!(
        service.plan_source_path(&context, &plan).unwrap_err().code,
        "PATH_DENIED"
    );
    assert_eq!(nw_engine::plan_digest(&plan).unwrap(), hash);
    plan.required_rights.as_mut().unwrap().data_root = "other-root".into();
    assert_eq!(
        service
            .plan_source_path(&service.owner(), &plan)
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );
    plan.schema_version = 1;
    plan.required_rights = None;
    plan.creation_audit = None;
    assert_eq!(
        service
            .plan_source_path(&service.owner(), &plan)
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );
}

pub(super) async fn raw_plan_compatibility_errors_are_not_disclosed_before_object_authority() {
    let (_root, service, context, request, _) = preflight_fixture().await;
    let id = request.params["plan_id"].as_str().unwrap();
    let mut raw: Value = service
        .store
        .get(&named("plan", id).unwrap())
        .unwrap()
        .unwrap();
    raw["schema_version"] = json!(99);
    service
        .store
        .put(&named("plan", id).unwrap(), &raw)
        .unwrap();
    let mut policy: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
    policy.owned_object_access = false;
    service.store.put("profile/preflight", &policy).unwrap();
    assert_eq!(
        service
            .read_plan(&context, id, ObjectAction::Read)
            .unwrap_err()
            .code,
        "OBJECT_NOT_FOUND"
    );
    assert_eq!(
        service
            .read_plan(&context, "absent", ObjectAction::Read)
            .unwrap_err()
            .code,
        "OBJECT_NOT_FOUND"
    );
    assert_eq!(
        service
            .read_plan(&service.owner(), id, ObjectAction::Read)
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );
}

pub(super) async fn delegated_metadata_read_hides_native_paths_and_does_not_grant_submit_or_control()
 {
    use nw_domain::{
        access::ObjectGrant,
        media_join::{Audio, Join, Metadata, Segment},
        mux::{CleanAction, CleanResolution, Preservation, Stream, StreamKind, StreamOutcome},
        records::{FileIdentity, MediaProbe},
        time::Rational,
    };
    let root = tempfile::tempdir().unwrap();
    let service = Service::open(root.path().join("data"), None).await.unwrap();
    let reader = service.profile_context("browser").unwrap();
    let owner = service.owner();
    let primary_dir = root.path().join("private");
    let secondary_dir = root.path().join("secondary");
    for directory in [&primary_dir, &secondary_dir] {
        std::fs::create_dir(directory).unwrap();
        std::fs::write(directory.join("source.mkv"), b"Review fixture").unwrap();
    }
    let primary_dir = primary_dir.canonicalize().unwrap();
    let secondary_dir = secondary_dir.canonicalize().unwrap();
    let secondary_path = secondary_dir.join("source.mkv");
    let identity = FileIdentity {
        path: files::path_text(&primary_dir.join("source.mkv")).unwrap(),
        bytes: "100".into(),
        sha256: "00".repeat(32),
    };
    let component = FileIdentity {
        path: files::path_text(&root.path().join("components/ffmpeg")).unwrap(),
        bytes: "101".into(),
        sha256: "11".repeat(32),
    };
    let stream = Stream {
        index: 0,
        kind: StreamKind::Audio,
        codec: "pcm_s16le".into(),
        tags: [("title".into(), "PRIVATE-SOURCE-STREAM".into())].into(),
        dispositions: Default::default(),
    };
    let asset = Asset {
        source_object: None,
        id: "private-asset".into(),
        creator: owner.principal.clone(),
        display_name: "source.mkv".into(),
        identity: identity.clone(),
        probe: MediaProbe {
            probe_timeout: None,
            stream_details: Default::default(),
            streams: vec![stream.clone()],
            format: "metadata-view-only".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: "Synthetic metadata view, no media execution".into(),
        },
    };
    let secondary_id = "secondary-asset";
    let mut secondary = asset.clone();
    secondary.id = secondary_id.into();
    secondary.creator = reader.principal.clone();
    secondary.identity.path = files::path_text(&secondary_path).unwrap();
    let duration = Rational::new(1, 1).unwrap();
    let plan = Plan {
        cover_add: None,
        cover_edit: None,
        video_signaling: None,
        video_sample_aspect_ratio: None,
        audio_normalization: Vec::new(),
        packet_cut: None,
        subtitle_burn: None,
        audio_edit: None,
        media_join: Some(Join {
            primary_duration: duration,
            following: vec![Segment {
                input: secondary,
                duration,
            }],
            metadata: Metadata::FirstInput,
            audio: Audio::CopyAll,
        }),
        video_retime: None,
        avc_export: None,
        nvidia_binding: None,
        added_tracks: Vec::new(),
        execution_limits: None,
        file_times: None,
        schema_version: 1,
        required_rights: None,
        creation_audit: None,
        id: "private-plan".into(),
        creator: owner.principal.clone(),
        hash: "synthetic-not-executable".into(),
        source: asset,
        output: files::path_text(&primary_dir.join("export.mkv")).unwrap(),
        ffmpeg: component.clone(),
        ffprobe: component,
        resolution: CleanResolution {
            action: CleanAction::CopyUnchanged,
            streams: vec![stream],
            outcomes: vec![StreamOutcome {
                source_index: 0,
                output_index: Some(0),
                reason: "PRIVATE-SOURCE-OUTCOME".into(),
            }],
            reasons: vec!["PRIVATE-SOURCE-REASON".into()],
            warnings: vec!["PRIVATE-SOURCE-WARNING".into()],
            preservation: Preservation::default(),
            metadata_patch: None,
            chapter_import: None,
        },
        argv_template: vec![identity.path.clone()],
        created_at: "1".into(),
        expires_at: "2".into(),
        verification_scope: "Synthetic metadata view".into(),
    };
    let job = Job {
        native_nvidia_closure: None,
        remux_progress: None,
        progress: None,
        file_times: Some(nw_domain::file_times::FileTimeOutcome {
            policy: nw_domain::file_times::FileTimeRequest::PreserveBestEffort,
            desired: None,
            observed: None,
            preserved: Some(false),
            warnings: vec![DomainError::new(
                "FILE_TIMES_NOT_PRESERVED",
                "PRIVATE-FILE-TIME-DIAGNOSTIC",
            )],
            scope: nw_domain::file_times::SCOPE.into(),
        }),
        id: "private-job".into(),
        creator: owner.principal.clone(),
        plan: plan.clone(),
        state: JobState::Succeeded,
        prepared_argv: Some(vec![identity.path.clone()]),
        prepared_stages: vec![vec![identity.path.clone()]],
        owned_staging: None,
        artifact: Some(FileIdentity {
            path: plan.output.clone(),
            bytes: "102".into(),
            sha256: "22".repeat(32),
        }),
        verification: Some("Synthetic metadata view".into()),
        error: None,
    };
    service.store.put("plan/private-plan", &plan).unwrap();
    service.store.put("job/private-job", &job).unwrap();
    let request = Request::query("jobs.inspect", json!({"id":job.id}));
    let legacy = service.dispatch(owner.clone(), request).await;
    assert!(legacy.ok, "{legacy:?}");
    assert!(
        legacy
            .result
            .unwrap()
            .get("native_nvidia_closure")
            .is_none()
    );

    // Seed a separate terminal fixture for owner-only closure projection.
    let recorded = nw_domain::execution::NativeNvidiaClosure {
        job_id: "private-native-job".into(),
        plan_sha256: job.plan.hash.clone(),
        active_processes: 0,
        outputs_joined: true,
        coordinator_joined: true,
        reservation_released: true,
        native_cancellation: false,
    };
    let job = Job {
        id: recorded.job_id.clone(),
        native_nvidia_closure: Some(recorded.clone()),
        ..job
    };
    service.store.put(&format!("job/{}", job.id), &job).unwrap();
    let request = Request::query("jobs.inspect", json!({"id":job.id}));
    let owner_view = service.dispatch(owner.clone(), request.clone()).await;
    assert!(owner_view.ok, "{owner_view:?}");
    assert_eq!(
        owner_view.result.unwrap()["native_nvidia_closure"],
        json!(recorded)
    );

    let mut policy: AccessProfile = service.store.get("profile/browser").unwrap().unwrap();
    policy.owned_object_access = false;
    policy.allowed_command_ids.insert("plans.inspect".into());
    policy.object_grants = vec![
        ObjectGrant {
            kind: ObjectKind::Job,
            id: job.id.clone(),
            actions: [ObjectAction::Read].into(),
        },
        ObjectGrant {
            kind: ObjectKind::Plan,
            id: plan.id.clone(),
            actions: [ObjectAction::Read].into(),
        },
    ];
    service.store.put("profile/browser", &policy).unwrap();
    let observed = service.dispatch(reader.clone(), request).await;
    assert!(observed.ok, "{observed:?}");
    let observed = observed.result.unwrap();
    assert!(observed["prepared_stages"].is_null());
    assert!(observed.get("native_nvidia_closure").is_none());
    assert_eq!(
        observed["file_times"]["warnings"][0]["code"],
        "FILE_TIMES_NOT_PRESERVED"
    );
    assert!(observed["file_times"]["warnings"][0]["message"].is_null());
    assert!(
        !observed
            .to_string()
            .contains("PRIVATE-FILE-TIME-DIAGNOSTIC")
    );
    assert!(observed["artifact"]["path"].is_null());
    assert!(observed["plan"]["source_path"].is_null());
    assert!(observed["plan"]["output_path"].is_null());
    assert!(!observed.to_string().contains(&identity.path));

    policy.owned_object_access = true;
    policy.write_roots = vec![files::path_text(&secondary_dir).unwrap()];
    for (read_source_root, own_source, read_secondary_root) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, false),
        (true, true, true),
    ] {
        policy.revision += 1;
        policy.read_roots = if read_source_root {
            vec![files::path_text(&primary_dir).unwrap()]
        } else {
            Vec::new()
        };
        if read_secondary_root {
            policy
                .read_roots
                .push(files::path_text(&secondary_dir).unwrap());
        }
        service.store.put("profile/browser", &policy).unwrap();
        let mut stored_plan = plan.clone();
        if own_source {
            stored_plan.source.creator = reader.principal.clone();
        }
        service
            .store
            .put("plan/private-plan", &stored_plan)
            .unwrap();
        let mut stored_job = job.clone();
        stored_job.plan = stored_plan;
        service
            .store
            .put(&format!("job/{}", job.id), &stored_job)
            .unwrap();
        let direct = service
            .dispatch(
                reader.clone(),
                Request::query("plans.inspect", json!({"id":plan.id})),
            )
            .await;
        let nested = service
            .dispatch(
                reader.clone(),
                Request::query("jobs.inspect", json!({"id":job.id})),
            )
            .await;
        assert!(direct.ok && nested.ok, "{direct:?} {nested:?}");
        let direct = direct.result.unwrap();
        let nested = nested.result.unwrap();
        assert_eq!(nested["plan"], direct);
        assert_eq!(direct["hash"], plan.hash);
        assert_eq!(direct["effective_actions"], json!(["read"]));
        if read_source_root && own_source {
            assert_eq!(direct["source"]["id"], plan.source.id);
            assert_eq!(direct["source"]["display_name"], plan.source.display_name);
            assert_eq!(direct["source"]["bytes"], identity.bytes);
            assert_eq!(direct["source"]["stream_count"], 1);
            assert_eq!(direct["source_sha256"], identity.sha256);
            assert_eq!(direct["source_path"], identity.path);
            assert_eq!(direct["resolution"], json!(plan.resolution));
            let mut segments = vec![json!({
                "position":0,"asset_id":plan.source.id,"duration":duration,"offset":Rational::ZERO
            })];
            if read_secondary_root {
                segments.push(json!({
                    "position":1,"asset_id":secondary_id,"duration":duration,"offset":duration
                }));
            }
            assert_eq!(direct["media_join"], json!(segments));
        } else {
            assert_eq!(
                direct["source"],
                json!({"id":"","display_name":"Restricted source","bytes":"","stream_count":0})
            );
            assert_eq!(direct["source_sha256"], "");
            assert!(direct["source_path"].is_null());
            assert!(direct.get("media_join").is_none());
            for field in ["streams", "outcomes", "reasons", "warnings"] {
                assert_eq!(direct["resolution"][field], json!([]));
            }
            assert!(!direct.to_string().contains("PRIVATE-SOURCE-"));
        }
        if read_source_root {
            assert_eq!(direct["output_path"], plan.output);
            assert_eq!(nested["artifact"]["path"], plan.output);
        } else {
            assert!(direct["output_path"].is_null());
            assert!(nested["artifact"]["path"].is_null());
        }
        assert_eq!(nested["artifact"]["sha256"], "22".repeat(32));
    }
    std::fs::rename(&secondary_path, secondary_dir.join("moved.mkv")).unwrap();
    let after_move = service
        .dispatch(
            reader.clone(),
            Request::query("plans.inspect", json!({"id":plan.id})),
        )
        .await;
    assert!(after_move.ok, "{after_move:?}");
    assert_eq!(
        after_move.result.unwrap()["media_join"],
        json!([{"position":0,"asset_id":plan.source.id,"duration":duration,"offset":Rational::ZERO}])
    );
    plan_inspect::reject_changed_policy(&service, &reader, &plan.id, &mut policy).await;

    let submit = service
        .dispatch(
            reader.clone(),
            Request::query(
                "jobs.submit",
                json!({"plan_id":plan.id,"plan_hash":plan.hash}),
            ),
        )
        .await;
    // Durable operations need a replay scope before performing the object lookup.
    assert_eq!(submit.error.unwrap().code, "REPLAY_SCOPE_INVALID");
    let scope = service
        .store
        .issue_scope(&reader.principal, service.clock.now().unwrap())
        .unwrap();
    for (command, params) in [
        (
            "jobs.submit",
            json!({"plan_id":plan.id,"plan_hash":plan.hash}),
        ),
        ("jobs.cancel", json!({"id":job.id})),
    ] {
        let mut request = Request::query(command, params);
        request.replay_scope = Some(scope.clone());
        request.idempotency_key = Some(command.into());
        assert_eq!(
            service
                .dispatch(reader.clone(), request)
                .await
                .error
                .unwrap()
                .code,
            "OBJECT_NOT_FOUND"
        );
    }
    policy.object_grants.clear();
    policy.revision += 1;
    service.store.put("profile/browser", &policy).unwrap();
    assert_eq!(
        service
            .dispatch(
                reader.clone(),
                Request::query("jobs.inspect", json!({"id":job.id}))
            )
            .await
            .error
            .unwrap()
            .code,
        "OBJECT_NOT_FOUND"
    );
    assert_eq!(
        service
            .dispatch(reader, Request::query("jobs.list", json!({})))
            .await
            .result
            .unwrap()["total_count"],
        0
    );
    cancellation::verify_legacy_cancel_receipt(&service, &owner, &job).await;
}

pub(super) async fn file_grants_and_object_rights_are_checked_independently() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.bin");
    std::fs::write(&source, b"unit fixture").unwrap();
    let service = Service::open(root.path().join("data"), None).await.unwrap();
    let owner = service.owner();
    let mut asset = Asset {
        source_object: None,
        display_name: String::new(),
        id: "owned-asset".into(),
        creator: owner.principal.clone(),
        identity: files::identity(&source, &CancellationToken::new()).unwrap(),
        probe: nw_domain::records::MediaProbe {
            probe_timeout: None,
            stream_details: Default::default(),
            streams: vec![],
            format: "unit-only".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: "authorization fixture only".into(),
        },
    };
    service.store.put("asset/owned-asset", &asset).unwrap();
    let scope = service
        .store
        .issue_scope(&owner.principal, nw_platform::epoch_seconds())
        .unwrap();
    let profile = json!({"name":"reader","expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,"allowed_command_ids":["assets.list","streams.clean"],"object_grants":[],"read_roots":[root.path().to_str().unwrap()],"write_roots":[root.path().to_str().unwrap()]});
    assert!(
        mutate(&service, &owner, &scope, "access.profiles.put", profile)
            .await
            .ok
    );
    let reader = service.profile_context("reader").unwrap();
    assert_eq!(
        service
            .dispatch(reader.clone(), Request::query("assets.list", json!({})))
            .await
            .result
            .unwrap()["items"],
        json!([])
    );
    let intent = nw_domain::mux::CleanIntent {
        audio_selection: nw_domain::mux::Selection {
            selector: nw_domain::mux::Selector::All,
            no_match: nw_domain::mux::NoMatch::SkipFile,
        },
        subtitle_selection: nw_domain::mux::Selection {
            selector: nw_domain::mux::Selector::All,
            no_match: nw_domain::mux::NoMatch::AllowEmpty,
        },
        audio_order: vec![],
        subtitle_order: vec![],
        stream_tag_patches: vec![],
        disposition_patches: vec![],
        metadata_patch: None,
        chapter_import: None,
        preservation: nw_domain::mux::Preservation::default(),
    };
    let params = json!({"asset_id":asset.id,"output":root.path().join("out.mkv"),"intent":intent});
    let denied = service
        .dispatch(
            reader.clone(),
            Request::query("streams.clean", params.clone()),
        )
        .await
        .error
        .unwrap();
    assert_eq!(denied.code, "OBJECT_NOT_FOUND");
    let mut missing = params.clone();
    missing["asset_id"] = json!("absent-asset");
    let absent = service
        .dispatch(reader.clone(), Request::query("streams.clean", missing))
        .await
        .error
        .unwrap();
    assert_eq!(
        serde_json::to_value(&denied).unwrap(),
        serde_json::to_value(&absent).unwrap(),
        "An object lookup must not disclose whether an unauthorized ID exists"
    );
    asset.creator = reader.principal.clone();
    service.store.put("asset/owned-asset", &asset).unwrap();
    assert!(mutate(&service, &owner, &scope, "access.profiles.put", json!({"name":"reader","expected_revision":1,"enabled":true,"mode":"operate","owned_object_access":true,"allowed_command_ids":["streams.clean"],"object_grants":[],"read_roots":[],"write_roots":[]})).await.ok);
    assert_eq!(
        service
            .dispatch(reader, Request::query("streams.clean", params))
            .await
            .error
            .unwrap()
            .code,
        "PATH_DENIED"
    );
}

pub(super) async fn staging_and_proof_namespaces_are_not_general_media_paths() {
    let root = tempfile::tempdir().unwrap();
    let service = Service::open(root.path().join("data"), None).await.unwrap();
    let owner = service.owner();
    for name in [
        ".numera-job-fixture",
        ".numera-owned-fixture",
        ".NUMERA-PROOF-fixture",
    ] {
        let directory = root.path().join(name);
        std::fs::create_dir(&directory).unwrap();
        let source = directory.join("source.mkv");
        std::fs::write(&source, b"Owned namespace boundary fixture").unwrap();
        assert_eq!(
            service.path(&owner, &source, false).unwrap_err().code,
            "PATH_DENIED"
        );
        assert_eq!(
            service
                .path(&owner, &directory.join("new.mkv"), true)
                .unwrap_err()
                .code,
            "PATH_DENIED"
        );
        assert_eq!(
            service
                .path(&owner, &directory.join("absent.mkv"), false)
                .unwrap_err()
                .code,
            "PATH_DENIED"
        );
    }
    let ordinary = root.path().join("ordinary.mkv");
    std::fs::write(&ordinary, b"Ordinary file boundary fixture").unwrap();
    assert!(service.path(&owner, &ordinary, false).is_ok());
    assert!(
        service
            .path(&owner, &root.path().join("ordinary-output.mkv"), true)
            .is_ok()
    );
}

pub(super) async fn broad_owner_authority_cannot_publish_media_into_component_namespaces() {
    let root = tempfile::tempdir().unwrap();
    let programs = root.path().join("programs");
    std::fs::create_dir(&programs).unwrap();
    let a = programs.join("ffmpeg");
    let b = programs.join("ffprobe");
    std::fs::write(&a, b"unexecuted path-policy fixture").unwrap();
    std::fs::write(&b, b"unexecuted path-policy fixture").unwrap();
    let service = Service::open(root.path().join("data"), Some((a, b)))
        .await
        .unwrap();
    assert_eq!(
        service
            .path(
                &service.owner(),
                &programs.join("untrusted-output.mkv"),
                true
            )
            .unwrap_err()
            .code,
        "PATH_DENIED"
    );
    assert!(
        service
            .path(
                &service.owner(),
                &std::fs::canonicalize(root.path().join("data/exports"))
                    .unwrap()
                    .join("allowed.mkv"),
                true
            )
            .is_ok()
    );
    assert!(!programs.join("untrusted-output.mkv").exists());
}
