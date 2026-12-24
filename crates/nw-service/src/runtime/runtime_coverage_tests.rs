//! Offline coverage tests for folders, browser_segment, media_jobs, retained_work, and binary_interchange.
use super::*;
use crate::runtime::{
    binary_interchange::{self, Format},
    media::browser_segment,
};
use nw_domain::{
    commands::ProjectRef,
    ingest::{CompanionIntakePolicy, FolderEntryKind, FolderEntryOutcome, RegisterFolderInput},
    interchange::OtioSource,
    media::capture_mixed,
    media_execution::{
        MEDIA_OUTPUT_ARTIFACT, MEDIA_PUBLISH_STAGE, MEDIA_RENDER_STAGE, MEDIA_VERIFY_STAGE,
        MediaArtifact, MediaArtifactState, MediaJobKind, MediaJobState, MediaJobV1,
        MediaOutputClaim, MediaResourceReservation, MediaStage,
    },
    mux::{Stream, StreamKind},
    preview::{ProgramPreviewResolution, ProgramSegmentInput},
    projects::{EntityId, Revision},
    records::MediaProbe,
    time::{Rational, TimeRange},
};
use std::{collections::BTreeMap, time::Duration};

async fn open_service() -> (tempfile::TempDir, Arc<Service>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = Service::open(dir.path().join("data"), None)
        .await
        .expect("open service");
    (dir, service)
}

fn canonical_text(path: &Path) -> String {
    files::path_text(&std::fs::canonicalize(path).expect("canon")).expect("text")
}

fn profile_with(
    id: &str,
    principal: &str,
    root: &str,
    cmds: &[&str],
    owned: bool,
) -> AccessProfile {
    let allowed_command_ids = cmds.iter().map(|s| (*s).into()).collect();
    let (read_roots, write_roots) = (vec![root.into()], vec![root.into()]);
    AccessProfile {
        schema_version: 2,
        id: id.into(),
        name: id.into(),
        principal: principal.into(),
        revision: 1,
        enabled: true,
        client_sessions: false,
        mode: ProfileMode::Operate,
        owned_object_access: owned,
        allowed_command_ids,
        object_grants: Vec::new(),
        read_roots,
        write_roots,
    }
}

async fn write_cmd(
    service: &Arc<Service>,
    ctx: &Context,
    scope: &str,
    project: Option<(&str, &str)>,
    cmd: &str,
    key: &str,
    params: Value,
) -> Response {
    let mut req = Request::query(cmd, params);
    req.replay_scope = Some(scope.into());
    req.idempotency_key = Some(key.into());
    req.project = project.map(|(id, rev)| ProjectRef {
        id: id.into(),
        expected_revision: Some(rev.into()),
    });
    service.dispatch(ctx.clone(), req).await
}

fn media_job(
    id: &str,
    creator: &str,
    output: &str,
    parent: nw_domain::records::NativeObjectIdentity,
    state: MediaJobState,
) -> MediaJobV1 {
    let h = |c: &str| c.repeat(64);
    let stage = |s: &str| MediaStage {
        id: s.into(),
        state,
        invocations: Vec::new(),
    };
    let stages = [MEDIA_RENDER_STAGE, MEDIA_VERIFY_STAGE, MEDIA_PUBLISH_STAGE]
        .into_iter()
        .map(stage)
        .collect();
    let plan_id = Uuid::new_v4().to_string();
    MediaJobV1 {
        envelope_version: 1,
        payload_kind: MediaJobKind::MediaJobV1,
        id: id.into(),
        creator: creator.into(),
        plan_id: plan_id.clone(),
        plan_hash: h("a"),
        payload_sha256: h("b"),
        revision: "0".into(),
        accepted_at: "100".into(),
        queue_ticket: format!("{:020}/{id}", 100),
        state,
        output: MediaOutputClaim {
            artifact_id: MEDIA_OUTPUT_ARTIFACT.into(),
            job_id: id.into(),
            principal: creator.into(),
            output: output.into(),
            parent,
        },
        resources: MediaResourceReservation {
            schema_version: 1,
            plan_id,
            plan_hash: h("a"),
            raw_sha256: h("b"),
            cpu_threads: 1,
            process_slots: 1,
            render_timeout_seconds: 600,
            verify_timeout_seconds: 300,
            estimated_memory_bytes: "1048576".into(),
            reservation_pool_bytes: "1073741824".into(),
            queue_metadata_reservation_bytes: "524288".into(),
            scratch_bytes: "4096".into(),
            maximum_output_bytes: "65536".into(),
            observed_peak_memory_bytes: None,
        },
        stages,
        artifact: MediaArtifact {
            id: MEDIA_OUTPUT_ARTIFACT.into(),
            state: MediaArtifactState::Planned,
            identity: None,
            verification: None,
        },
        owned_staging: None,
        progress: None,
        error: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn store_asset(
    svc: &Service,
    dir: &Path,
    creator: &str,
    name: &str,
    kind: StreamKind,
    codec: &str,
    format: &str,
    detail: Value,
) -> Asset {
    let path = dir.join(name);
    std::fs::write(&path, format!("syn-{name}").as_bytes()).expect("write fixture");
    let canon = files::source_path(&path).expect("canon");
    let stream_details = BTreeMap::from([(0, detail)]);
    let stream = Stream {
        index: 0,
        kind,
        codec: codec.into(),
        tags: Default::default(),
        dispositions: Default::default(),
    };
    let asset = Asset {
        id: Uuid::new_v4().to_string(),
        creator: creator.into(),
        source_object: Some(files::source_object(&canon).expect("obj")),
        display_name: name.into(),
        identity: files::identity(&canon, &CancellationToken::new()).expect("id"),
        probe: MediaProbe {
            probe_timeout: None,
            stream_details,
            streams: vec![stream],
            format: format.into(),
            container_duration: Some(Rational::new(3, 1).unwrap()),
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: "b4-unit".into(),
        },
    };
    svc.store
        .put(&named("asset", &asset.id).unwrap(), &asset)
        .expect("put asset");
    asset
}

async fn setup_project(
    svc: &Arc<Service>,
    tracks: Value,
) -> (Context, String, String, String, Vec<String>) {
    let actor = svc.owner();
    let scope = svc
        .store
        .issue_scope_with_clock(&actor.principal, || svc.clock.now())
        .expect("scope");
    let p = write_cmd(
        svc,
        &actor,
        &scope,
        None,
        "projects.create",
        "b4-p",
        json!({"name": "B4"}),
    )
    .await;
    assert!(p.ok, "{:?}", p.error);
    let pid = p.result.unwrap()["project_id"].as_str().unwrap().to_owned();
    let settings = json!({
        "width": 64, "height": 48,
        "frame_rate": {"num": "24", "den": "1"},
        "sample_rate": 48000, "audio_layout": "stereo"
    });
    let s_params = json!({"name": "Main", "settings": settings, "tracks": tracks});
    let seq = write_cmd(
        svc,
        &actor,
        &scope,
        Some((&pid, "0")),
        "sequences.create",
        "b4-s",
        s_params,
    )
    .await;
    assert!(seq.ok, "{:?}", seq.error);
    let sv = seq.result.unwrap();
    let sid = sv["created"]["sequence_id"].as_str().unwrap().to_owned();
    let tids = sv["created"]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect();
    (actor, pid, scope, sid, tids)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn folders_intake_inspect_exclusions_companion_policies_and_errors() {
    let (dir, svc) = open_service().await;
    let intake = dir.path().join("intake");
    for d in ["sub", "skip_dir"] {
        std::fs::create_dir_all(intake.join(d)).unwrap();
    }
    for (f, b) in [
        ("notes.txt", &b"companion"[..]),
        ("sample.mkv", b"not mkv"),
        ("sub/nested.txt", b"nested"),
        ("skip_dir/ignored.txt", b"skip"),
    ] {
        std::fs::write(intake.join(f), b).unwrap();
    }
    let root = canonical_text(&intake);
    assert!(folders::ordinary_metadata(&intake).unwrap().is_dir());
    assert!(
        folders::ordinary_metadata(&intake.join("notes.txt"))
            .unwrap()
            .is_file()
    );
    assert!(folders::ordinary_metadata(&intake.join("missing")).is_err());

    let ok_cmds = &[
        "assets.register_folder",
        "assets.register",
        "assets.folder_inspect",
        "access.replay_scope.create",
    ];
    let ok_prof = profile_with("folder-ok", "folder-p", &root, ok_cmds, true);
    let no_prof = profile_with("folder-no", "folder-n", &root, &ok_cmds[..2], false);
    svc.store.put("profile/folder-ok", &ok_prof).unwrap();
    svc.store.put("profile/folder-no", &no_prof).unwrap();
    let actor = svc.profile_context("folder-ok").unwrap();
    let denied = svc.profile_context("folder-no").unwrap();

    let mk = |path: String, recursive: bool, companion_policy: CompanionIntakePolicy| {
        let input = RegisterFolderInput {
            path,
            recursive,
            exclude_relative: vec!["skip_dir".into()],
            companion_policy,
            probe_timeout: None,
        };
        Request::query(
            "assets.register_folder",
            serde_json::to_value(input).unwrap(),
        )
    };
    let req = mk(root.clone(), false, CompanionIntakePolicy::Inventory);
    let live = CancellationToken::new();
    let dead = CancellationToken::new();
    dead.cancel();
    let file_req = mk(
        canonical_text(&intake.join("notes.txt")),
        false,
        CompanionIntakePolicy::Exclude,
    );
    let own_req = mk(
        canonical_text(&svc.root),
        false,
        CompanionIntakePolicy::Exclude,
    );
    let scope = svc
        .store
        .issue_scope_with_clock(&actor.principal, || svc.clock.now())
        .unwrap();
    let mut cancel_req = req.clone();
    cancel_req.replay_scope = Some(scope.clone());
    cancel_req.idempotency_key = Some("f-cancel".into());
    for (ctx, r, tok, code) in [
        (&denied, &req, &live, "PERMISSION_DENIED"),
        (&actor, &file_req, &live, "PATH_DENIED"),
        (&actor, &own_req, &live, "PATH_DENIED"),
        (&actor, &cancel_req, &dead, "CANCELLED"),
    ] {
        assert_eq!(svc.folder_command(ctx, r, tok).unwrap_err().code, code);
    }

    let inv = write_cmd(
        &svc,
        &actor,
        &scope,
        None,
        "assets.register_folder",
        "f1",
        req.params,
    )
    .await;
    assert!(inv.ok, "{:?}", inv.error);
    let sid = inv.result.as_ref().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let snap = svc.read_folder(&actor, &sid).expect("read folder");
    let has = |p: &str, k: Option<FolderEntryKind>, o: FolderEntryOutcome| {
        snap.entries
            .iter()
            .any(|e| e.relative_path == p && e.outcome == o && k.is_none_or(|kind| e.kind == kind))
    };
    assert!(has(
        "notes.txt",
        Some(FolderEntryKind::Companion),
        FolderEntryOutcome::CompanionInventoried
    ));
    assert!(has("skip_dir", None, FolderEntryOutcome::Excluded));
    assert!(has(
        "sub",
        Some(FolderEntryKind::Directory),
        FolderEntryOutcome::Excluded
    ));
    assert!(
        snap.entries
            .iter()
            .any(|e| e.relative_path == "sample.mkv" && e.kind == FolderEntryKind::Media)
    );

    assert!(svc.folder_receipt_readable(&actor, &inv).unwrap());
    let miss = Response::success("m", json!({"id": Uuid::new_v4().to_string()}));
    assert!(!svc.folder_receipt_readable(&actor, &miss).unwrap());
    let bad = Response::success("b", json!({}));
    assert_eq!(
        svc.folder_receipt_readable(&actor, &bad).unwrap_err().code,
        "INVALID_RECORD"
    );

    let insp = svc
        .folder_command(
            &actor,
            &Request::query("assets.folder_inspect", json!({"id": sid})),
            &live,
        )
        .expect("inspect");
    assert_eq!(insp.result.unwrap()["id"], sid);

    let rec_params = mk(root, true, CompanionIntakePolicy::Exclude).params;
    let rec = write_cmd(
        &svc,
        &actor,
        &scope,
        None,
        "assets.register_folder",
        "f2",
        rec_params,
    )
    .await;
    assert!(rec.ok, "{:?}", rec.error);
    let rid = rec.result.unwrap()["id"].as_str().unwrap().to_owned();
    let rsnap = svc.read_folder(&actor, &rid).unwrap();
    assert!(rsnap.entries.iter().any(|e| {
        e.relative_path == "sub/nested.txt" && e.outcome == FolderEntryOutcome::CompanionExcluded
    }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn media_jobs_helpers_view_confirmation_and_reconciliation_cover_paths() {
    let (dir, svc) = open_service().await;
    for code in [
        "FILESYSTEM_ERROR",
        "STORAGE_ERROR",
        "PUBLICATION_CLAIM_UNAVAILABLE",
        "SOURCE_CHANGED",
        "TARGET_CHANGED",
    ] {
        assert!(media_jobs::defer_publication_recovery(DomainError::new(code, "r")).retryable);
    }
    let fatal = DomainError::new("INVALID_RECORD", "n");
    assert!(!media_jobs::defer_publication_recovery(fatal).retryable);
    assert!(media_jobs::publication_bookkeeping("b", || Ok(())).is_ok());
    let io_err = media_jobs::publication_bookkeeping("b", || Err(DomainError::new("IO", "f")));
    assert_eq!(io_err.unwrap_err().code, "IO");
    let pan_err = media_jobs::publication_bookkeeping("b", || panic!("p"));
    assert_eq!(pan_err.unwrap_err().code, "WORKER_FAILED");

    let exports = dir.path().join("exports");
    std::fs::create_dir_all(&exports).unwrap();
    let exp_c = std::fs::canonicalize(&exports).unwrap();
    let dest = files::DirectoryStamp::capture_resolved(&exp_c).expect("stamp");
    let ws = media_jobs::create_admitted_mixed_workspace(&dest, &dir.path().join("ws"), || Ok(()));
    assert!(ws.expect("ws").path().exists());
    let denied_code =
        match media_jobs::create_admitted_mixed_workspace(&dest, &dir.path().join("no"), || {
            Err(DomainError::new("PERMISSION_DENIED", "nope"))
        }) {
            Err(e) => e.code,
            Ok(_) => panic!("expected PERMISSION_DENIED"),
        };
    assert_eq!(denied_code, "PERMISSION_DENIED");

    let jid = Uuid::new_v4().to_string();
    let out_file = exp_c.join(format!("media-{jid}.mkv"));
    let out_txt = files::path_text(&out_file).unwrap();
    let parent_obj = dest.object_identity().unwrap();
    let mut job = media_job(
        &jid,
        "local-owner",
        &out_txt,
        parent_obj.clone(),
        MediaJobState::Queued,
    );
    assert_eq!(svc.media_job_view(&job)["id"], jid);
    svc.store.put(&format!("job/{jid}"), &job).unwrap();

    assert!(
        svc.confirmed_media_publication(&jid, &out_txt, &parent_obj, |_, _| Ok(()))
            .is_err()
    );
    let absent = files::path_text(&dir.path().join("absent").join("x.mkv")).unwrap();
    let abs_err = svc.confirmed_media_publication(&jid, &absent, &parent_obj, |_, _| Ok(()));
    assert_eq!(abs_err.unwrap_err().code, "PUBLICATION_UNCONFIRMED");

    let proof = exp_c.join(format!("proof-{jid}.mkv"));
    std::fs::write(&proof, b"verified media payload bytes").unwrap();
    std::fs::hard_link(&proof, &out_file).unwrap();
    let id = files::identity(&out_file, &CancellationToken::new()).unwrap();
    let mut pub_rec = Publication {
        read_purpose_version: 1,
        job_id: jid.clone(),
        proof: files::path_text(&proof).unwrap(),
        output: out_txt.clone(),
        identity: id.clone(),
        verified: "verified-ok".into(),
        published: false,
    };
    svc.store
        .put(&format!("publication/{jid}/output"), &pub_rec)
        .unwrap();
    let mut called = false;
    let ok = svc.confirmed_media_publication(&jid, &out_txt, &parent_obj, |actual, ver| {
        called = true;
        assert_eq!((actual, ver), (id.clone(), "verified-ok".into()));
        Ok(())
    });
    assert!(ok.unwrap().is_ok() && called);

    pub_rec.published = true;
    svc.store
        .put(&format!("publication/{jid}/output"), &pub_rec)
        .unwrap();
    let done_err = svc.confirmed_media_publication(&jid, &out_txt, &parent_obj, |_, _| Ok(()));
    assert_eq!(done_err.unwrap_err().code, "INVALID_RECORD");

    job.state = MediaJobState::Succeeded;
    for stage in &mut job.stages {
        stage.state = MediaJobState::Succeeded;
    }
    job.artifact.state = nw_domain::media_execution::MediaArtifactState::Published;
    job.artifact.identity = Some(id.clone());
    job.artifact.verification = Some("verified-ok".into());
    svc.store.put(&format!("job/{jid}"), &job).unwrap();
    let done = svc.run_media_job(&jid, CancellationToken::new()).await;
    assert_eq!(
        match done {
            Err(e) => e.code,
            Ok(_) => panic!("expected INVALID_RECORD"),
        },
        "INVALID_RECORD"
    );
    assert!(
        Arc::clone(&svc)
            .record_mixed_publication(|_| Ok(()))
            .await
            .is_ok()
    );
    let mp = Arc::clone(&svc)
        .record_mixed_publication(|_| panic!("m"))
        .await;
    assert_eq!(mp.unwrap_err().code, "WORKER_FAILED");

    svc.quarantine_execution_async().await;
    let def = svc
        .run_media_job(&jid, CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(def, scheduler::MediaDispatch::Deferred));
    let bad = Request::query("jobs.submit", json!({"media_plan_json": "{bad"}));
    assert!(
        svc.submit_media(svc.owner(), bad, CancellationToken::new(), None)
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binary_interchange_roundtrips_aaf_and_omf_and_rejects_bad_inputs() {
    let (dir, svc) = open_service().await;
    let tracks = json!([{"kind": "video", "name": "V1"}, {"kind": "audio", "name": "A1"}]);
    let (actor, pid, scope, sid, tids) = setup_project(&svc, tracks).await;
    let v_track = EntityId::parse(&tids[0]).unwrap();
    let a_track = EntityId::parse(&tids[1]).unwrap();
    let v_detail = json!({
        "index": 0, "codec_type": "video", "codec_name": "h264", "time_base": "1/24",
        "start_pts": 0, "duration_ts": 72, "avg_frame_rate": "24/1", "r_frame_rate": "24/1",
        "width": 64, "height": 48
    });
    let a_detail = json!({
        "index": 0, "codec_type": "audio", "codec_name": "pcm_s16le", "codec_tag": "0x0001",
        "sample_fmt": "s16", "bits_per_sample": 16, "channels": 2, "sample_rate": "48000",
        "time_base": "1/48000", "start_pts": 0, "duration_ts": 144000
    });
    let va = store_asset(
        &svc,
        dir.path(),
        &actor.principal,
        "shot.mov",
        StreamKind::Video,
        "h264",
        "mov",
        v_detail,
    );
    let aa = store_asset(
        &svc,
        dir.path(),
        &actor.principal,
        "tone.wav",
        StreamKind::Audio,
        "pcm_s16le",
        "wav",
        a_detail,
    );

    let place = |tid: &str, aid: &str, start: &str| {
        json!({
            "sequence_id": sid, "track_id": tid,
            "source": {"kind": "registered", "asset_id": aid, "stream_index": 0},
            "source_range": {"start": {"num": "0", "den": "1"}, "end": {"num": "1", "den": "1"}},
            "sequence_start": {"num": start, "den": "1"}, "collision": "reject"
        })
    };
    let pv = write_cmd(
        &svc,
        &actor,
        &scope,
        Some((&pid, "1")),
        "clips.place",
        "pv",
        place(&tids[0], &va.id, "1"),
    )
    .await;
    assert!(pv.ok, "{:?}", pv.error);
    let pa = write_cmd(
        &svc,
        &actor,
        &scope,
        Some((&pid, "2")),
        "clips.place",
        "pa",
        place(&tids[1], &aa.id, "0"),
    )
    .await;
    assert!(pa.ok, "{:?}", pa.error);
    let rev = Revision::parse(pa.result.unwrap()["revision"].as_str().unwrap()).unwrap();
    let seq_id = EntityId::parse(&sid).unwrap();
    let read = svc.read_project(&actor, &pid, ObjectAction::Read).unwrap();
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(3, 1).unwrap(),
    };
    let capture = capture_mixed(&read, &seq_id, rev, range).expect("capture");
    let assets = BTreeMap::from([(va.id.clone(), va.clone()), (aa.id.clone(), aa)]);

    let aaf_v = binary_interchange::export(Format::Aaf, &capture, &v_track, &assets).expect("aaf");
    let imp_v = binary_interchange::import(
        Format::Aaf,
        &aaf_v.document,
        &seq_id,
        &v_track,
        None,
        &aaf_v.sources,
    )
    .expect("imp aaf");
    assert_eq!((imp_v.cuts.len(), imp_v.range), (1, range));

    let omf_a = binary_interchange::export(Format::Omf, &capture, &a_track, &assets).expect("omf");
    let imp_a = binary_interchange::import(
        Format::Omf,
        &omf_a.document,
        &seq_id,
        &a_track,
        Some(Rational::new(1, 1).unwrap()),
        &omf_a.sources,
    )
    .expect("imp omf");
    assert_eq!(imp_a.cuts.len(), 1);

    let err = |f, b: &[u8], t: &EntityId, s: Option<Rational>, src: &[OtioSource]| {
        match binary_interchange::import(f, b, &seq_id, t, s, src) {
            Err(e) => e.code,
            Ok(_) => panic!("expected import error"),
        }
    };
    let exp_err = |f, c: &_, t: &EntityId| match binary_interchange::export(f, c, t, &assets) {
        Err(e) => e.code,
        Ok(_) => panic!("expected export error"),
    };
    assert_eq!(
        exp_err(Format::Omf, &capture, &v_track),
        "OMF_UNREPRESENTABLE"
    );
    assert_eq!(err(Format::Aaf, b"bad", &v_track, None, &[]), "AAF_INVALID");
    assert_eq!(
        err(
            Format::Omf,
            &omf_a.document,
            &a_track,
            Some(Rational::new(-1, 1).unwrap()),
            &omf_a.sources
        ),
        "OMF_INVALID"
    );
    let mut dup = aaf_v.sources.clone();
    dup.push(OtioSource {
        target_url: aaf_v.sources[0].target_url.clone(),
        asset_id: va.id,
        stream_index: 0,
        content_sha256: "0".repeat(64),
    });
    assert_eq!(
        err(Format::Aaf, &aaf_v.document, &v_track, None, &dup),
        "AAF_INVALID"
    );
    let mut bad_sha = aaf_v.sources;
    bad_sha[0].content_sha256 = "NOT_HEX".into();
    assert_eq!(
        err(Format::Aaf, &aaf_v.document, &v_track, None, &bad_sha),
        "AAF_INVALID"
    );
    let mut boosted = capture.clone();
    boosted.tracks[0].gain_centidb = 100;
    assert_eq!(
        exp_err(Format::Aaf, &boosted, &v_track),
        "AAF_UNREPRESENTABLE"
    );
    let mut empty = capture;
    empty.tracks[0].clips.clear();
    assert_eq!(
        exp_err(Format::Aaf, &empty, &v_track),
        "AAF_UNREPRESENTABLE"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retained_work_and_browser_segment_contention_cover_dispatch_paths() {
    let (_dir, svc) = open_service().await;
    let owner = svc.owner();
    for cmd in ["batches.list", "jobs.list"] {
        let resp = svc
            .dispatch(owner.clone(), Request::query(cmd, json!({})))
            .await;
        assert!(resp.ok, "{cmd}: {:?}", resp.error);
    }
    let mid = Uuid::new_v4().to_string();
    let plan = json!({"plan_id": mid, "plan_hash": "a".repeat(64)});
    let id = json!({"id": mid});
    for (cmd, params) in [
        ("batches.inspect", id.clone()),
        ("batches.plan_inspect", id.clone()),
        ("batches.cancel", id.clone()),
        ("plans.inspect", id.clone()),
        ("jobs.inspect", id.clone()),
        ("jobs.cancel", id),
        ("jobs.submit", plan.clone()),
        ("batches.submit", plan),
        ("streams.clean.batch_plan", json!({})),
        ("streams.clean.folder_batch_plan", json!({})),
        ("streams.extract.batch_plan", json!({})),
        ("streams.extract.folder_batch_plan", json!({})),
        ("media.encode_folder_plan", json!({})),
    ] {
        let resp = svc
            .dispatch(owner.clone(), Request::query(cmd, params))
            .await;
        assert!(!resp.ok, "{cmd} unexpectedly succeeded");
    }

    tokio::task::spawn_blocking(|| {
        let mutex = Arc::new(Mutex::new(()));
        let holder = Arc::clone(&mutex);
        let (tx, rx) = std::sync::mpsc::channel();
        let th = std::thread::spawn(move || {
            let _held = holder.lock().unwrap();
            tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        });
        rx.recv().unwrap();
        let _g = browser_segment::lock_media_mutation(&mutex, &CancellationToken::new(), || Ok(()))
            .unwrap();
        th.join().unwrap();
        let timeout =
            browser_segment::lock_media_mutation(&mutex, &CancellationToken::new(), || {
                Err(DomainError::new("PROCESS_TIMEOUT", "exp"))
            });
        assert_eq!(timeout.unwrap_err().code, "PROCESS_TIMEOUT");
    })
    .await
    .unwrap();

    let mut permits = Vec::new();
    while let Ok(p) = svc.browser_captures.clone().try_acquire_owned() {
        permits.push(p);
    }
    let sel = ProgramSegmentInput {
        sequence_id: EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
        revision: Revision::parse("1").unwrap(),
        range: TimeRange {
            start: Rational::ZERO,
            end: Rational::new(1, 1).unwrap(),
        },
        resolution: ProgramPreviewResolution::Compact,
    };
    let err = svc
        .prepare_browser_program_segment(&owner, &mid, sel, CancellationToken::new())
        .unwrap_err();
    assert_eq!(err.code, "RESOURCE_LIMIT");
    drop(permits);
}
