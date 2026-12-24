//! Offline tests for command_routes::{project_commands, registered_media, retained_work}.
use super::*;
use nw_domain::{
    batches::{
        Batch, BatchMember, BatchPlan, FailurePolicy, PlanReference, PlannedItem, UnresolvedPolicy,
    },
    commands::ProjectRef,
    execution::CleanupLimits,
    mux::{
        CleanAction, CleanIntent, NoMatch, Preservation, Selection, Selector, Stream, StreamKind,
    },
    records::{MediaProbe, Plan},
    shortcuts,
    time::Rational,
};
use std::collections::BTreeMap;

fn j(s: &str) -> Value {
    serde_json::from_str(s).expect("valid json")
}

fn ok_v(r: Response) -> Value {
    assert!(r.ok, "{:?}", r.error);
    r.result.expect("result")
}

fn err_c(r: Response) -> String {
    assert!(!r.ok, "unexpected ok: {:?}", r.result);
    r.error.expect("error").code
}

fn expect_err<T>(res: Result<T>, code: &str) {
    match res {
        Err(e) => assert_eq!(e.code, code),
        Ok(_) => panic!("expected {code}"),
    }
}

fn canon_text(p: &Path) -> String {
    files::path_text(&std::fs::canonicalize(p).expect("canon")).expect("text")
}

struct H {
    dir: tempfile::TempDir,
    svc: Arc<Service>,
    owner: Context,
    scope: String,
    key: u32,
}

impl H {
    async fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let bins = dir.path().join("bins");
        std::fs::create_dir(&bins).expect("bins");
        let (ff, fp) = (bins.join("ffmpeg"), bins.join("ffprobe"));
        std::fs::write(&ff, b"ffmpeg-id").expect("ff");
        std::fs::write(&fp, b"ffprobe-id").expect("fp");
        let svc = Service::open(dir.path().join("data"), Some((ff, fp)))
            .await
            .expect("open");
        let owner = svc.owner();
        let scope = svc
            .store
            .issue_scope_with_clock(&owner.principal, || svc.clock.now())
            .expect("scope");
        Self {
            dir,
            svc,
            owner,
            scope,
            key: 0,
        }
    }

    fn next_key(&mut self, p: &str) -> String {
        self.key += 1;
        format!("{p}-{}", self.key)
    }

    async fn q(&self, cmd: &str, p: Value) -> Response {
        self.svc
            .dispatch(self.owner.clone(), Request::query(cmd, p))
            .await
    }

    async fn qp(&self, pid: &str, cmd: &str, p: Value) -> Response {
        self.svc
            .dispatch(self.owner.clone(), pquery(pid, cmd, p))
            .await
    }

    async fn w(&self, cmd: &str, key: &str, p: Value) -> Response {
        let mut r = Request::query(cmd, p);
        r.replay_scope = Some(self.scope.clone());
        r.idempotency_key = Some(key.into());
        self.svc.dispatch(self.owner.clone(), r).await
    }

    async fn wp(&mut self, pid: &str, rev: &str, cmd: &str, p: Value) -> Response {
        let mut r = Request::query(cmd, p);
        r.replay_scope = Some(self.scope.clone());
        r.idempotency_key = Some(self.next_key("rc"));
        r.project = Some(ProjectRef {
            id: pid.into(),
            expected_revision: Some(rev.into()),
        });
        self.svc.dispatch(self.owner.clone(), r).await
    }

    fn call(
        &self,
        ctx: Context,
        req: Request,
        cancel: CancellationToken,
        route: fn(&Arc<Service>, DispatchInput<'_>) -> Result<Response>,
    ) -> Result<Response> {
        let (policy, now) = (self.svc.policy(&ctx)?, self.svc.clock.now()?);
        let params = req.params.clone();
        let runtime = tokio::runtime::Handle::current();
        let guard = None;
        let input = DispatchInput {
            context: ctx,
            request: req,
            cancellation: cancel,
            guard,
            policy,
            now,
            runtime,
            params,
        };
        route(&self.svc, input)
    }

    fn drain(&self) -> Vec<tokio::sync::OwnedSemaphorePermit> {
        let mut ps = Vec::new();
        while let Ok(p) = self.svc.batch_preflights.clone().try_acquire_owned() {
            ps.push(p);
        }
        ps
    }

    fn put_asset(
        &self,
        name: &str,
        disp: &str,
        bytes: &[u8],
        fmt: (&str, StreamKind, &str, Value),
    ) -> Asset {
        let path = self.dir.path().join(name);
        std::fs::write(&path, bytes).expect("write");
        let canon = files::source_path(&path).expect("canon");
        let asset = Asset {
            id: Uuid::new_v4().to_string(),
            creator: self.owner.principal.clone(),
            source_object: Some(files::source_object(&canon).expect("obj")),
            display_name: disp.into(),
            identity: files::identity(&canon, &CancellationToken::new()).expect("id"),
            probe: MediaProbe {
                probe_timeout: None,
                stream_details: BTreeMap::from([(0, fmt.3)]),
                streams: vec![Stream {
                    index: 0,
                    kind: fmt.1,
                    codec: fmt.2.into(),
                    tags: Default::default(),
                    dispositions: Default::default(),
                }],
                format: fmt.0.into(),
                container_duration: Some(Rational::new(2, 1).unwrap()),
                global_tags: Default::default(),
                chapters: json!([]),
                verification_scope: "routes-unit".into(),
            },
        };
        self.svc
            .store
            .put(&named("asset", &asset.id).unwrap(), &asset)
            .unwrap();
        asset
    }

    fn batch_plan(&self, item: PlannedItem, fp: FailurePolicy) -> BatchPlan {
        let now = self.svc.clock.now().unwrap();
        let mut bp = BatchPlan {
            schema_version: 1,
            id: Uuid::new_v4().to_string(),
            creator: self.owner.principal.clone(),
            data_root: self.svc.store.root_id().into(),
            hash: String::new(),
            created_at: now.to_string(),
            expires_at: (now + 3600).to_string(),
            failure_policy: fp,
            unresolved_policy: UnresolvedPolicy::PerFileNoMatch,
            unresolved: Vec::new(),
            items: vec![item],
            folder_intake: None,
        };
        bp.hash = bp.digest().unwrap();
        bp
    }
}

fn pquery(pid: &str, cmd: &str, p: Value) -> Request {
    let mut r = Request::query(cmd, p);
    r.project = Some(ProjectRef {
        id: pid.into(),
        expected_revision: None,
    });
    r
}

fn profile(id: &str, root: &str, cmds: &[&str]) -> AccessProfile {
    AccessProfile {
        schema_version: 2,
        id: id.into(),
        name: id.into(),
        principal: format!("{id}-p"),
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

fn wave_bytes(rate: u32, cue_id: u32, offset: u32, label: &[u8]) -> Vec<u8> {
    let mut b = Vec::from(*b"WAVEfmt ");
    let push_u32 = |v: &mut Vec<u8>, xs: &[u32]| {
        xs.iter()
            .for_each(|x| v.extend_from_slice(&x.to_le_bytes()));
    };
    push_u32(&mut b, &[16]);
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    push_u32(&mut b, &[rate, rate * 2]);
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"cue ");
    push_u32(&mut b, &[28, 1, cue_id, 0]);
    b.extend_from_slice(b"data");
    push_u32(&mut b, &[0, 0, offset]);
    let mut ld = cue_id.to_le_bytes().to_vec();
    ld.extend_from_slice(label);
    ld.push(0);
    let pad = ld.len() & 1;
    b.extend_from_slice(b"LIST");
    push_u32(&mut b, &[(12 + ld.len() + pad) as u32]);
    b.extend_from_slice(b"adtl");
    b.extend_from_slice(b"labl");
    push_u32(&mut b, &[ld.len() as u32]);
    b.extend_from_slice(&ld);
    if pad == 1 {
        b.push(0);
    }
    b.extend_from_slice(b"data\0\0\0\0");
    let mut out = Vec::from(*b"RIFF");
    push_u32(&mut out, &[b.len() as u32]);
    out.extend_from_slice(&b);
    out
}

fn clean_intent() -> CleanIntent {
    CleanIntent {
        audio_selection: Selection {
            selector: Selector::All,
            no_match: NoMatch::SkipFile,
        },
        subtitle_selection: Selection {
            selector: Selector::All,
            no_match: NoMatch::AllowEmpty,
        },
        audio_order: Vec::new(),
        subtitle_order: Vec::new(),
        stream_tag_patches: Vec::new(),
        disposition_patches: Vec::new(),
        metadata_patch: None,
        chapter_import: None,
        preservation: Preservation {
            unknown: true,
            stream_tags: true,
            ..Preservation::default()
        },
    }
}

fn batch_item(asset: &Asset, out: &str, name: &str, plan: Option<&Plan>) -> PlannedItem {
    PlannedItem {
        index: 0,
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        source_bytes: asset.identity.bytes.clone(),
        output_name: name.into(),
        requested_output: out.into(),
        plan: plan.map(|p| PlanReference {
            id: p.id.clone(),
            hash: p.hash.clone(),
        }),
        action: plan.map(|_| CleanAction::Remux),
        error: plan
            .is_none()
            .then(|| DomainError::new("VALIDATION_ERROR", "No matching tracks")),
        companion: None,
        extraction: None,
        packet_cut: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_commands_interchange_markers_shortcuts_events_and_errors() {
    let mut h = H::new().await;
    let lim_p = profile(
        "lim-r",
        &canon_text(h.dir.path()),
        &[nw_domain::events::LIST],
    );
    h.svc.store.put("profile/lim-r", &lim_p).unwrap();
    let lim = h.svc.profile_context("lim-r").unwrap();

    let pid = ok_v(h.w("projects.create", "rc-p", json!({"name": "R"})).await)["project_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let seq_p = j(
        r#"{"name":"M","settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"V1"}]}"#,
    );
    let seq = ok_v(h.wp(&pid, "0", "sequences.create", seq_p).await);
    let sid = seq["created"]["sequence_id"].as_str().unwrap().to_owned();
    let tid = seq["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let c_p = j(&format!(
        r#"{{"sequence_id":"{sid}","track_id":"{tid}","source":{{"kind":"solid_color","rgba":[0,0,0,1],"duration":{{"num":"2","den":"1"}}}},"source_range":{{"start":{{"num":"0","den":"1"}},"end":{{"num":"2","den":"1"}}}},"sequence_start":{{"num":"0","den":"1"}},"collision":"reject"}}"#
    ));
    let rev1 = ok_v(h.wp(&pid, "1", "clips.place", c_p).await)["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let m_p = j(&format!(
        r#"{{"sequence_id":"{sid}","name":"C1","at":{{"num":"1","den":"1"}},"length":{{"num":"0","den":"1"}},"color":"blue"}}"#
    ));
    let rev = ok_v(h.wp(&pid, &rev1, "markers.place", m_p).await)["revision"]
        .as_str()
        .unwrap()
        .to_owned();

    let ep = j(&format!(
        r#"{{"sequence_id":"{sid}","track_id":"{tid}","revision":"{rev}","range":{{"start":{{"num":"0","den":"1"}},"end":{{"num":"2","den":"1"}}}}}}"#
    ));
    assert_eq!(
        err_c(h.q("interchange.edl.export", ep.clone()).await),
        "VALIDATION_ERROR"
    );
    for c in ["interchange.edl.export", "interchange.otio.export"] {
        ok_v(h.qp(&pid, c, ep.clone()).await);
    }
    for (c, code) in [
        ("interchange.fcp7.export", "FCP7_UNREPRESENTABLE"),
        ("interchange.fcpxml.export", "FCPXML_UNREPRESENTABLE"),
    ] {
        assert_eq!(err_c(h.qp(&pid, c, ep.clone()).await), code, "{c}");
    }
    for c in ["interchange.aaf.export", "interchange.omf.export"] {
        err_c(h.qp(&pid, c, ep.clone()).await);
    }
    ok_v(
        h.qp(&pid, nw_domain::projects::through_edits::COMMAND, ep)
            .await,
    );
    ok_v(
        h.qp(
            &pid,
            nw_domain::projects::marker_csv::COMMAND,
            json!({"sequence_id": sid, "revision": rev}),
        )
        .await,
    );

    let mnav = nw_domain::projects::marker_navigation::COMMAND;
    let nav = j(&format!(
        r#"{{"sequence_id":"{sid}","revision":"{rev}","at":{{"num":"0","den":"1"}},"direction":"next"}}"#
    ));
    assert_eq!(err_c(h.q(mnav, nav.clone()).await), "VALIDATION_ERROR");
    expect_err(
        h.call(
            lim.clone(),
            pquery(&pid, mnav, nav.clone()),
            CancellationToken::new(),
            Service::project_commands,
        ),
        "PERMISSION_DENIED",
    );
    let st = j(&format!(
        r#"{{"sequence_id":"{sid}","revision":"0","at":{{"num":"0","den":"1"}},"direction":"next"}}"#
    ));
    assert_eq!(err_c(h.qp(&pid, mnav, st).await), "STALE_REVISION");
    assert!(ok_v(h.qp(&pid, mnav, nav).await)["marker"].is_object());

    ok_v(h.q(shortcuts::INSPECT, json!({})).await);
    assert_eq!(
        err_c(
            h.w(
                shortcuts::UPDATE,
                "sc-st",
                j(r#"{"expected_revision":"9","keymap":{"overrides":[]}}"#)
            )
            .await
        ),
        "STALE_REVISION"
    );
    ok_v(
        h.w(
            shortcuts::UPDATE,
            "sc-no",
            j(r#"{"expected_revision":"0","keymap":{"overrides":[]}}"#),
        )
        .await,
    );
    let su = h.w(shortcuts::UPDATE, "sc-up", j(r#"{"expected_revision":"0","keymap":{"overrides":[{"action":"undo","chord":null}]}}"#)).await;
    assert_eq!(ok_v(su)["revision"], "1");

    let ev = ok_v(
        h.q(nw_domain::events::LIST, j(r#"{"filter":{},"limit":16}"#))
            .await,
    );
    let cp = json!({"owner_epoch": ev["owner_epoch"].as_str().unwrap_or(""), "through": ev["revision"].as_str().unwrap_or("0"), "filter": {}});
    expect_err(
        h.call(
            lim,
            Request::query(nw_domain::events::CLEAR, cp.clone()),
            CancellationToken::new(),
            Service::project_commands,
        ),
        "PERMISSION_DENIED",
    );
    let _ = h.q(nw_domain::events::CLEAR, cp).await;
    ok_v(
        h.q(nw_domain::projects::asset_presets::LIST, json!({}))
            .await,
    );

    for cmd in [
        nw_domain::preview::PROGRAM_SEGMENT_COMMAND,
        nw_domain::preview::PROGRAM_PLAYBACK_COMMAND,
        nw_domain::projects::clipboard::COPY,
        nw_domain::projects::through_edits::COMMAND,
        "timeline.render_mixed",
        nw_domain::projects::mix_peak::COMMAND,
        "timeline.preview_frame",
        nw_domain::preview::FRAME_EXPORT_COMMAND,
        nw_domain::gif_export::COMMAND,
        nw_domain::scopes::COMMAND,
        nw_domain::scopes::STATISTICS_COMMAND,
        nw_domain::projects::source_availability::COMMAND,
        nw_domain::projects::source_timecode::COMMAND,
        nw_domain::projects::frame_match::COMMAND,
        nw_domain::projects::reverse_match::COMMAND,
        nw_domain::projects::gap_navigation::COMMAND,
        "markers.wave_projection",
        nw_domain::projects::package_plan::COMMAND,
        nw_domain::projects::captions::EXPORT,
        nw_domain::projects::notes::GET,
        nw_domain::projects::asset_log::INSPECT,
        nw_domain::projects::relink::REVIEW,
        "no.such.command",
    ] {
        err_c(h.q(cmd, json!({})).await);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registered_media_queries_wave_cues_reports_and_review_guards() {
    let h = H::new().await;
    let wd = j(
        r#"{"index":0,"codec_type":"audio","codec_name":"pcm_s16le","sample_rate":"48000","channels":1,"time_base":"1/48000"}"#,
    );
    let wav = h.put_asset(
        "c.wav",
        "c.wav",
        &wave_bytes(48000, 1, 24000, b"hi"),
        ("wav", StreamKind::Audio, "pcm_s16le", wd),
    );
    let vd = j(
        r#"{"index":0,"codec_type":"video","codec_name":"h264","width":64,"height":48,"time_base":"1/24"}"#,
    );
    let vid = h.put_asset(
        "v.mkv",
        "",
        b"vid-bytes",
        ("matroska", StreamKind::Video, "h264", vd),
    );

    for p in [
        json!({}),
        json!({"path": "a", "upload_id": "b"}),
        json!({"upload_id": Uuid::new_v4().to_string()}),
    ] {
        err_c(h.q("assets.register", p).await);
    }
    for (cmd, p) in [
        ("assets.list", json!({})),
        ("assets.inspect", json!({"id": wav.id})),
        ("chapters.inspect", json!({"id": wav.id})),
        (
            "chapters.export",
            json!({"asset_id": wav.id, "include_global_metadata": true}),
        ),
        (
            nw_domain::reports::registered_inventory::COMMAND,
            json!({"asset_id": wav.id}),
        ),
    ] {
        ok_v(h.q(cmd, p).await);
    }

    let cancel = CancellationToken::new();
    cancel.cancel();
    let ale = json!({"asset_ids": [wav.id], "frame_rate": "24"});
    ok_v(h.q("interchange.ale.export", ale.clone()).await);
    expect_err(
        h.call(
            h.owner.clone(),
            Request::query("interchange.ale.export", ale),
            cancel.clone(),
            Service::registered_media,
        ),
        "CANCELLED",
    );

    assert_eq!(
        ok_v(h.q("chapters.wave_cues", json!({"id": wav.id})).await)["cues"][0]["label"],
        "hi"
    );
    expect_err(
        h.call(
            h.owner.clone(),
            Request::query("chapters.wave_cues", json!({"id": wav.id})),
            cancel.clone(),
            Service::registered_media,
        ),
        "CANCELLED",
    );

    for aid in [&wav.id, &vid.id] {
        let o = ok_v(h.q("assets.output_suggest", json!({"id": aid})).await);
        assert!(o["output"].as_str().unwrap().contains("-clean-"));
    }
    let rep = json!({"asset_ids": [wav.id, vid.id], "intent": clean_intent()});
    ok_v(h.q("streams.clean.report", rep.clone()).await);
    expect_err(
        h.call(
            h.owner.clone(),
            Request::query("streams.clean.report", rep),
            cancel,
            Service::registered_media,
        ),
        "CANCELLED",
    );

    let out_dir = tempfile::tempdir().expect("out_dir");
    let out = Path::new(&canon_text(out_dir.path()))
        .join("out.mkv")
        .to_string_lossy()
        .into_owned();
    let permits = h.drain();
    for (cmd, p) in [
        (
            "audio.edit",
            json!({"asset_id": wav.id, "output": out, "stream_index": 0, "pieces": [{"start_sample": 0, "end_sample": 100, "reverse": false, "tempo_hundredths": 100}]}),
        ),
        (
            "audio.normalize",
            json!({"asset_id": wav.id, "output": out, "tracks": [{"stream_index": 0}]}),
        ),
        (
            "media.join",
            json!({"inputs_in_order": [wav.id, vid.id], "output": out, "audio": "copy_all", "strategy": "copy", "metadata": "strip"}),
        ),
        (
            "media.cut",
            json!({"asset_id": vid.id, "output": out, "range": {"start": {"num": "0", "den": "1"}, "end": {"num": "1", "den": "1"}}, "chapters": "drop"}),
        ),
        (
            "streams.clean",
            json!({"overwrite": "replace_reviewed", "asset_id": vid.id, "output": out, "intent": clean_intent()}),
        ),
    ] {
        assert_eq!(err_c(h.q(cmd, p).await), "RESOURCE_LIMIT", "{cmd}");
    }
    drop(permits);

    let miss = json!({"asset_id": Uuid::new_v4().to_string()});
    for cmd in [
        "media.retime",
        "media.split_plan",
        "jobs.plan",
        "media.encode",
        "subtitles.burn",
        "streams.add",
        "streams.replace",
        "streams.extract",
        "chapters.remove",
        "chapters.import",
        "disposition.patch",
        "metadata.patch",
        nw_domain::cover_add::COMMAND,
        nw_domain::cover_edit::REMOVE,
        nw_domain::cover_edit::REPLACE,
        nw_domain::video_signaling::COMMAND,
    ] {
        err_c(h.q(cmd, miss.clone()).await);
    }
}

fn sub_p(id: &str, hash: &str) -> Value {
    json!({"plan_id": id, "plan_hash": hash})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retained_work_batches_plans_and_job_lifecycle_paths() {
    let h = H::new().await;
    let vd = j(
        r#"{"index":0,"codec_type":"video","codec_name":"h264","width":64,"height":48,"time_base":"1/24"}"#,
    );
    let mut asset = h.put_asset(
        "b.mkv",
        "b.mkv",
        b"batch-src",
        ("matroska", StreamKind::Video, "h264", vd),
    );
    asset.probe.streams.push(Stream {
        index: 1,
        kind: StreamKind::Audio,
        codec: "pcm_s16le".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    });
    h.svc
        .store
        .put(&named("asset", &asset.id).unwrap(), &asset)
        .unwrap();
    let out_p = h.dir.path().join("b-out.mkv");
    let out_t = format!("{}/b-out.mkv", canon_text(h.dir.path()));

    let item0 = batch_item(&asset, &out_t, "rej.mkv", None);
    let bp = h.batch_plan(item0, FailurePolicy::ContinueWithRejected);
    let put = |k: &str, v: &Value| h.svc.store.put(k, v).unwrap();
    put(&named("batch-plan", &bp.id).unwrap(), &value(&bp).unwrap());
    ok_v(h.q("batches.plan_inspect", json!({"id": bp.id})).await);
    let bad = h
        .w("batches.submit", "bs-h", sub_p(&bp.id, &"0".repeat(64)))
        .await;
    assert_eq!(err_c(bad), "INVALID_PLAN");

    let permits = h.drain();
    let full_b = h.w("batches.submit", "bs-f", sub_p(&bp.id, &bp.hash)).await;
    assert_eq!(err_c(full_b), "RESOURCE_LIMIT");
    drop(permits);

    let sub = h
        .w("batches.submit", "bs-ok", sub_p(&bp.id, &bp.hash))
        .await;
    let bid = ok_v(sub.clone())["batch_id"].as_str().unwrap().to_owned();
    let rep = h
        .w("batches.submit", "bs-ok", sub_p(&bp.id, &bp.hash))
        .await;
    assert_eq!(rep.receipt_id, sub.receipt_id);
    ok_v(h.q("batches.inspect", json!({"id": bid})).await);
    ok_v(h.w("batches.cancel", "bc-ok", json!({"id": bid})).await);

    let now = h.svc.clock.now().unwrap();
    let eng = h.svc.engine().unwrap();
    let mut plan = eng
        .clean_plan_at(
            asset.clone(),
            &out_p,
            &clean_intent(),
            &h.owner.principal,
            now,
        )
        .unwrap();
    plan.required_rights.as_mut().unwrap().data_root = h.svc.store.root_id().into();
    plan.hash = nw_engine::plan_digest(&plan).unwrap();
    put(&named("plan", &plan.id).unwrap(), &value(&plan).unwrap());
    ok_v(h.q("plans.inspect", json!({"id": plan.id})).await);
    let bad_j = h
        .w("jobs.submit", "js-h", sub_p(&plan.id, &"f".repeat(64)))
        .await;
    assert_eq!(err_c(bad_j), "INVALID_PLAN");

    h.svc.pending.store(128, Ordering::Release);
    let full = h
        .w("jobs.submit", "js-f", sub_p(&plan.id, &plan.hash))
        .await;
    h.svc.pending.store(0, Ordering::Release);
    assert_eq!(err_c(full), "RESOURCE_LIMIT");

    let jid = Uuid::new_v4().to_string();
    let job = Job {
        native_nvidia_closure: None,
        remux_progress: None,
        progress: None,
        file_times: None,
        id: jid.clone(),
        creator: h.owner.principal.clone(),
        plan: plan.clone(),
        state: JobState::Queued,
        prepared_argv: None,
        prepared_stages: Vec::new(),
        owned_staging: None,
        artifact: None,
        verification: None,
        error: None,
    };
    let mut areq = Request::query("jobs.submit", sub_p(&plan.id, &plan.hash));
    (areq.replay_scope, areq.idempotency_key) = (Some(h.scope.clone()), Some("js-acc".into()));
    let auth = ExecutionAuthorization {
        principal: h.owner.principal.clone(),
        profile: h.owner.profile.clone(),
        revision: 0,
    };
    let acc = h.svc.store.accept_retained_legacy_job_with_clock(
        &areq,
        &job,
        &auth,
        &CancellationToken::new(),
        || h.svc.clock.now(),
    );
    ok_v(acc.unwrap());
    ok_v(h.q("jobs.inspect", json!({"id": jid})).await);
    let tok = CancellationToken::new();
    h.svc
        .cancellations
        .lock()
        .unwrap()
        .insert(jid.clone(), tok.clone());
    ok_v(h.w("jobs.cancel", "jc-ok", json!({"id": jid})).await);
    assert!(tok.is_cancelled());

    let bpt = h.batch_plan(
        batch_item(&asset, &out_t, "t.mkv", Some(&plan)),
        FailurePolicy::RejectAll,
    );
    let members = vec![BatchMember {
        index: 0,
        job_id: Some(jid),
    }];
    let bt = Batch {
        schema_version: 1,
        id: Uuid::new_v4().to_string(),
        creator: h.owner.principal.clone(),
        plan_id: bpt.id.clone(),
        plan_hash: bpt.hash.clone(),
        members,
        accepted_at: now.to_string(),
    };
    put(
        &named("batch-plan", &bpt.id).unwrap(),
        &value(&bpt).unwrap(),
    );
    put(&named("batch", &bt.id).unwrap(), &value(&bt).unwrap());
    let bc_t = ok_v(h.w("batches.cancel", "bc-t", json!({"id": bt.id})).await);
    assert_eq!(bc_t["members"][0]["reason"], "already_terminal");

    let unk = Request::query("no.retained", json!({}));
    expect_err(
        h.call(
            h.owner.clone(),
            unk,
            CancellationToken::new(),
            Service::retained_work,
        ),
        "UNKNOWN_COMMAND",
    );
    let permits = h.drain();
    let bp_in = json!({
        "overwrite": "replace_reviewed", "items": [{"asset_id": asset.id, "output": out_t}],
        "intent": clean_intent(), "file_times": "new", "execution_limits": CleanupLimits::default(),
        "failure_policy": "reject_all", "unresolved_policy": "reject"
    });
    let bp_lim = h.q("streams.clean.batch_plan", bp_in).await;
    drop(permits);
    assert_eq!(err_c(bp_lim), "RESOURCE_LIMIT");
}
