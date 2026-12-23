//! Exercise the durable settlement record across a real owner restart.
use super::*;
use nw_domain::{
    avc_export::{ComputePolicy, Encode},
    execution::{DeadlinePolicy, NativeNvidiaClosure},
    records::StagingIntent,
};

fn check_admission(service: &Service, owner: &Context, plan: &Plan) {
    let scoped = service.profile_context("preflight").unwrap();
    assert_eq!(
        service
            .guard_nvidia_submission(&scoped, plan)
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );
    for compute in [ComputePolicy::Auto {}, ComputePolicy::CpuOnly {}] {
        let mut ordinary = plan.clone();
        let settings = ordinary.avc_export.as_mut().unwrap();
        settings.compute = Some(compute);
        settings.crf = Some(18);
        ordinary.nvidia_binding = None;
        service.guard_nvidia_submission(&scoped, &ordinary).unwrap();
    }
    if !cfg!(all(windows, target_arch = "x86_64")) {
        assert_eq!(
            service
                .guard_nvidia_submission(owner, plan)
                .unwrap_err()
                .code,
            "GPU_ROUTE_UNAVAILABLE"
        );
        return;
    }
    service.guard_nvidia_submission(owner, plan).unwrap();
    let refused = |change: fn(&mut Plan), code| {
        let mut altered = plan.clone();
        change(&mut altered);
        altered.hash = nw_engine::plan_digest(&altered).unwrap_or_else(|_| plan.hash.clone());
        assert_eq!(
            service
                .guard_nvidia_submission(owner, &altered)
                .unwrap_err()
                .code,
            code
        );
    };
    refused(|plan| plan.nvidia_binding = None, "GPU_ROUTE_UNAVAILABLE");
    refused(|plan| plan.schema_version = 1, "INVALID_PLAN");
    refused(
        |plan| plan.creator = "another-principal".into(),
        "INVALID_PLAN",
    );
    refused(
        |plan| plan.required_rights.as_mut().unwrap().data_root = "other-owner".into(),
        "INVALID_PLAN",
    );
    refused(
        |plan| {
            plan.source.source_object = None;
            plan.required_rights.as_mut().unwrap().source_read.object = None;
        },
        "INVALID_PLAN",
    );
    refused(
        |plan| {
            plan.required_rights
                .as_mut()
                .unwrap()
                .output_create
                .parent_object = None
        },
        "INVALID_PLAN",
    );
    refused(
        |plan| {
            plan.execution_limits
                .get_or_insert_with(Default::default)
                .probe = DeadlinePolicy::Disabled;
        },
        "VALIDATION_ERROR",
    );
    refused(
        |plan| {
            plan.execution_limits
                .get_or_insert_with(Default::default)
                .operation = DeadlinePolicy::Disabled;
        },
        "VALIDATION_ERROR",
    );
    refused(|plan| plan.nvidia_binding = None, "GPU_ROUTE_UNAVAILABLE");
    refused(
        |plan| {
            let settings = plan.avc_export.as_mut().unwrap();
            if let Some(ComputePolicy::GpuRequired { profile, .. }) = &mut settings.compute {
                *profile = NvencProfile::HevcMainNvencCqp18;
            }
        },
        "GPU_PROFILE_UNSUPPORTED",
    );
    refused(
        |plan| plan.ffmpeg.sha256 = "b".repeat(64),
        "COMPONENT_CHANGED",
    );
    refused(
        |plan| {
            plan.nvidia_binding.as_mut().unwrap().device =
                NvidiaDeviceId::parse("GPU-174da9ba-1922-dc19-0997-122f7926f184").unwrap();
        },
        "GPU_ROUTE_UNAVAILABLE",
    );
    let mut changed = plan.clone();
    changed.nvidia_binding.as_mut().unwrap().memory_mib += 1;
    assert_eq!(
        nw_domain::plans::decode(value(&changed).unwrap())
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );
}

// The native arguments are controlled source facts. This fixture models the
// join witness only and does not execute or claim an NVIDIA session.
fn check_caption_preparation(service: &Service, fixture: &Job, directory: &Path) {
    use nw_domain::subtitle_burn::{Audio, Burn, Color, Quality, SubtitleSource};

    let mut retained = fixture.clone();
    let compute = retained.plan.avc_export.take().unwrap().compute;
    retained.plan.subtitle_burn = Some(Burn {
        video_stream: 0,
        subtitle: SubtitleSource::External {
            source: Box::new(retained.plan.source.clone()),
        },
        audio: Audio::None {},
        color: Color::PreserveSdr {},
        quality: Quality::H264NvencCqp18,
        compute,
        font: retained.plan.ffmpeg.clone(),
        font_object: retained.plan.source.source_object.clone().unwrap(),
    });
    let template = &mut retained.plan.argv_template;
    let filter = template.iter().position(|arg| arg == "-filter:v").unwrap() + 1;
    template[filter] = "@owned_subtitle_filter@".into();
    retained.plan.hash = nw_engine::plan_digest(&retained.plan).unwrap();
    retained.native_nvidia_closure.as_mut().unwrap().plan_sha256 = retained.plan.hash.clone();
    let expected = nw_engine::expected_native_encode_argv(
        &retained.plan,
        directory,
        &retained.owned_staging.as_ref().unwrap().payload,
    )
    .unwrap();
    assert!(expected[filter].contains("captions.srt"));
    assert!(expected[filter].contains("caption-input"));
    assert!(expected[filter].ends_with("format=nv12,hwupload"));
    retained.prepared_argv = Some(expected.clone());
    retained.prepared_stages[0] = expected;
    assert!(service.matches_nvidia_encode_closure(&retained));
    retained.prepared_stages[0][filter] = "arbitrary recorded filter".into();
    retained.prepared_argv = Some(retained.prepared_stages[0].clone());
    assert!(!service.matches_nvidia_encode_closure(&retained));
}

fn check_verified_mirror_stages(fixture: &Job) {
    let mut job = fixture.clone();
    let settings = job.plan.avc_export.as_mut().unwrap();
    settings.compute = Some(ComputePolicy::GpuVerified {
        device: settings.required_gpu().unwrap().clone(),
        objective: nw_domain::avc_export::VerifiedQualityObjective::H264SdrMirrorV1,
    });
    let mut cpu = job.plan.clone();
    cpu.nvidia_binding = None;
    cpu.avc_export.as_mut().unwrap().compute = Some(ComputePolicy::CpuVerified {
        objective: nw_domain::avc_export::VerifiedQualityObjective::H264SdrMirrorV1,
    });
    let require_pair = nw_domain::capabilities::require_equivalent_h264_mirror_plans;
    require_pair(&cpu, &job.plan).unwrap();
    cpu.avc_export.as_mut().unwrap().video_stream += 1;
    assert_eq!(
        require_pair(&cpu, &job.plan).unwrap_err().code,
        "INVALID_PLAN"
    );
    check_mirror_witness_scope(&job.plan);
    let exact = nw_engine::expected_verified_gpu_mirror_stages(&job.plan).unwrap();
    assert!(matches_post_encode_stages(&job));
    assert!(require_verified_mirror_publication(&job).is_err());
    for (index, stage) in exact.into_iter().enumerate() {
        job.prepared_stages.push(stage);
        assert!(matches_post_encode_stages(&job));
        assert_eq!(
            require_verified_mirror_publication(&job).is_ok(),
            index == 3
        );
    }
    job.prepared_stages.swap(2, 3);
    assert!(!matches_post_encode_stages(&job));
    assert!(require_verified_mirror_publication(&job).is_err());
}

fn check_mirror_witness_scope(nvidia: &Plan) {
    use nw_domain::capabilities::require_matching_h264_nvidia_witness;

    let mut exercised = nvidia.clone();
    exercised.id = Uuid::new_v4().to_string();
    exercised.hash = "c".repeat(64);
    exercised.created_at = "102".into();
    exercised.expires_at = "1902".into();
    exercised.output.push_str(".witness.mkv");
    let output = &mut exercised.required_rights.as_mut().unwrap().output_create;
    output.path.clone_from(&exercised.output);
    output.parent_object.as_mut().unwrap().object.push('0');
    require_matching_h264_nvidia_witness(nvidia, &exercised).unwrap();

    let mut changed = exercised.clone();
    changed
        .source
        .probe
        .global_tags
        .insert("title".into(), "Different retained probe".into());
    assert_eq!(changed.argv_template, nvidia.argv_template);
    assert_eq!(
        require_matching_h264_nvidia_witness(nvidia, &changed)
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );

    let mut changed = exercised.clone();
    changed
        .execution_limits
        .get_or_insert_with(Default::default)
        .operation = DeadlinePolicy::Finite { seconds: 1 };
    assert_eq!(changed.argv_template, nvidia.argv_template);
    assert_eq!(
        require_matching_h264_nvidia_witness(nvidia, &changed)
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );

    exercised.avc_export.as_mut().unwrap().preset = nw_domain::avc_export::Preset::Fast;
    assert_eq!(exercised.argv_template, nvidia.argv_template);
    assert_eq!(
        require_matching_h264_nvidia_witness(nvidia, &exercised)
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );
}

async fn restart_after(mutate: fn(&mut Job), expected_state: JobState) {
    restart_from(JobState::Running, mutate, expected_state).await;
}

async fn restart_from(phase: JobState, mutate: fn(&mut Job), expected_state: JobState) {
    let (root, service, _, request, output) = tests::preflight_fixture().await;
    let owner = service.owner();
    let mut source = service
        .store
        .get_plan(request.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap()
        .source;
    // Inject frozen probe facts for plan review. This test launches no component.
    source.creator = owner.principal.clone();
    source.probe.format = "matroska,webm".into();
    source.probe.streams.truncate(1);
    source.probe.streams[0].codec = "h264".into();
    source.probe.stream_details.insert(
        0,
        json!({
            "codec_name":"h264", "width":256, "height":256, "pix_fmt":"yuv420p",
            "time_base":"1/1000", "color_range":"tv", "color_space":"bt709",
            "color_primaries":"bt709", "color_transfer":"bt709"
        }),
    );
    let settings: Encode = serde_json::from_value(json!({
        "video_stream":0,"container":"matroska","preset":"balanced","audio":{"kind":"drop"},
        "compute":{"mode":"gpu_required","device":"GPU-8932f937-d72c-4106-c12f-20bd9faed9f6",
            "stages":["encode"],"profile":"h264_nvenc_cqp18"}
    }))
    .unwrap();
    let binding = NvidiaBinding {
        device: settings.required_gpu().unwrap().clone(),
        driver: "570.00".into(),
        memory_mib: 12282,
    };
    let engine = service.engine().unwrap();
    let mut plan = engine
        .avc_plan_at(
            source,
            &output,
            settings,
            &owner.principal,
            service.clock.now().unwrap(),
        )
        .unwrap();
    plan.required_rights.as_mut().unwrap().data_root = service.store.root_id().into();
    plan.nvidia_binding = Some(binding);
    plan.hash = nw_engine::plan_digest(&plan).unwrap();
    engine.validate_plan(&plan).unwrap();
    check_admission(&service, &owner, &plan);

    let id = Uuid::new_v4().to_string();
    let directory = Path::new(&plan.output)
        .parent()
        .unwrap()
        .join(format!(".numera-job-{}", Uuid::new_v4()));
    let payload = directory.join("payload.mkv");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(&payload, b"retained staged bytes").unwrap();
    let exercise_fence = phase == JobState::Publishing && expected_state == JobState::Succeeded;
    let expected_output: &[u8] = if exercise_fence {
        b"retained staged bytes"
    } else {
        std::fs::write(&output, b"existing destination").unwrap();
        b"existing destination"
    };
    let staging = StagingIntent {
        job_id: id.clone(),
        directory: files::path_text(&directory).unwrap(),
        payload: files::path_text(&payload).unwrap(),
    };
    let mut prepared = plan.argv_template.clone();
    assert_eq!(prepared.last().unwrap(), "@owned_staging@");
    prepared.last_mut().unwrap().clone_from(&staging.payload);
    let digest = plan.hash.clone();
    let key = named("job", &id).unwrap();
    // Seed the retained phase without launching the physical encoder.
    service
        .store
        .put(
            &key,
            &Job {
                native_nvidia_closure: None,
                remux_progress: None,
                progress: None,
                file_times: None,
                id: id.clone(),
                creator: owner.principal.clone(),
                plan,
                state: JobState::Running,
                prepared_argv: Some(prepared.clone()),
                prepared_stages: vec![prepared],
                owned_staging: Some(staging),
                artifact: None,
                verification: None,
                error: None,
            },
        )
        .unwrap();
    service
        .store
        .put(
            &named("job-auth", &id).unwrap(),
            &ExecutionAuthorization {
                principal: owner.principal,
                profile: None,
                revision: 0,
            },
        )
        .unwrap();
    assert_eq!(
        service
            .execution_event(&id, ExecutionEvent::Verifying)
            .unwrap_err()
            .code,
        "GPU_RESERVATION_UNCERTAIN"
    );
    let mut fixture = service.store.inspect_job(&id).unwrap();
    fixture.native_nvidia_closure = Some(NativeNvidiaClosure {
        job_id: id.clone(),
        plan_sha256: digest,
        active_processes: 0,
        outputs_joined: true,
        coordinator_joined: true,
        reservation_released: true,
        native_cancellation: false,
    });
    fixture.state = phase.clone();
    if matches!(phase, JobState::Verifying | JobState::Publishing) {
        let probe = cpu_probe(&fixture);
        fixture.prepared_stages.push(probe);
    }
    if phase == JobState::Running && expected_state == JobState::Interrupted {
        check_caption_preparation(&service, &fixture, &directory);
        check_verified_mirror_stages(&fixture);
    }
    mutate(&mut fixture);
    if phase == JobState::Running && expected_state == JobState::Interrupted {
        service
            .execution_event(
                &id,
                ExecutionEvent::NativeNvidiaClosed(fixture.native_nvidia_closure.clone().unwrap()),
            )
            .unwrap();
    } else {
        service.store.put(&key, &fixture).unwrap();
    }
    if phase == JobState::Running {
        verify_transition(&service, &id, &key, &fixture, &expected_state);
    }
    assert_eq!(service.store.inspect_job(&id).unwrap().state, phase);
    let publication_key = named("publication", &id).unwrap();
    let publication = (phase == JobState::Publishing).then(|| {
        let output = PathBuf::from(&fixture.plan.output);
        let proof = directory.join("publication-proof.mkv");
        let verified = if exercise_fence {
            payload.as_path()
        } else {
            output.as_path()
        };
        std::fs::hard_link(verified, &proof).unwrap();
        let mut identity = files::identity(verified, &CancellationToken::new()).unwrap();
        identity.path.clone_from(&fixture.plan.output);
        let publication = Publication {
            read_purpose_version: 0,
            job_id: id.clone(),
            proof: files::path_text(&proof).unwrap(),
            output: fixture.plan.output.clone(),
            identity,
            verified: "Frozen publication journal fixture".into(),
            published: false,
        };
        if exercise_fence {
            verify_file_time_fence(&service, &key, &mut fixture, &publication);
            std::fs::hard_link(&proof, output).unwrap();
        }
        if !exercise_fence || !cfg!(all(windows, target_arch = "x86_64")) {
            service.store.put(&publication_key, &publication).unwrap();
        }
        publication
    });
    drop(service);

    let restarted = Service::open(root.path().join("data"), None).await.unwrap();
    let recovered = restarted.store.inspect_job(&id).unwrap();
    assert_eq!(recovered.state, expected_state);
    assert_eq!(
        recovered.native_nvidia_closure,
        fixture.native_nvidia_closure
    );
    let succeeded = expected_state == JobState::Succeeded;
    assert_eq!(recovered.artifact.is_some(), succeeded);
    assert_eq!(recovered.verification.is_some(), succeeded);
    assert_eq!(std::fs::read(&payload).unwrap(), b"retained staged bytes");
    assert_eq!(std::fs::read(&output).unwrap(), expected_output);
    let retained: Option<Publication> = restarted.store.get(&publication_key).unwrap();
    if let Some(mut original) = publication {
        let retained = retained.unwrap();
        assert_eq!(std::fs::read(&retained.proof).unwrap(), expected_output);
        original.published = succeeded;
        assert_eq!(value(&retained).unwrap(), value(&original).unwrap());
    } else {
        assert!(retained.is_none());
    }
    let quarantined = expected_state == phase;
    assert_eq!(
        restarted.execution_quarantined.load(Ordering::Acquire),
        quarantined
    );
    assert_eq!(restarted.heavy.try_acquire().is_err(), quarantined);
    if quarantined {
        let mut request = Request::query(nw_domain::projects::frame_match::COMMAND, json!({}));
        request.project = Some(nw_domain::commands::ProjectRef {
            id: "00000000-0000-0000-0000-000000000001".into(),
            expected_revision: None,
        });
        let denied = restarted.dispatch(restarted.owner(), request).await;
        assert_eq!(denied.error.unwrap().code, "RESOURCE_LIMIT");
        assert_eq!(
            recovered.error.map(|e| e.code),
            fixture.error.map(|e| e.code)
        );
    } else if succeeded {
        assert!(recovered.error.is_none());
    } else if phase == JobState::Publishing {
        assert_eq!(recovered.error.unwrap().code, "CANCELLED");
    } else {
        assert_eq!(recovered.error.unwrap().code, "OWNER_INTERRUPTED");
    }
}

fn verify_file_time_fence(
    service: &Service,
    key: &str,
    fixture: &mut Job,
    publication: &Publication,
) {
    use nw_domain::file_times::FileTimePlan;

    let policy = fixture.plan.file_times.as_ref().unwrap();
    assert_eq!(*policy, FileTimePlan::PreserveBestEffort);
    let payload = &fixture.owned_staging.as_ref().unwrap().payload;
    let stage: Vec<_> = nw_engine::expected_file_time_stage(policy, payload)
        .unwrap()
        .unwrap()
        .into();
    let mut verifying = fixture.clone();
    verifying.state = JobState::Verifying;
    for (index, replacement) in [(1, "different-payload.mkv"), (2, r#"{"mode":"new"}"#)] {
        let mut wrong = stage.clone();
        wrong[index] = replacement.into();
        verifying.prepared_stages.push(wrong);
        assert_eq!(
            service
                .require_settled_nvidia_encode(&verifying)
                .unwrap_err()
                .code,
            "GPU_RESERVATION_UNCERTAIN"
        );
        let _ = verifying.prepared_stages.pop();
    }
    let mut duplicate = verifying.clone();
    duplicate
        .prepared_stages
        .extend([stage.clone(), stage.clone()]);
    assert_eq!(
        service
            .require_settled_nvidia_encode(&duplicate)
            .unwrap_err()
            .code,
        "GPU_RESERVATION_UNCERTAIN"
    );
    let mut extra_probe = verifying.clone();
    let probe = cpu_probe(&extra_probe);
    extra_probe.prepared_stages.extend([stage.clone(), probe]);
    assert_eq!(
        service
            .require_settled_nvidia_encode(&extra_probe)
            .unwrap_err()
            .code,
        "GPU_RESERVATION_UNCERTAIN"
    );

    if cfg!(all(windows, target_arch = "x86_64")) {
        service.store.put(key, &verifying).unwrap();
        let mut wrong = stage.clone();
        wrong[1] = "different-payload.mkv".into();
        service
            .execution_event(&fixture.id, ExecutionEvent::Prepared(wrong))
            .unwrap();
        assert_eq!(
            service
                .execution_event(&fixture.id, ExecutionEvent::Fence(publication.clone()))
                .unwrap_err()
                .code,
            "GPU_RESERVATION_UNCERTAIN"
        );
        assert_eq!(
            service.store.inspect_job(&fixture.id).unwrap().state,
            JobState::Verifying
        );
        assert!(
            service
                .store
                .get::<Publication>(&named("publication", &fixture.id).unwrap())
                .unwrap()
                .is_none()
        );

        service.store.put(key, &verifying).unwrap();
        service
            .execution_event(&fixture.id, ExecutionEvent::Prepared(stage))
            .unwrap();
        service
            .execution_event(&fixture.id, ExecutionEvent::Fence(publication.clone()))
            .unwrap();
        *fixture = service.store.inspect_job(&fixture.id).unwrap();
        assert_eq!(fixture.state, JobState::Publishing);
    } else {
        fixture.prepared_stages.push(stage);
        service.require_settled_nvidia_encode(fixture).unwrap();
        service.store.put(key, fixture).unwrap();
    }
}

fn cpu_probe(job: &Job) -> Vec<String> {
    vec![job.plan.ffprobe.path.clone(), "-show_frames".into()]
}

fn verify_transition(
    service: &Service,
    id: &str,
    key: &str,
    fixture: &Job,
    expected_state: &JobState,
) {
    let transition = service.execution_event(id, ExecutionEvent::Verifying);
    if *expected_state == JobState::Running {
        assert_eq!(transition.unwrap_err().code, "GPU_RESERVATION_UNCERTAIN");
    } else if fixture
        .native_nvidia_closure
        .as_ref()
        .is_some_and(|closure| closure.native_cancellation)
    {
        assert_eq!(transition.unwrap_err().code, "CANCELLED");
    } else {
        transition.unwrap();
        let mut verifying = service.store.inspect_job(id).unwrap();
        assert_eq!(verifying.state, JobState::Verifying);
        assert_eq!(
            verifying.native_nvidia_closure,
            fixture.native_nvidia_closure
        );
        let probe = cpu_probe(&verifying);
        verifying.prepared_stages.push(probe);
        service.require_settled_nvidia_encode(&verifying).unwrap();
        // Preserve this fixture's original Running-phase restart coverage.
        service.store.put(key, fixture).unwrap();
    }
}

pub(super) async fn exercise() {
    restart_after(|_| {}, JobState::Interrupted).await;
    restart_after(
        |job| {
            job.native_nvidia_closure
                .as_mut()
                .unwrap()
                .native_cancellation = true
        },
        JobState::Interrupted,
    )
    .await;
    let incomplete: [fn(&mut Job); 13] = [
        |job| job.native_nvidia_closure = None,
        |job| job.native_nvidia_closure.as_mut().unwrap().job_id = Uuid::new_v4().to_string(),
        |job| job.native_nvidia_closure.as_mut().unwrap().plan_sha256 = "0".repeat(64),
        |job| job.native_nvidia_closure.as_mut().unwrap().active_processes = 1,
        |job| job.native_nvidia_closure.as_mut().unwrap().outputs_joined = false,
        |job| {
            job.native_nvidia_closure
                .as_mut()
                .unwrap()
                .coordinator_joined = false
        },
        |job| {
            job.native_nvidia_closure
                .as_mut()
                .unwrap()
                .reservation_released = false
        },
        |job| job.owned_staging.as_mut().unwrap().job_id = Uuid::new_v4().to_string(),
        |job| {
            job.owned_staging
                .as_mut()
                .unwrap()
                .payload
                .push_str(".changed")
        },
        |job| job.prepared_stages.push(job.prepared_argv.clone().unwrap()),
        |job| {
            job.prepared_stages[0][0] = "changed argument".into();
            job.prepared_argv = Some(job.prepared_stages[0].clone());
        },
        |job| {
            job.plan.nvidia_binding = None;
            job.plan.hash = nw_engine::plan_digest(&job.plan).unwrap();
            job.native_nvidia_closure.as_mut().unwrap().plan_sha256 = job.plan.hash.clone();
        },
        |job| {
            job.error = Some(DomainError::new(
                "SESSION_SETTLEMENT_UNCERTAIN",
                "Unconfirmed settled process tree",
            ))
        },
    ];
    for mutate in incomplete {
        restart_after(mutate, JobState::Running).await;
    }
    restart_from(
        JobState::Failed,
        |job| {
            job.native_nvidia_closure = None;
            job.error = Some(DomainError::new(
                "GPU_RESERVATION_UNCERTAIN",
                "The native NVIDIA process closed but its settlement could not be retained",
            ));
        },
        JobState::Failed,
    )
    .await;
    restart_from(
        JobState::Verifying,
        |job| job.native_nvidia_closure = None,
        JobState::Verifying,
    )
    .await;
    restart_from(
        JobState::Publishing,
        |job| job.native_nvidia_closure.as_mut().unwrap().plan_sha256 = "0".repeat(64),
        JobState::Publishing,
    )
    .await;
    restart_from(
        JobState::Publishing,
        |job| job.prepared_stages[1] = job.prepared_stages[0].clone(),
        JobState::Publishing,
    )
    .await;
    restart_from(JobState::Publishing, |_| {}, JobState::Succeeded).await;
    restart_from(
        JobState::Publishing,
        |job| {
            job.native_nvidia_closure
                .as_mut()
                .unwrap()
                .native_cancellation = true
        },
        JobState::Interrupted,
    )
    .await;
}
