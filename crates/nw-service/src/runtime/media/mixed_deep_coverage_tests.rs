//! Deep deterministic offline coverage tests for `runtime::media::mixed`.
use super::*;
use nw_domain::{
    commands::ProjectRef,
    media::{
        AudioCodec, CaptionMux, ComponentIdentity, Container, Destination, MediaPlanV2,
        MixedOutput, MixedReview, MixedTools, RenderContractV2, VideoCodec,
    },
    media_execution::MediaJobState,
    mux::{Stream, StreamKind},
    projects::{EntityId, Revision, TrackKind},
    time::{Rational, TimeRange},
};
use std::collections::{BTreeMap, BTreeSet};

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

fn tools() -> MixedTools {
    MixedTools {
        ffmpeg: ComponentIdentity {
            sha256: "a".repeat(64),
            bytes: "1024".into(),
        },
        ffprobe: ComponentIdentity {
            sha256: "b".repeat(64),
            bytes: "2048".into(),
        },
        profile_sha256: "c".repeat(64),
    }
}

fn out_spec(captions: Option<CaptionMux>) -> MixedOutput {
    MixedOutput {
        container: Container::Matroska,
        video_codec: VideoCodec::Ffv1,
        audio_codec: AudioCodec::PcmS16le,
        destination: Destination::Download,
        captions,
    }
}

async fn open_v2() -> (tempfile::TempDir, Arc<Service>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let svc = Service::open_runtime(dir.path().to_owned(), None, true, true)
        .await
        .expect("open runtime");
    let owner = svc.owner();
    let scope = svc
        .store
        .issue_scope_with_clock(&owner.principal, || svc.clock.now())
        .unwrap();
    let plan = svc
        .dispatch(
            owner.clone(),
            Request::query(
                "maintenance.media_v2.plan",
                json!({"kind":"media_initialization_v2"}),
            ),
        )
        .await;
    assert!(plan.ok, "{:?}", plan.error);
    let mut acc = Request::query(
        "maintenance.media_v2.accept",
        json!({"plan": plan.result.unwrap()}),
    );
    acc.replay_scope = Some(scope);
    acc.idempotency_key = Some("md-enable-v2".into());
    let done = svc.dispatch(owner, acc).await;
    assert!(done.ok, "{:?}", done.error);
    svc.store.require_mixed_media_floor().expect("v2 floor");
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

async fn setup_proj(svc: &Arc<Service>) -> (Context, String, String, String, String, String) {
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
        "md-p",
        json!({"name":"Mixed Deep"}),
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
        "md-s",
        json!({"name":"Main","settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"V1"},{"kind":"video","name":"V2"}]}),
    )
    .await;
    assert!(s.ok, "{:?}", s.error);
    let sv = s.result.unwrap();
    let sid = sv["created"]["sequence_id"].as_str().unwrap().to_owned();
    let t1 = sv["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let t2 = sv["created"]["tracks"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let c = wcmd(
        svc,
        &owner,
        &scope,
        Some((&pid, "1")),
        "clips.place",
        "md-c",
        json!({"sequence_id":sid,"track_id":t1,"source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"2","den":"1"}},"source_range":{"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}},"sequence_start":{"num":"0","den":"1"},"collision":"reject"}),
    )
    .await;
    assert!(c.ok, "{:?}", c.error);
    let rev = c.result.unwrap()["revision"].as_str().unwrap().to_owned();
    (owner, scope, pid, sid, t2, rev)
}

fn put_video(
    svc: &Service,
    dir: &Path,
    creator: &str,
    name: &str,
    obj: bool,
) -> (Asset, PathBuf, String) {
    let raw = dir.join(name);
    std::fs::write(&raw, b"synthetic matroska video bytes").unwrap();
    let path = files::source_path(&raw).unwrap();
    let identity = files::identity(&path, &CancellationToken::new()).unwrap();
    let source_object = obj.then(|| files::source_object(&path).unwrap());
    let stream = Stream {
        index: 0,
        kind: StreamKind::Video,
        codec: "ffv1".into(),
        tags: BTreeMap::new(),
        dispositions: BTreeSet::new(),
    };
    let details = BTreeMap::from([(
        0,
        json!({"time_base":"1/24","start_pts":0,"width":64,"height":48,"pix_fmt":"yuv420p"}),
    )]);
    let probe = nw_domain::records::MediaProbe {
        probe_timeout: None,
        streams: vec![stream],
        stream_details: details,
        format: "matroska".into(),
        container_duration: Some(Rational::new(2, 1).unwrap()),
        global_tags: BTreeMap::new(),
        chapters: json!([]),
        verification_scope: "unit-fixture".into(),
    };
    let asset = Asset {
        id: Uuid::new_v4().to_string(),
        creator: creator.into(),
        source_object,
        display_name: name.into(),
        identity,
        probe,
    };
    let key = named("asset", &asset.id).unwrap();
    svc.store.put(&key, &asset).unwrap();
    let hash = svc.store.project_fact_hash(&key).unwrap();
    (asset, path, hash)
}

fn vid_occ(asset: &Asset, content_sha256: String) -> CapturedOccurrence {
    let r = one_sec();
    CapturedOccurrence {
        id: EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
        occurrence_id: EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
        source_id: EntityId::parse(&asset.id).unwrap(),
        sequence_range: r,
        source_range: r,
        rate: Rational::new(24, 1).unwrap(),
        source: OccurrenceSource::Registered {
            asset_id: asset.id.clone(),
            content_sha256,
            probe_sha256: nw_domain::projects::hash(&serde_json::to_vec(&asset.probe).unwrap()),
            stream_index: 0,
            media_kind: TrackKind::Video,
            source_clock: None,
        },
        picture_effects: Vec::new(),
        straight_alpha: None,
        gain_centidb: 0,
    }
}

fn compile_solid(
    svc: &Service,
    owner: &Context,
    pid: &str,
    sid: &str,
    rev: &str,
    build: &str,
) -> (RenderContractV2, MediaPlanV2, MixedCapture) {
    let range = one_sec();
    let read = svc.read_project(owner, pid, ObjectAction::Read).unwrap();
    let cap = capture_mixed(
        &read,
        &EntityId::parse(sid).unwrap(),
        Revision::parse(rev).unwrap(),
        range,
    )
    .unwrap();
    let input = RenderContractV2 {
        contract_kind: nw_domain::media::MixedKind::MediaV2,
        sequence_id: EntityId::parse(sid).unwrap(),
        revision: Revision::parse(rev).unwrap(),
        range,
        output: out_spec(None),
    };
    let rev_ctx = MixedReview {
        root_id: svc.store.root_id(),
        application_build: build,
        principal: &owner.principal,
        id: &Uuid::new_v4().to_string(),
        now: svc.clock.now().unwrap(),
    };
    let plan = MediaPlanV2::compile(&input, cap.clone(), Vec::new(), tools(), rev_ctx).unwrap();
    (input, plan, cap)
}

fn accept_v2(
    svc: &Arc<Service>,
    owner: &Context,
    scope: &str,
    key: &str,
    plan: &MediaPlanV2,
    sources: Vec<MixedOriginal>,
) -> (String, PathBuf, files::DirectoryStamp) {
    let id = Uuid::new_v4().to_string();
    let exports = nw_platform::security::private_directory(&svc.root.join("exports")).unwrap();
    let parent = files::DirectoryStamp::capture_resolved(&exports).unwrap();
    let out_path = exports.join(format!("media-{id}.mkv"));
    let out_text = files::path_text(&out_path).unwrap();
    let raw = serde_json::to_string(plan).unwrap();
    let raw_sha = nw_domain::projects::hash(raw.as_bytes());
    let orig = MixedOriginalBindings {
        schema_version: 2,
        job_id: id.clone(),
        root_id: svc.store.root_id().to_owned(),
        principal: owner.principal.clone(),
        raw_plan_sha256: raw_sha.clone(),
        plan_hash: plan.hash.clone(),
        sources,
    };
    let orig_sha = orig.digest().unwrap();
    let payload = AcceptedMixedPayload {
        schema_version: 2,
        job_id: id.clone(),
        root_id: orig.root_id.clone(),
        principal: owner.principal.clone(),
        raw_plan: raw.clone(),
        raw_plan_sha256: raw_sha.clone(),
        plan_hash: plan.hash.clone(),
        original_bindings_sha256: orig_sha.clone(),
    };
    let auth = MixedExecutionAuthority {
        schema_version: 2,
        job_id: id.clone(),
        root_id: orig.root_id.clone(),
        principal: owner.principal.clone(),
        profile: owner.profile.clone(),
        plan_hash: plan.hash.clone(),
        raw_plan_sha256: raw_sha.clone(),
        original_bindings_sha256: orig_sha.clone(),
        output: out_text.clone(),
        output_parent: parent.object_identity().unwrap(),
    };
    let job = MediaJobV2 {
        envelope_version: 2,
        payload_kind: MixedJobKind::MediaJobV2,
        id: id.clone(),
        creator: owner.principal.clone(),
        plan_id: plan.id.clone(),
        state: MediaJobState::Queued,
        accepted_at: "0".into(),
        queue_ticket: String::new(),
        revision: "0".into(),
        output: out_text,
        raw_plan_sha256: raw_sha,
        plan_hash: plan.hash.clone(),
        original_bindings_sha256: orig_sha,
        reservation: MixedReservation {
            schema_version: 2,
            decoded_output_bytes: plan.payload.resources.decoded_output_bytes.clone(),
            retained_buffer_bytes: "8192".into(),
            source_count: orig.sources.len(),
        },
        owned_staging: None,
        artifact: None,
        error: None,
    };
    let mut req = Request::query("jobs.submit", json!({"media_plan_json": raw}));
    req.replay_scope = Some(scope.into());
    req.idempotency_key = Some(key.into());
    let acc = nw_store::MixedAcceptance {
        job: &job,
        payload: &payload,
        originals: &orig,
        authority: &auth,
    };
    svc.store
        .accept_mixed_with_clock(&owner.principal, &req, acc, || svc.clock.now())
        .unwrap();
    (id, out_path, parent)
}

async fn fence_v2(
    svc: &Arc<Service>,
    owner: &Context,
    scope: &str,
    key: &str,
    plan: &MediaPlanV2,
    link_out: bool,
) -> MediaJobV2 {
    let (id, out, dest) = accept_v2(svc, owner, scope, key, plan, Vec::new());
    svc.store
        .advance_mixed_job(&id, MediaJobState::Preparing, None)
        .unwrap();
    let ws = svc.start_mixed_run(&id, dest).await.unwrap();
    svc.advance_mixed_run(&id, MediaJobState::Verifying)
        .await
        .unwrap();
    let proof = ws.path().join(format!(".numera-proof-{}", Uuid::new_v4()));
    std::fs::write(&proof, b"verified mixed bytes").unwrap();
    let mut ident = files::identity(&proof, &CancellationToken::new()).unwrap();
    ident.path = files::path_text(&out).unwrap();
    if link_out {
        std::fs::hard_link(&proof, &out).unwrap();
    }
    svc.store
        .fence_mixed_publication(&Publication {
            read_purpose_version: 1,
            job_id: id.clone(),
            proof: files::path_text(&proof).unwrap(),
            output: ident.path.clone(),
            identity: ident,
            verified: "verified-mixed".into(),
            published: false,
        })
        .unwrap();
    svc.store.inspect_mixed_execution(&id).unwrap().job
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bind_mixed_inputs_covers_dedup_missing_object_and_disagreement() {
    let (dir, svc) = open_v2().await;
    let owner = svc.owner();
    let cancel = CancellationToken::new();
    let (no_obj, _, _) = put_video(&svc, dir.path(), &owner.principal, "noobj.mkv", false);
    let occ_no = vid_occ(&no_obj, no_obj.identity.sha256.clone());
    assert_eq!(
        err_code(svc.bind_mixed_inputs(&owner, std::iter::once(&occ_no), &cancel)),
        "INVALID_PLAN"
    );

    let (asset, _, _) = put_video(&svc, dir.path(), &owner.principal, "ok.mkv", true);
    let occ = vid_occ(&asset, asset.identity.sha256.clone());
    let bound = svc
        .bind_mixed_inputs(&owner, [occ.clone(), occ.clone()].iter(), &cancel)
        .unwrap();
    assert_eq!((bound.originals.len(), bound.bindings.len()), (1, 1));
    bound.revalidate(&svc, &owner).unwrap();

    let mut bad = occ.clone();
    if let OccurrenceSource::Registered { content_sha256, .. } = &mut bad.source {
        *content_sha256 = "f".repeat(64);
    }
    assert_eq!(
        err_code(svc.bind_mixed_inputs(&owner, [occ, bad].iter(), &cancel)),
        "SOURCE_CHANGED"
    );

    let mut other = owner.clone();
    other.principal = "other-principal".into();
    assert_eq!(
        err_code(bound.revalidate(&svc, &other)),
        "PERMISSION_DENIED"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capture_captions_prepare_review_and_submit_mixed_media_validate_guards() {
    let (_dir, svc) = open_v2().await;
    let (owner, scope, pid, sid, _t2, rev) = setup_proj(&svc).await;
    let (input, plan, cap) = compile_solid(&svc, &owner, &pid, &sid, &rev, &build_sha());
    let read = svc.read_project(&owner, &pid, ObjectAction::Read).unwrap();
    assert!(capture_captions(&read, &input).unwrap().is_none());
    let mut with_caps = input.clone();
    with_caps.output.captions = Some(CaptionMux::Subrip);
    assert!(!err_code(capture_captions(&read, &with_caps)).is_empty());
    drop(read);

    let tok = CancellationToken::new();
    assert_eq!(
        err_code(svc.qualify_mixed_review_tools(&cap, false, &tok)),
        "COMPONENT_UNAVAILABLE"
    );
    let mut req = Request::query("media.review", json!({}));
    req.project = Some(ProjectRef {
        id: pid,
        expected_revision: None,
    });
    assert_eq!(
        err_code(svc.prepare_mixed_review(&owner, &req, &input, &tok)),
        "COMPONENT_UNAVAILABLE"
    );
    assert!(!err_code(svc.prepare_mixed_review(&owner, &req, &with_caps, &tok)).is_empty());
    let mut wrong_rev = input.clone();
    wrong_rev.revision = Revision::parse("999").unwrap();
    assert!(!err_code(svc.prepare_mixed_review(&owner, &req, &wrong_rev, &tok)).is_empty());

    let mut submit = Request::query("jobs.submit", json!({}));
    submit.replay_scope = Some(scope);
    submit.idempotency_key = Some("md-sub-no-eng".into());
    let mut wrong_root = plan.clone();
    wrong_root.payload.root_id = Uuid::new_v4().to_string();
    let wr_raw = serde_json::to_string(&wrong_root).unwrap();
    assert_eq!(
        err_code(svc.submit_mixed_media(
            owner.clone(),
            submit.clone(),
            wr_raw,
            wrong_root,
            tok.clone()
        )),
        "PERMISSION_DENIED"
    );
    let mut stranger = owner.clone();
    stranger.principal = "stranger".into();
    let raw = serde_json::to_string(&plan).unwrap();
    assert_eq!(
        err_code(svc.submit_mixed_media(
            stranger,
            submit.clone(),
            raw.clone(),
            plan.clone(),
            tok.clone()
        )),
        "PERMISSION_DENIED"
    );
    assert_eq!(
        err_code(svc.submit_mixed_media(owner, submit, raw, plan, tok)),
        "COMPONENT_UNAVAILABLE"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_prepare_start_advance_and_run_mixed_job_exercise_state_machine() {
    let (_dir, svc) = open_v2().await;
    let (owner, scope, pid, sid, _t2, rev) = setup_proj(&svc).await;
    let build = build_sha();
    let (_, plan, _) = compile_solid(&svc, &owner, &pid, &sid, &rev, &build);
    let (id, _, _) = accept_v2(&svc, &owner, &scope, "md-sm-1", &plan, Vec::new());

    assert_eq!(
        err_code(svc.read_mixed_run(&id, &"0".repeat(64))),
        "COMPONENT_CHANGED"
    );
    assert_eq!(
        err_code(svc.read_mixed_run(&Uuid::new_v4().to_string(), &build)),
        "OBJECT_NOT_FOUND"
    );
    let (run, dest) = svc.read_mixed_run(&id, &build).unwrap();
    assert_eq!(run.accepted.job.id, id);

    let fault = crate::runtime::scheduler::FAIL_MIXED_START_READ;
    svc.dispatch_faults.fetch_or(fault, Ordering::Release);
    let s1 = Arc::clone(&svc);
    let id_r = id.clone();
    let retry =
        tokio::task::spawn_blocking(move || s1.prepare_mixed_run(&id_r, &CancellationToken::new()))
            .await
            .unwrap()
            .unwrap();
    assert!(matches!(
        retry,
        ControlFlow::Break(MediaDispatch::RetryRead(_))
    ));
    svc.dispatch_faults.fetch_and(!fault, Ordering::Release);

    let s2 = Arc::clone(&svc);
    let id_c = id.clone();
    let cont =
        tokio::task::spawn_blocking(move || s2.prepare_mixed_run(&id_c, &CancellationToken::new()))
            .await
            .unwrap()
            .unwrap();
    assert!(matches!(cont, ControlFlow::Continue(_)));
    let (_, dest2) = svc.read_mixed_run(&id, &build).unwrap();
    let ws = svc.start_mixed_run(&id, dest2).await.unwrap();
    assert!(ws.path().exists());
    assert!(!err_code(svc.start_mixed_run(&id, dest).await).is_empty());
    svc.advance_mixed_run(&id, MediaJobState::Verifying)
        .await
        .unwrap();
    assert!(!err_code(svc.advance_mixed_run(&id, MediaJobState::Queued).await).is_empty());

    let (id2, _, _) = accept_v2(&svc, &owner, &scope, "md-sm-2", &plan, Vec::new());
    assert_eq!(
        err_code(svc.run_mixed_job(&id2, CancellationToken::new()).await),
        "COMPONENT_UNAVAILABLE"
    );
    assert_eq!(
        svc.store.inspect_mixed_execution(&id2).unwrap().job.state,
        MediaJobState::Preparing
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_mixed_run_validates_registered_video_original_and_drift() {
    let (dir, svc) = open_v2().await;
    let (owner, scope, pid, sid, t2, rev) = setup_proj(&svc).await;
    let build = build_sha();
    let (asset, path, row_hash) = put_video(&svc, dir.path(), &owner.principal, "orig.mkv", true);
    let placed = wcmd(
        &svc,
        &owner,
        &scope,
        Some((&pid, &rev)),
        "clips.place",
        "md-pv",
        json!({"sequence_id":sid,"track_id":t2,"source":{"kind":"registered","asset_id":asset.id,"stream_index":0},"source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},"sequence_start":{"num":"0","den":"1"},"collision":"reject"}),
    )
    .await;
    assert!(placed.ok, "{:?}", placed.error);
    let rev2 = placed.result.unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_owned();

    let range = one_sec();
    let read = svc.read_project(&owner, &pid, ObjectAction::Read).unwrap();
    let cap = capture_mixed(
        &read,
        &EntityId::parse(&sid).unwrap(),
        Revision::parse(&rev2).unwrap(),
        range,
    )
    .unwrap();
    drop(read);
    let clips = cap.tracks.iter().flat_map(|t| &t.clips);
    let bound = svc
        .bind_mixed_inputs(&owner, clips, &CancellationToken::new())
        .unwrap();
    let input = RenderContractV2 {
        contract_kind: nw_domain::media::MixedKind::MediaV2,
        sequence_id: EntityId::parse(&sid).unwrap(),
        revision: Revision::parse(&rev2).unwrap(),
        range,
        output: out_spec(None),
    };
    let rev_ctx = MixedReview {
        root_id: svc.store.root_id(),
        application_build: &build,
        principal: &owner.principal,
        id: &Uuid::new_v4().to_string(),
        now: svc.clock.now().unwrap(),
    };
    let plan = MediaPlanV2::compile(&input, cap, bound.bindings.clone(), tools(), rev_ctx).unwrap();
    let held = &bound.originals[&asset.id];
    let orig = MixedOriginal {
        source: bound.bindings[0].clone(),
        original: held.asset.identity.clone(),
        source_purpose: SourcePurpose::NativeFile,
        native_object: held.stamp.object_identity().unwrap(),
        native_parent: files::DirectoryStamp::capture_resolved(path.parent().unwrap())
            .unwrap()
            .object_identity()
            .unwrap(),
    };
    assert_eq!(orig.source.asset_row_sha256, row_hash);
    let (id, _, _) = accept_v2(&svc, &owner, &scope, "md-vid-1", &plan, vec![orig]);
    let (run, _) = svc.read_mixed_run(&id, &build).unwrap();
    assert_eq!(run.originals.len(), 1);
    assert!(!run.originals[0].3);

    let mut mutated = asset.clone();
    mutated.display_name = "tampered.mkv".into();
    svc.store
        .put(&named("asset", &asset.id).unwrap(), &mutated)
        .unwrap();
    assert_eq!(err_code(svc.read_mixed_run(&id, &build)), "SOURCE_CHANGED");
    svc.store
        .put(&named("asset", &asset.id).unwrap(), &asset)
        .unwrap();
    let replacement = path.with_file_name("orig-replacement.mkv");
    std::fs::write(&replacement, b"corrupted replacement bytes").unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::rename(&replacement, &path).unwrap();
    assert_eq!(err_code(svc.read_mixed_run(&id, &build)), "SOURCE_CHANGED");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconcile_and_recover_mixed_job_handle_publishing_preparing_and_cancelling() {
    let (_dir, svc) = open_v2().await;
    let (owner, scope, pid, sid, _t2, rev) = setup_proj(&svc).await;
    let (_, plan, _) = compile_solid(&svc, &owner, &pid, &sid, &rev, &build_sha());

    let ok_job = fence_v2(&svc, &owner, &scope, "md-rec-ok", &plan, true).await;
    svc.reconcile_mixed_job(&ok_job).unwrap();
    assert_eq!(
        svc.store
            .inspect_mixed_execution(&ok_job.id)
            .unwrap()
            .job
            .state,
        MediaJobState::Succeeded
    );

    let miss_job = fence_v2(&svc, &owner, &scope, "md-rec-miss", &plan, false).await;
    let s_miss = Arc::clone(&svc);
    let miss_clone = miss_job.clone();
    tokio::task::spawn_blocking(move || s_miss.recover_mixed_job(&miss_clone))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        svc.store
            .inspect_mixed_execution(&miss_job.id)
            .unwrap()
            .job
            .state,
        MediaJobState::Interrupted
    );

    let (id_prep, _, _) = accept_v2(&svc, &owner, &scope, "md-rec-prep", &plan, Vec::new());
    let prep = svc
        .store
        .advance_mixed_job(&id_prep, MediaJobState::Preparing, None)
        .unwrap();
    let s_prep = Arc::clone(&svc);
    tokio::task::spawn_blocking(move || s_prep.recover_mixed_job(&prep))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        svc.store
            .inspect_mixed_execution(&id_prep)
            .unwrap()
            .job
            .state,
        MediaJobState::Interrupted
    );
    assert!(!svc.execution_quarantined.load(Ordering::Acquire));

    let (id_c, _, dest_c) = accept_v2(&svc, &owner, &scope, "md-rec-c", &plan, Vec::new());
    svc.store
        .advance_mixed_job(&id_c, MediaJobState::Preparing, None)
        .unwrap();
    svc.start_mixed_run(&id_c, dest_c).await.unwrap();
    let cancel_job = svc
        .store
        .advance_mixed_job(&id_c, MediaJobState::Cancelling, None)
        .unwrap();
    let s_cancel = Arc::clone(&svc);
    tokio::task::spawn_blocking(move || s_cancel.recover_mixed_job(&cancel_job))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        svc.store.inspect_mixed_execution(&id_c).unwrap().job.state,
        MediaJobState::Interrupted
    );
    assert!(svc.execution_quarantined.load(Ordering::Acquire));
}
