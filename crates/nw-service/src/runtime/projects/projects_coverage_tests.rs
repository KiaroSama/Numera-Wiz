//! Offline unit tests covering projects.rs and projects/dispatch.rs branches.
use super::*;
use nw_domain::{
    commands::ProjectRef,
    media::capture_mixed,
    mux::{Stream, StreamKind},
    records::MediaProbe,
    time::{Rational, TimeRange},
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
        let svc = Service::open(dir.path().join("data"), None)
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

    fn k(&mut self) -> String {
        self.key += 1;
        format!("pc-{}", self.key)
    }

    async fn qp(&self, pid: &str, cmd: &str, p: Value) -> Response {
        self.svc
            .dispatch(self.owner.clone(), pquery(pid, cmd, p))
            .await
    }

    async fn wp(&mut self, pid: &str, rev: &str, cmd: &str, p: Value) -> Response {
        let mut r = Request::query(cmd, p);
        r.replay_scope = Some(self.scope.clone());
        r.idempotency_key = Some(self.k());
        r.project = Some(ProjectRef {
            id: pid.into(),
            expected_revision: Some(rev.into()),
        });
        self.svc.dispatch(self.owner.clone(), r).await
    }

    fn drain(&self) -> Vec<tokio::sync::OwnedSemaphorePermit> {
        let mut ps = Vec::new();
        while let Ok(p) = self.svc.batch_preflights.clone().try_acquire_owned() {
            ps.push(p);
        }
        ps
    }

    fn put_asset(&self, name: &str, bytes: &[u8], fmt: (&str, StreamKind, &str, Value)) -> Asset {
        let path = self.dir.path().join(name);
        std::fs::write(&path, bytes).expect("write");
        let canon = files::source_path(&path).expect("canon");
        let asset = Asset {
            id: Uuid::new_v4().to_string(),
            creator: self.owner.principal.clone(),
            source_object: Some(files::source_object(&canon).expect("obj")),
            display_name: name.into(),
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
                container_duration: Some(Rational::new(3, 1).unwrap()),
                global_tags: Default::default(),
                chapters: json!([]),
                verification_scope: "projects-unit".into(),
            },
        };
        self.svc
            .store
            .put(&named("asset", &asset.id).unwrap(), &asset)
            .unwrap();
        asset
    }

    async fn setup(&mut self) -> (String, String, String, Vec<String>) {
        let mut r = Request::query("projects.create", json!({"name": "P"}));
        r.replay_scope = Some(self.scope.clone());
        r.idempotency_key = Some(self.k());
        let pid = ok_v(self.svc.dispatch(self.owner.clone(), r).await)["project_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let root_bin = self
            .svc
            .read_project(&self.owner, &pid, ObjectAction::Read)
            .unwrap()
            .header()
            .root_bin_id
            .to_string();
        let sp = j(
            r#"{"name":"M","settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"V1"},{"kind":"video","name":"V2"},{"kind":"audio","name":"A1"}]}"#,
        );
        let sv = ok_v(self.wp(&pid, "0", "sequences.create", sp).await);
        let sid = sv["created"]["sequence_id"].as_str().unwrap().to_owned();
        let tids = sv["created"]["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap().to_owned())
            .collect();
        (pid, root_bin, sid, tids)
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

fn solid_place(sid: &str, tid: &str, extra: &str) -> Value {
    j(&format!(
        r#"{{"sequence_id":"{sid}","track_id":"{tid}","source":{{"kind":"solid_color","rgba":[0,0,0,1],"duration":{{"num":"2","den":"1"}}}},"source_range":{{"start":{{"num":"0","den":"1"}},"end":{{"num":"2","den":"1"}}}},{extra}"sequence_start":{{"num":"0","den":"1"}},"collision":"reject"}}"#
    ))
}

fn wave_bytes(rate: u32, cue_id: u32, offset: u32) -> Vec<u8> {
    let mut b = Vec::from(*b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"cue ");
    for v in [28u32, 1, cue_id, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(b"data");
    for v in [0u32, 0, offset] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(b"data\0\0\0\0");
    let mut out = Vec::from(*b"RIFF");
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(&b);
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn projects_helpers_read_receipt_binding_and_recheck_source() {
    let mut h = H::new().await;
    let (pid, _root_bin, sid, tids) = h.setup().await;
    let svc = &h.svc;
    let owner = &h.owner;

    expect_err(
        svc.read_project(owner, "bad/id", ObjectAction::Read),
        "VALIDATION_ERROR",
    );
    expect_err(
        svc.read_project(owner, &Uuid::new_v4().to_string(), ObjectAction::Read),
        "OBJECT_NOT_FOUND",
    );
    let root = canon_text(h.dir.path());
    let out = AccessProfile {
        schema_version: 2,
        id: "out".into(),
        name: "out".into(),
        principal: "out-p".into(),
        revision: 1,
        enabled: true,
        client_sessions: false,
        mode: ProfileMode::Operate,
        owned_object_access: true,
        allowed_command_ids: ["projects.inspect".into()].into(),
        object_grants: Vec::new(),
        read_roots: vec![root.clone()],
        write_roots: vec![root],
    };
    svc.store.put("profile/out", &out).unwrap();
    expect_err(
        svc.read_project(
            &svc.profile_context("out").unwrap(),
            &pid,
            ObjectAction::Read,
        ),
        "OBJECT_NOT_FOUND",
    );

    assert_eq!(
        svc.project_receipt_readable(owner, &Response::success("r1", json!({})))
            .unwrap_err()
            .code,
        "STORAGE_ERROR"
    );
    assert!(
        !svc.project_receipt_readable(
            owner,
            &Response::success("r2", json!({"project_id": Uuid::new_v4().to_string()}))
        )
        .unwrap()
    );
    assert!(
        svc.project_receipt_readable(owner, &Response::success("r3", json!({"project_id": pid})))
            .unwrap()
    );

    let vd = j(
        r#"{"index":0,"codec_type":"video","codec_name":"h264","time_base":"1/24","duration_ts":72,"avg_frame_rate":"24/1","r_frame_rate":"24/1","width":64,"height":48}"#,
    );
    let va = h.put_asset(
        "v.mov",
        b"vid-bytes",
        ("mov", StreamKind::Video, "h264", vd),
    );
    assert!(matches!(
        registered_binding(&va, 0).unwrap(),
        SourceBinding::Registered {
            media_kind: TrackKind::Video,
            ..
        }
    ));
    expect_err(registered_binding(&va, 9), "VALIDATION_ERROR");
    let sub = h.put_asset(
        "s.srt",
        b"sub",
        (
            "srt",
            StreamKind::Subtitle,
            "subrip",
            j(r#"{"index":0,"codec_type":"subtitle"}"#),
        ),
    );
    expect_err(registered_binding(&sub, 0), "VALIDATION_ERROR");

    expect_err(
        svc.registered_project_source(
            owner,
            &Uuid::new_v4().to_string(),
            0,
            &CancellationToken::new(),
        ),
        "OBJECT_NOT_FOUND",
    );
    let (_, held) = svc
        .registered_project_source(owner, &va.id, 0, &CancellationToken::new())
        .unwrap();
    svc.recheck_matched_source(owner, &held.asset, &held.stamp, &held.record_hash)
        .unwrap();
    expect_err(
        svc.recheck_matched_source(owner, &held.asset, &held.stamp, &"0".repeat(64)),
        "SOURCE_CHANGED",
    );

    for bf in [format!("0{}", va.identity.bytes), "nope".into()] {
        let mut alt = va.clone();
        alt.id = Uuid::new_v4().to_string();
        alt.identity.bytes = bf;
        svc.store
            .put(&named("asset", &alt.id).unwrap(), &alt)
            .unwrap();
        expect_err(
            svc.registered_project_source(owner, &alt.id, 0, &CancellationToken::new()),
            "VALIDATION_ERROR",
        );
    }
    std::fs::write(&va.identity.path, b"mutated").unwrap();
    expect_err(
        svc.registered_project_source(owner, &va.id, 0, &CancellationToken::new()),
        "SOURCE_CHANGED",
    );

    let te = through_edits::Input {
        sequence_id: EntityId::parse(&sid).unwrap(),
        track_id: EntityId::parse(&tids[0]).unwrap(),
        revision: Revision::parse("1").unwrap(),
        range: TimeRange {
            start: Rational::ZERO,
            end: Rational::new(2, 1).unwrap(),
        },
    };
    let (no_p, with_p) = (
        Request::query(through_edits::COMMAND, json!({})),
        pquery(&pid, through_edits::COMMAND, json!({})),
    );
    expect_err(
        svc.project_through_edits(owner, &no_p, te.clone(), &CancellationToken::new()),
        "VALIDATION_ERROR",
    );
    let permits = h.drain();
    expect_err(
        svc.project_through_edits(owner, &with_p, te.clone(), &CancellationToken::new()),
        "RESOURCE_LIMIT",
    );
    drop(permits);
    let cancel = CancellationToken::new();
    cancel.cancel();
    expect_err(
        svc.project_through_edits(owner, &with_p, te.clone(), &cancel),
        "CANCELLED",
    );
    ok_v(
        svc.project_through_edits(owner, &with_p, te, &CancellationToken::new())
            .unwrap(),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn projects_export_binary_track_and_wave_marker_projection() {
    let mut h = H::new().await;
    let (pid, _root_bin, sid, tids) = h.setup().await;
    let ad = j(
        r#"{"index":0,"codec_type":"audio","codec_name":"pcm_s16le","codec_tag":"0x0001","sample_fmt":"s16","bits_per_sample":16,"channels":2,"sample_rate":"48000","time_base":"1/48000","start_pts":0,"duration_ts":144000}"#,
    );
    let wav = h.put_asset(
        "cue.wav",
        &wave_bytes(48000, 7, 24000),
        ("wav", StreamKind::Audio, "pcm_s16le", ad),
    );

    let pa_p = j(&format!(
        r#"{{"sequence_id":"{sid}","track_id":"{}","source":{{"kind":"registered","asset_id":"{}","stream_index":0}},"source_range":{{"start":{{"num":"0","den":"1"}},"end":{{"num":"2","den":"1"}}}},"sequence_start":{{"num":"0","den":"1"}},"collision":"reject"}}"#,
        tids[2], wav.id
    ));
    let pa = ok_v(h.wp(&pid, "1", "clips.place", pa_p).await);
    let cid = EntityId::parse(pa["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
    let rev1 = Revision::parse(pa["revision"].as_str().unwrap()).unwrap();
    let pv = ok_v(
        h.wp(
            &pid,
            &rev1.to_string(),
            "clips.place",
            solid_place(&sid, &tids[0], ""),
        )
        .await,
    );
    let scid = EntityId::parse(pv["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
    let rev2 = Revision::parse(pv["revision"].as_str().unwrap()).unwrap();

    let (w_req, no_p) = (
        pquery(&pid, "markers.wave_projection", json!({})),
        Request::query("markers.wave_projection", json!({})),
    );
    let cancel = CancellationToken::new();
    cancel.cancel();
    let wi = |clip_id, revision| wave_projection::Input { clip_id, revision };
    expect_err(
        h.svc.wave_marker_projection(
            &h.owner,
            &no_p,
            wi(cid.clone(), rev2),
            &CancellationToken::new(),
        ),
        "VALIDATION_ERROR",
    );
    expect_err(
        h.svc.wave_marker_projection(
            &h.owner,
            &w_req,
            wi(cid.clone(), rev1),
            &CancellationToken::new(),
        ),
        "STALE_REVISION",
    );
    expect_err(
        h.svc
            .wave_marker_projection(&h.owner, &w_req, wi(scid, rev2), &CancellationToken::new()),
        "VALIDATION_ERROR",
    );
    expect_err(
        h.svc
            .wave_marker_projection(&h.owner, &w_req, wi(cid.clone(), rev2), &cancel),
        "CANCELLED",
    );
    assert_eq!(
        ok_v(
            h.svc
                .wave_marker_projection(&h.owner, &w_req, wi(cid, rev2), &CancellationToken::new())
                .unwrap()
        )["sample_rate_hz"],
        48000
    );

    let read = h
        .svc
        .read_project(&h.owner, &pid, ObjectAction::Read)
        .unwrap();
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(2, 1).unwrap(),
    };
    let cap = capture_mixed(&read, &EntityId::parse(&sid).unwrap(), rev2, range).unwrap();
    let (v_t, a_t) = (
        EntityId::parse(&tids[0]).unwrap(),
        EntityId::parse(&tids[2]).unwrap(),
    );
    let miss_t = EntityId::parse(Uuid::new_v4().to_string()).unwrap();
    let omf = |t: &EntityId, c: &CancellationToken| {
        h.svc.export_binary_track(
            &h.owner,
            "interchange.omf.export",
            binary_interchange::Format::Omf,
            &cap,
            t,
            c,
        )
    };
    expect_err(omf(&miss_t, &CancellationToken::new()), "VALIDATION_ERROR");
    expect_err(
        h.svc.export_binary_track(
            &h.owner,
            "interchange.aaf.export",
            binary_interchange::Format::Aaf,
            &cap,
            &v_t,
            &CancellationToken::new(),
        ),
        "VALIDATION_ERROR",
    );
    let permits = h.drain();
    expect_err(omf(&a_t, &CancellationToken::new()), "RESOURCE_LIMIT");
    drop(permits);
    expect_err(omf(&a_t, &cancel), "CANCELLED");
    assert!(
        !omf(&a_t, &CancellationToken::new())
            .unwrap()
            .document_base64
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn projects_dispatch_edits_interchange_imports_and_history_bounds() {
    let mut h = H::new().await;
    let cancel = CancellationToken::new();
    cancel.cancel();
    let mut c_req = Request::query("projects.create", json!({"name": "X"}));
    c_req.replay_scope = Some(h.scope.clone());
    c_req.idempotency_key = Some("pc-x".into());
    expect_err(
        h.svc.project_command(&h.owner, &c_req, &cancel),
        "CANCELLED",
    );

    let (pid, root_bin, sid, tids) = h.setup().await;
    let mut rev = "1".to_owned();

    let mut no_p = Request::query("bins.add", json!({"parent_id": root_bin, "name": "B"}));
    no_p.replay_scope = Some(h.scope.clone());
    no_p.idempotency_key = Some("np".into());
    expect_err(
        h.svc
            .project_command(&h.owner, &no_p, &CancellationToken::new()),
        "VALIDATION_ERROR",
    );
    no_p.project = Some(ProjectRef {
        id: pid.clone(),
        expected_revision: None,
    });
    expect_err(
        h.svc
            .project_command(&h.owner, &no_p, &CancellationToken::new()),
        "VALIDATION_ERROR",
    );
    assert_eq!(
        err_c(
            h.wp(
                &pid,
                "99",
                "bins.add",
                json!({"parent_id": root_bin, "name": "S"})
            )
            .await
        ),
        "STALE_REVISION"
    );

    let mut unk = Request::query("projects.unknown_edit", json!({}));
    unk.replay_scope = Some(h.scope.clone());
    unk.idempotency_key = Some("uk".into());
    unk.project = Some(ProjectRef {
        id: pid.clone(),
        expected_revision: Some(rev.clone()),
    });
    expect_err(
        h.svc
            .project_command(&h.owner, &unk, &CancellationToken::new()),
        "UNKNOWN_COMMAND",
    );

    let bv = ok_v(
        h.wp(
            &pid,
            &rev,
            "bins.add",
            json!({"parent_id": root_bin, "name": "R"}),
        )
        .await,
    );
    let bid = bv["created"]["bin_id"].as_str().unwrap().to_owned();
    rev = bv["revision"].as_str().unwrap().to_owned();
    rev = ok_v(
        h.wp(
            &pid,
            &rev,
            domain::BIN_UPDATE,
            json!({"bin_id": bid, "name": "S"}),
        )
        .await,
    )["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    rev = ok_v(
        h.wp(
            &pid,
            &rev,
            asset_labels::UPDATE,
            json!({"target_ids": [bid], "label_id": "cerulean"}),
        )
        .await,
    )["revision"]
        .as_str()
        .unwrap()
        .to_owned();

    let mp = j(&format!(
        r#"{{"sequence_id":"{sid}","name":"M1","at":{{"num":"0","den":"1"}},"length":{{"num":"0","den":"1"}},"color":"blue"}}"#
    ));
    let mv = ok_v(h.wp(&pid, &rev, "markers.place", mp).await);
    let mid = mv["created"]["marker_id"].as_str().unwrap().to_owned();
    rev = mv["revision"].as_str().unwrap().to_owned();
    let mu = j(&format!(
        r#"{{"sequence_id":"{sid}","marker_id":"{mid}","name":"M2","at":{{"num":"1","den":"1"}},"length":{{"num":"0","den":"1"}},"color":"green"}}"#
    ));
    rev = ok_v(h.wp(&pid, &rev, MARKER_UPDATE, mu).await)["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    rev = ok_v(
        h.wp(
            &pid,
            &rev,
            "markers.remove",
            json!({"sequence_id": sid, "marker_id": mid}),
        )
        .await,
    )["revision"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_eq!(
        err_c(
            h.wp(
                &pid,
                &rev,
                "clips.place",
                solid_place(&sid, &tids[0], r#""source_clock":"asset_relative","#)
            )
            .await
        ),
        "VALIDATION_ERROR"
    );
    let pc = ok_v(
        h.wp(&pid, &rev, "clips.place", solid_place(&sid, &tids[0], ""))
            .await,
    );
    let cid = pc["created"]["clip_ids"][0].as_str().unwrap().to_owned();
    rev = pc["revision"].as_str().unwrap().to_owned();

    let e1 = j(&format!(
        r#"{{"clip_id":"{cid}","effect":{{"capability_id":"nw.video.blur.box","signal_domain":"rgb8","strength":"light","bypass":false}}}}"#
    ));
    let ea = ok_v(h.wp(&pid, &rev, "effects.add", e1).await);
    let eid = ea["created"]["effect_id"].as_str().unwrap().to_owned();
    rev = ea["revision"].as_str().unwrap().to_owned();
    let e2 = j(&format!(
        r#"{{"clip_id":"{cid}","effect_id":"{eid}","effect":{{"capability_id":"nw.video.blur.box","signal_domain":"rgb8","strength":"heavy","bypass":true}}}}"#
    ));
    rev = ok_v(h.wp(&pid, &rev, "effects.update", e2).await)["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    rev = ok_v(
        h.wp(
            &pid,
            &rev,
            "effects.remove",
            json!({"clip_id": cid, "effect_id": eid}),
        )
        .await,
    )["revision"]
        .as_str()
        .unwrap()
        .to_owned();

    for (cmd, p) in [
        (
            "tracks.set_enabled",
            json!({"track_id": tids[0], "enabled": true}),
        ),
        (
            "tracks.set_locked",
            json!({"track_id": tids[1], "locked": true}),
        ),
        (
            "mixer.set_track_gain",
            json!({"track_id": tids[2], "gain_centidb": -300}),
        ),
        (
            "tracks.set_locked",
            json!({"track_id": tids[1], "locked": false}),
        ),
    ] {
        rev = ok_v(h.wp(&pid, &rev, cmd, p).await)["revision"]
            .as_str()
            .unwrap()
            .to_owned();
    }

    let ep = j(&format!(
        r#"{{"sequence_id":"{sid}","track_id":"{}","revision":"{rev}","range":{{"start":{{"num":"0","den":"1"}},"end":{{"num":"2","den":"1"}}}}}}"#,
        tids[0]
    ));
    let edl = ok_v(h.qp(&pid, "interchange.edl.export", ep.clone()).await)["document"]
        .as_str()
        .unwrap()
        .to_owned();
    let otio = ok_v(h.qp(&pid, "interchange.otio.export", ep.clone()).await)["document"]
        .as_str()
        .unwrap()
        .to_owned();
    for (c, code) in [
        ("interchange.fcp7.export", "FCP7_UNREPRESENTABLE"),
        ("interchange.fcpxml.export", "FCPXML_UNREPRESENTABLE"),
    ] {
        assert_eq!(err_c(h.qp(&pid, c, ep.clone()).await), code, "{c}");
    }
    let edl_in = json!({"sequence_id": sid, "track_id": tids[1], "frames_per_second": 24, "document": edl, "reels": []});
    rev = ok_v(h.wp(&pid, &rev, "interchange.edl.import", edl_in).await)["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let otio_in = json!({"sequence_id": sid, "track_id": tids[1], "start": {"num": "4", "den": "1"}, "document": otio, "sources": []});
    rev = ok_v(h.wp(&pid, &rev, "interchange.otio.import", otio_in).await)["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    for c in ["interchange.fcp7.import", "interchange.fcpxml.import"] {
        let p = json!({"sequence_id": sid, "track_id": tids[1], "start": {"num": "8", "den": "1"}, "document": "<invalid/>", "sources": []});
        err_c(h.wp(&pid, &rev, c, p).await);
    }
    for c in ["interchange.aaf.import", "interchange.omf.import"] {
        let p = json!({"sequence_id": sid, "track_id": tids[1], "start": null, "document_base64": "!!!", "sources": []});
        err_c(h.wp(&pid, &rev, c, p).await);
    }

    rev = ok_v(h.wp(&pid, &rev, "history.undo", json!({})).await)["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    rev = ok_v(h.wp(&pid, &rev, "history.redo", json!({})).await)["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        err_c(h.wp(&pid, &rev, "history.redo", json!({})).await),
        "NOTHING_TO_REDO"
    );
    ok_v(
        h.wp(
            &pid,
            &rev,
            "clips.remove",
            json!({"clip_ids": [cid], "mode": "lift", "link_policy": "expand"}),
        )
        .await,
    );
}
