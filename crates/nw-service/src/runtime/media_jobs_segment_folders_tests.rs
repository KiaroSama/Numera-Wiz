//! Deterministic offline coverage tests for `media_jobs`, `browser_segment`, and `folders`.
use super::*;
use nw_domain::{
    commands::ProjectRef,
    execution::RemuxProgress,
    ingest::{CompanionIntakePolicy, FolderEntryKind, FolderEntryOutcome, RegisterFolderInput},
    media::{
        AudioCodec, AudioIntent, ComponentIdentity, Container, Destination, MediaTools,
        OutputIntent, RenderInput, VideoCodec,
    },
    preview::{ProgramPreviewResolution, ProgramSegmentInput, SourceSegmentInput},
    records::StagingIntent,
    time::{Rational, TimeRange},
};

fn err_code<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("expected error"),
        Err(error) => error.code,
    }
}

fn one_sec() -> TimeRange {
    TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1, 1).unwrap(),
    }
}

fn build_sha() -> String {
    let exe = std::env::current_exe().expect("exe");
    files::identity(&exe, &CancellationToken::new())
        .unwrap()
        .sha256
}

fn canon_text(path: &Path) -> String {
    files::path_text(&std::fs::canonicalize(path).unwrap()).unwrap()
}

fn profile_with(id: &str, principal: &str, root: &str, cmds: &[&str]) -> AccessProfile {
    AccessProfile {
        schema_version: 2,
        id: id.into(),
        name: id.into(),
        principal: principal.into(),
        revision: 1,
        enabled: true,
        client_sessions: false,
        mode: ProfileMode::Operate,
        owned_object_access: true,
        allowed_command_ids: cmds.iter().map(|s| (*s).into()).collect(),
        object_grants: Vec::new(),
        read_roots: vec![root.into()],
        write_roots: vec![root.into()],
    }
}

fn v1_tools() -> MediaTools {
    let strs = |xs: &[&str]| xs.iter().map(|s| (*s).into()).collect();
    MediaTools {
        ffmpeg: ComponentIdentity {
            sha256: "a".repeat(64),
            bytes: "1024".into(),
        },
        ffprobe: ComponentIdentity {
            sha256: "b".repeat(64),
            bytes: "2048".into(),
        },
        filters: strs(nw_domain::media::FILTERS),
        encoders: strs(nw_domain::media::ENCODERS),
        muxers: strs(nw_domain::media::MUXERS),
    }
}

async fn open_v1() -> (tempfile::TempDir, Arc<Service>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let svc = Service::open_runtime(dir.path().to_owned(), None, true, true)
        .await
        .expect("open runtime");
    svc.store.require_media_floor().expect("v1 floor");
    svc.cold_custody_recovered.store(true, Ordering::Release);
    (dir, svc)
}

async fn wcmd(
    svc: &Arc<Service>,
    ctx: &Context,
    scope: &str,
    proj: Option<(&str, &str)>,
    cmd: &str,
    key: &str,
    params: Value,
) -> Response {
    let mut req = Request::query(cmd, params);
    req.replay_scope = Some(scope.into());
    req.idempotency_key = Some(key.into());
    req.project = proj.map(|(id, rev)| ProjectRef {
        id: id.into(),
        expected_revision: Some(rev.into()),
    });
    svc.dispatch(ctx.clone(), req).await
}

async fn setup_proj(
    svc: &Arc<Service>,
    width: u32,
    height: u32,
) -> (Context, String, String, String, String) {
    let owner = svc.owner();
    let scope = svc
        .store
        .issue_scope_with_clock(&owner.principal, || svc.clock.now())
        .unwrap();
    let p = wcmd(
        svc,
        &owner,
        &scope,
        None,
        "projects.create",
        "mj-p",
        json!({"name":"MJ Cov"}),
    )
    .await;
    assert!(p.ok, "{:?}", p.error);
    let pid = p.result.unwrap()["project_id"].as_str().unwrap().to_owned();
    let s = wcmd(
        svc,
        &owner,
        &scope,
        Some((&pid, "0")),
        "sequences.create",
        "mj-s",
        json!({"name":"Main","settings":{"width":width,"height":height,"frame_rate":{"num":"25","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"V1"}]}),
    )
    .await;
    assert!(s.ok, "{:?}", s.error);
    let sv = s.result.unwrap();
    let sid = sv["created"]["sequence_id"].as_str().unwrap().to_owned();
    let tid = sv["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let c = wcmd(
        svc,
        &owner,
        &scope,
        Some((&pid, "1")),
        "clips.place",
        "mj-c",
        json!({"sequence_id":sid,"track_id":tid,"source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"2","den":"1"}},"source_range":{"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}},"sequence_start":{"num":"0","den":"1"},"collision":"reject"}),
    )
    .await;
    assert!(c.ok, "{:?}", c.error);
    let rev = c.result.unwrap()["revision"].as_str().unwrap().to_owned();
    (owner, scope, pid, sid, rev)
}

fn compile_v1(
    svc: &Service,
    owner: &Context,
    pid: &str,
    sid: &str,
    rev: &str,
    build: &str,
    now: u64,
) -> nw_domain::media::MediaPlanV1 {
    let read = svc.read_project(owner, pid, ObjectAction::Read).unwrap();
    let input = RenderInput {
        sequence_id: nw_domain::projects::EntityId::parse(sid).unwrap(),
        revision: nw_domain::projects::Revision::parse(rev).unwrap(),
        range: one_sec(),
        output: OutputIntent {
            container: Container::Matroska,
            video_codec: VideoCodec::Ffv1,
            audio_codec: AudioCodec::PcmS16le,
            audio: AudioIntent::Silence,
            destination: Destination::Download,
        },
    };
    let cap = nw_domain::media::capture(&read, &input).unwrap();
    nw_domain::media::compile(
        cap,
        v1_tools(),
        svc.store.root_id(),
        &owner.principal,
        build,
        &Uuid::new_v4().to_string(),
        now,
    )
    .unwrap()
}

fn accept_v1(
    svc: &Arc<Service>,
    owner: &Context,
    scope: &str,
    key: &str,
    plan: &nw_domain::media::MediaPlanV1,
) -> (MediaJobV1, PathBuf) {
    let raw = serde_json::to_string(plan).unwrap();
    let accepted = AcceptedMediaPayload::from_json(raw.clone()).unwrap();
    let resources = MediaResourceReservation::estimate(&accepted).unwrap();
    let id = Uuid::new_v4().to_string();
    let exports = nw_platform::security::private_directory(&svc.root.join("exports")).unwrap();
    let parent = files::DirectoryStamp::capture_resolved(&exports).unwrap();
    let out_path = exports.join(format!("media-{id}.mkv"));
    let now = svc.clock.now().unwrap();
    let stages = [
        domain::MEDIA_RENDER_STAGE,
        domain::MEDIA_VERIFY_STAGE,
        domain::MEDIA_PUBLISH_STAGE,
    ]
    .into_iter()
    .map(|sid| MediaStage {
        id: sid.into(),
        state: MediaJobState::Queued,
        invocations: Vec::new(),
    })
    .collect();
    let job = MediaJobV1 {
        envelope_version: 1,
        payload_kind: MediaJobKind::MediaJobV1,
        id: id.clone(),
        creator: owner.principal.clone(),
        plan_id: plan.id.clone(),
        plan_hash: plan.hash.clone(),
        payload_sha256: accepted.raw_sha256.clone(),
        revision: "0".into(),
        accepted_at: now.to_string(),
        queue_ticket: format!("{now:020}/{id}"),
        state: MediaJobState::Queued,
        output: MediaOutputClaim {
            artifact_id: domain::MEDIA_OUTPUT_ARTIFACT.into(),
            job_id: id.clone(),
            principal: owner.principal.clone(),
            output: files::path_text(&out_path).unwrap(),
            parent: parent.object_identity().unwrap(),
        },
        resources,
        stages,
        artifact: MediaArtifact {
            id: domain::MEDIA_OUTPUT_ARTIFACT.into(),
            state: MediaArtifactState::Planned,
            identity: None,
            verification: None,
        },
        owned_staging: None,
        progress: None,
        error: None,
    };
    let auth = ExecutionAuthorization {
        principal: owner.principal.clone(),
        profile: owner.profile.clone(),
        revision: 0,
    };
    let mut req = Request::query("jobs.submit", json!({"media_plan_json": raw}));
    req.replay_scope = Some(scope.into());
    req.idempotency_key = Some(key.into());
    svc.store
        .accept_media_with_clock(
            &req,
            &job,
            &accepted,
            &auth,
            &CancellationToken::new(),
            || svc.clock.now(),
        )
        .unwrap();
    (job, out_path)
}

fn new_staging(svc: &Service) -> PathBuf {
    let name = format!(".numera-job-{}", Uuid::new_v4());
    nw_platform::security::private_directory(&svc.root.join("exports").join(name)).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn media_jobs_helpers_recompile_and_submit_validate_guards() {
    let (dir, svc) = open_v1().await;
    let (owner, _scope, pid, sid, rev) = setup_proj(&svc, 64, 48).await;
    let build = build_sha();
    let now = svc.clock.now().unwrap();
    let plan = compile_v1(&svc, &owner, &pid, &sid, &rev, &build, now);

    assert_eq!(
        err_code(publication_parent(Path::new("rel/out.mkv"))),
        "INVALID_RECORD"
    );
    let file = dir.path().join("not-a-dir.txt");
    std::fs::write(&file, b"x").unwrap();
    assert_eq!(
        err_code(publication_parent(&file.join("out.mkv"))),
        "PUBLICATION_UNCONFIRMED"
    );
    assert_eq!(
        err_code(require_publication_file(dir.path())),
        "PUBLICATION_UNCONFIRMED"
    );
    assert_eq!(
        err_code(require_publication_file(&dir.path().join("missing.mkv"))),
        "PUBLICATION_UNCONFIRMED"
    );
    require_publication_file(&file).unwrap();

    svc.recompile_media(&owner, &plan).unwrap();
    let mut bad_plan = plan.clone();
    bad_plan.hash = "f".repeat(64);
    assert_eq!(
        err_code(svc.recompile_media(&owner, &bad_plan)),
        "INVALID_PLAN"
    );

    let tok = CancellationToken::new();
    let bad_json = Request::query("jobs.submit", json!({"media_plan_json":"{bad"}));
    assert!(!err_code(svc.submit_media(owner.clone(), bad_json, tok.clone(), None)).is_empty());
    let mut intruder = owner.clone();
    intruder.principal = "intruder".into();
    let scope = svc
        .store
        .issue_scope_with_clock(&owner.principal, || svc.clock.now())
        .unwrap();
    let mut req = Request::query(
        "jobs.submit",
        json!({"media_plan_json": serde_json::to_string(&plan).unwrap()}),
    );
    req.replay_scope = Some(scope.clone());
    req.idempotency_key = Some("mj-submit".into());
    assert_eq!(
        err_code(svc.submit_media(intruder, req.clone(), tok.clone(), None)),
        "PERMISSION_DENIED"
    );
    let exp = compile_v1(
        &svc,
        &owner,
        &pid,
        &sid,
        &rev,
        &build,
        now.saturating_sub(1000),
    );
    let mut exp_req = Request::query(
        "jobs.submit",
        json!({"media_plan_json": serde_json::to_string(&exp).unwrap()}),
    );
    exp_req.replay_scope = Some(scope);
    exp_req.idempotency_key = Some("mj-submit-exp".into());
    assert_eq!(
        err_code(svc.submit_media(owner.clone(), exp_req, tok.clone(), None)),
        "PLAN_EXPIRED"
    );
    assert_eq!(
        err_code(svc.submit_media(owner, req, tok, None)),
        "COMPONENT_UNAVAILABLE"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn media_execution_event_paths_run_and_reconcile_cover_v1_lifecycle() {
    let (_dir, svc) = open_v1().await;
    let (owner, scope, pid, sid, rev) = setup_proj(&svc, 64, 48).await;
    let plan = compile_v1(
        &svc,
        &owner,
        &pid,
        &sid,
        &rev,
        &build_sha(),
        svc.clock.now().unwrap(),
    );
    let (job, out) = accept_v1(&svc, &owner, &scope, "mj-ev-1", &plan);

    svc.validate_media_job_paths(&job).unwrap();
    let mut bad_p = job.clone();
    bad_p.output.output = "/tmp/escape.mkv".into();
    assert_eq!(
        err_code(svc.validate_media_job_paths(&bad_p)),
        "TARGET_CHANGED"
    );
    let mut bad_n = job.clone();
    bad_n.output.output = files::path_text(&svc.root.join("exports").join("wrong.mkv")).unwrap();
    assert_eq!(
        err_code(svc.validate_media_job_paths(&bad_n)),
        "TARGET_CHANGED"
    );

    let fault = super::scheduler::FAIL_MEDIA_V1_START_READ;
    svc.dispatch_faults.fetch_or(fault, Ordering::Release);
    let retry = svc
        .run_media_job(&job.id, CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(retry, MediaDispatch::RetryRead(_)));
    svc.dispatch_faults.fetch_and(!fault, Ordering::Release);
    assert_eq!(
        err_code(svc.run_media_job(&job.id, CancellationToken::new()).await),
        "COMPONENT_UNAVAILABLE"
    );

    let r = domain::MEDIA_RENDER_STAGE;
    let o = domain::MEDIA_OUTPUT_ARTIFACT;
    let ev = |s: &str, a: &str, f: MediaExecutionFact| MediaExecutionEvent {
        job_id: job.id.clone(),
        stage_id: s.into(),
        artifact_id: a.into(),
        fact: f,
    };
    let send = |s: &str, a: &str, f: MediaExecutionFact| svc.media_execution_event(ev(s, a, f));
    assert_eq!(
        err_code(send("bogus", o, MediaExecutionFact::Running)),
        "INVALID_JOB_TRANSITION"
    );
    assert_eq!(
        err_code(send(r, "wrong", MediaExecutionFact::Running)),
        "INVALID_JOB_TRANSITION"
    );
    assert_eq!(
        err_code(send(r, o, MediaExecutionFact::Running)),
        "INVALID_JOB_TRANSITION"
    );
    let bad_dir = svc.root.join("exports").join("not-numera");
    let bad_st = StagingIntent {
        job_id: job.id.clone(),
        directory: files::path_text(&bad_dir).unwrap(),
        payload: files::path_text(&bad_dir.join("payload.mkv")).unwrap(),
    };
    assert_eq!(
        err_code(send(r, o, MediaExecutionFact::StagingIntent(bad_st))),
        "INVALID_JOB_TRANSITION"
    );

    let st_dir = new_staging(&svc);
    let st = StagingIntent {
        job_id: job.id.clone(),
        directory: files::path_text(&st_dir).unwrap(),
        payload: files::path_text(&st_dir.join("payload.mkv")).unwrap(),
    };
    send(r, o, MediaExecutionFact::StagingIntent(st)).unwrap();
    let bad_prep = MediaExecutionFact::Prepared {
        executable_sha256: "f".repeat(64),
        argv: vec!["ff".into()],
    };
    assert_eq!(err_code(send(r, o, bad_prep)), "INVALID_JOB_TRANSITION");
    let ok_prep = MediaExecutionFact::Prepared {
        executable_sha256: "a".repeat(64),
        argv: vec!["ffmpeg".into(), "-version".into()],
    };
    send(r, o, ok_prep).unwrap();
    send(r, o, MediaExecutionFact::Running).unwrap();
    let prog = RemuxProgress {
        reported_out_time_us: Some("500000".into()),
        output_bytes: Some("1024".into()),
        reported_frame_count: Some("12".into()),
        elapsed_ms: "100".into(),
        coalesced_updates: "1".into(),
        process_progress_ended: false,
    };
    send(r, o, MediaExecutionFact::Progress(prog)).unwrap();
    send("verify", o, MediaExecutionFact::Verifying).unwrap();

    let proof = st_dir.join(format!(".numera-proof-{}", Uuid::new_v4()));
    std::fs::write(&proof, b"verified v1 bytes").unwrap();
    std::fs::hard_link(&proof, &out).unwrap();
    let fence = Publication {
        read_purpose_version: 1,
        job_id: job.id.clone(),
        proof: files::path_text(&proof).unwrap(),
        output: files::path_text(&out).unwrap(),
        identity: files::identity(&out, &CancellationToken::new()).unwrap(),
        verified: "verified-v1".into(),
        published: false,
    };
    assert_eq!(
        err_code(send(r, o, MediaExecutionFact::Fence(fence.clone()))),
        "INVALID_JOB_TRANSITION"
    );
    send(
        domain::MEDIA_PUBLISH_STAGE,
        o,
        MediaExecutionFact::Fence(fence),
    )
    .unwrap();
    let StoredJob::MediaV1(pub_job) = svc.store.inspect_execution(&job.id).unwrap() else {
        panic!("v1");
    };
    let view = svc.media_job_view(&pub_job);
    assert_eq!(view["stages"][0]["invocations"][0]["argument_count"], 2);
    assert!(view["progress"].is_object());
    svc.reconcile_media(&pub_job).unwrap();
    let StoredJob::MediaV1(done) = svc.store.inspect_execution(&job.id).unwrap() else {
        panic!("v1");
    };
    assert_eq!(done.state, MediaJobState::Succeeded);
    assert_eq!(
        err_code(send(r, o, MediaExecutionFact::Running)),
        "INVALID_JOB_TRANSITION"
    );

    let (job2, out2) = accept_v1(&svc, &owner, &scope, "mj-ev-2", &plan);
    let st2 = new_staging(&svc);
    let proof2 = st2.join(format!(".numera-proof-{}", Uuid::new_v4()));
    std::fs::write(&proof2, b"proof2").unwrap();
    let mut id2 = files::identity(&proof2, &CancellationToken::new()).unwrap();
    id2.path = files::path_text(&out2).unwrap();
    svc.store
        .update_media_job(&job2.id, |j| {
            j.state = MediaJobState::Publishing;
            j.stages[1].state = MediaJobState::Succeeded;
            j.stages[2].state = MediaJobState::Publishing;
            j.artifact.state = MediaArtifactState::Publishing;
            j.artifact.identity = Some(id2.clone());
            j.artifact.verification = Some("v2".into());
            j.owned_staging = Some(StagingIntent {
                job_id: job2.id.clone(),
                directory: files::path_text(&st2).unwrap(),
                payload: files::path_text(&st2.join("payload.mkv")).unwrap(),
            });
            Ok(())
        })
        .unwrap();
    let pub_rec = Publication {
        read_purpose_version: 1,
        job_id: job2.id.clone(),
        proof: files::path_text(&proof2).unwrap(),
        output: id2.path.clone(),
        identity: id2,
        verified: "v2".into(),
        published: false,
    };
    svc.store
        .put(&format!("publication/{}/output", job2.id), &pub_rec)
        .unwrap();
    let StoredJob::MediaV1(pub2) = svc.store.inspect_execution(&job2.id).unwrap() else {
        panic!("v1");
    };
    svc.reconcile_media(&pub2).unwrap();
    let StoredJob::MediaV1(after2) = svc.store.inspect_execution(&job2.id).unwrap() else {
        panic!("v1");
    };
    assert_eq!(after2.state, MediaJobState::Interrupted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_segment_guards_capacity_and_oversized_raster_fail_closed() {
    let (dir, svc) = open_v1().await;
    let (owner, _scope, pid, sid, rev) = setup_proj(&svc, 64, 48).await;
    let sel = ProgramSegmentInput {
        sequence_id: nw_domain::projects::EntityId::parse(&sid).unwrap(),
        revision: nw_domain::projects::Revision::parse(&rev).unwrap(),
        range: TimeRange {
            start: Rational::ZERO,
            end: Rational::new(601, 1).unwrap(),
        },
        resolution: ProgramPreviewResolution::Compact,
    };
    assert_eq!(
        err_code(svc.browser_playback_manifest(&owner, &pid, sel.clone())),
        "RESOURCE_LIMIT"
    );
    let mut sel = sel;
    sel.range = one_sec();
    let mut inv = sel.clone();
    inv.range = TimeRange {
        start: Rational::new(1, 1).unwrap(),
        end: Rational::ZERO,
    };
    let tok = CancellationToken::new();
    assert!(!err_code(svc.browser_playback_manifest(&owner, &pid, inv.clone())).is_empty());
    assert!(
        !err_code(svc.prepare_browser_program_segment(&owner, &pid, inv, tok.clone())).is_empty()
    );

    let root = canon_text(dir.path());
    svc.store
        .put(
            "profile/no-prev",
            &profile_with("no-prev", "np", &root, &["projects.list"]),
        )
        .unwrap();
    let denied = svc.profile_context("no-prev").unwrap();
    assert_eq!(
        err_code(svc.browser_playback_manifest(&denied, &pid, sel.clone())),
        "PERMISSION_DENIED"
    );
    assert_eq!(
        err_code(svc.prepare_browser_program_segment(&denied, &pid, sel.clone(), tok.clone())),
        "PERMISSION_DENIED"
    );

    let avail = svc.browser_captures.available_permits() as u32;
    let permits = svc
        .browser_captures
        .clone()
        .acquire_many_owned(avail)
        .await
        .unwrap();
    assert_eq!(
        err_code(svc.prepare_browser_program_segment(&owner, &pid, sel, tok.clone())),
        "RESOURCE_LIMIT"
    );
    let src = SourceSegmentInput {
        asset_id: Uuid::new_v4().to_string(),
        video_stream: 0,
        audio_stream: None,
    };
    assert_eq!(
        err_code(svc.prepare_browser_source_segment(&owner, src.clone(), tok.clone())),
        "RESOURCE_LIMIT"
    );
    drop(permits);
    assert_eq!(
        err_code(svc.prepare_browser_source_segment(&owner, src, tok)),
        "OBJECT_NOT_FOUND"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn folders_depth_exclusions_cancel_quota_and_receipt_edge_cases() {
    let (_dir, svc) = open_v1().await;
    let intake_dir = tempfile::tempdir().expect("intake tempdir");
    let intake = intake_dir.path().join("intake");
    std::fs::create_dir_all(intake.join("sub").join("nested")).unwrap();
    std::fs::write(intake.join("sub").join("nested").join("d.txt"), b"d").unwrap();
    std::fs::write(intake.join("clip.mkv"), b"not real mkv").unwrap();
    std::fs::write(intake.join("readme.txt"), b"ok").unwrap();
    let mut deep = intake.join("chain");
    for i in 0..20 {
        deep = deep.join(format!("d{i}"));
    }
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("leaf.txt"), b"leaf").unwrap();

    let intake_root = canon_text(&intake);
    let owner = svc.owner();
    let scope = svc
        .store
        .issue_scope_with_clock(&owner.principal, || svc.clock.now())
        .unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let mut c_req = Request::query(
        "assets.register_folder",
        json!({"path":intake_root,"recursive":true,"companion_policy":"inventory","exclude_relative":["sub"]}),
    );
    c_req.replay_scope = Some(scope.clone());
    c_req.idempotency_key = Some("fld-cancel".into());
    assert_eq!(
        err_code(svc.folder_command(&owner, &c_req, &cancel)),
        "CANCELLED"
    );

    let avail = svc.batch_preflights.available_permits() as u32;
    let held = svc
        .batch_preflights
        .clone()
        .acquire_many_owned(avail)
        .await
        .unwrap();
    let mut busy = c_req;
    busy.replay_scope = Some(scope.clone());
    busy.idempotency_key = Some("fld-busy".into());
    assert_eq!(
        err_code(svc.folder_command(&owner, &busy, &CancellationToken::new())),
        "RESOURCE_LIMIT"
    );
    drop(held);

    let input = RegisterFolderInput {
        path: intake_root,
        recursive: true,
        companion_policy: CompanionIntakePolicy::Inventory,
        exclude_relative: vec!["sub".into()],
        probe_timeout: None,
    };
    let mut s_req = Request::query("assets.register_folder", json!(input));
    s_req.replay_scope = Some(scope);
    s_req.idempotency_key = Some("fld-deep-1".into());
    let resp = svc
        .folder_command(&owner, &s_req, &CancellationToken::new())
        .unwrap();
    let sid = resp.result.unwrap()["id"].as_str().unwrap().to_owned();
    let snap = svc.read_folder(&owner, &sid).unwrap();
    assert!(!snap.complete);
    let has = |f: fn(&nw_domain::ingest::FolderEntry) -> bool| snap.entries.iter().any(f);
    assert!(has(|e| e.relative_path == "clip.mkv"
        && e.kind == FolderEntryKind::Media
        && e.outcome == FolderEntryOutcome::ProbeFailed));
    assert!(has(
        |e| e.relative_path == "sub" && e.outcome == FolderEntryOutcome::Excluded
    ));
    assert!(has(
        |e| e.kind == FolderEntryKind::Directory && e.outcome == FolderEntryOutcome::Rejected
    ));

    let mut bad = snap.clone();
    bad.data_root = Uuid::new_v4().to_string();
    svc.store
        .put(&named("folder", &snap.id).unwrap(), &bad)
        .unwrap();
    assert_eq!(
        err_code(svc.read_folder(&owner, &snap.id)),
        "INVALID_RECORD"
    );
    let bad_rcpt = Response::success("req-bad", json!({"id": snap.id}));
    assert_eq!(
        err_code(svc.folder_receipt_readable(&owner, &bad_rcpt)),
        "INVALID_RECORD"
    );

    let in_req = Request::query(
        "assets.register_folder",
        json!({"path":canon_text(&svc.root),"recursive":false,"companion_policy":"inventory","exclude_relative":[]}),
    );
    assert_eq!(
        err_code(svc.folder_command(&owner, &in_req, &CancellationToken::new())),
        "PATH_DENIED"
    );
}
