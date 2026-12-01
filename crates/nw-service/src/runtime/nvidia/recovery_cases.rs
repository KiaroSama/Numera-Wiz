//! Exercise the durable settlement record across a real owner restart.
use super::*;
use nw_domain::{execution::NativeNvidiaClosure, records::StagingIntent};

async fn restart_after(mutate: fn(&mut Job), expected_state: JobState) {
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
    assert_eq!(
        service
            .guard_nvidia_submission(&owner, &plan)
            .unwrap_err()
            .code,
        "GPU_ROUTE_UNAVAILABLE"
    );

    let id = Uuid::new_v4().to_string();
    let directory = Path::new(&plan.output)
        .parent()
        .unwrap()
        .join(format!(".numera-job-{}", Uuid::new_v4()));
    let payload = directory.join("payload.mkv");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(&payload, b"retained staged bytes").unwrap();
    std::fs::write(&output, b"existing destination").unwrap();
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
    // Seed the retained Running phase as the intentionally closed route cannot submit work.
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
                creator: owner.principal,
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
    mutate(&mut fixture);
    if expected_state == JobState::Interrupted {
        service
            .execution_event(
                &id,
                ExecutionEvent::NativeNvidiaClosed(fixture.native_nvidia_closure.clone().unwrap()),
            )
            .unwrap();
    } else {
        service.store.put(&key, &fixture).unwrap();
    }
    drop(service);

    let restarted = Service::open(root.path().join("data"), None).await.unwrap();
    let recovered = restarted.store.inspect_job(&id).unwrap();
    assert_eq!(recovered.state, expected_state);
    assert_eq!(
        recovered.native_nvidia_closure,
        fixture.native_nvidia_closure
    );
    assert!(recovered.artifact.is_none() && recovered.verification.is_none());
    assert_eq!(std::fs::read(&payload).unwrap(), b"retained staged bytes");
    assert_eq!(std::fs::read(&output).unwrap(), b"existing destination");
    let publication: Option<Publication> = restarted
        .store
        .get(&named("publication", &id).unwrap())
        .unwrap();
    assert!(publication.is_none());
    let quarantined = expected_state == JobState::Running;
    assert_eq!(
        restarted.execution_quarantined.load(Ordering::Acquire),
        quarantined
    );
    assert_eq!(restarted.heavy.try_acquire().is_err(), quarantined);
    if quarantined {
        assert_eq!(
            recovered.error.map(|e| e.code),
            fixture.error.map(|e| e.code)
        );
    } else {
        assert_eq!(recovered.error.unwrap().code, "OWNER_INTERRUPTED");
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
}
