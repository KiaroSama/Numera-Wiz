//! Coverage tests for human CLI preparation, MCP bridge dispatch, and preview HTTP delivery.
use super::*;
use crate::{
    Args, Mode,
    client::{NativeClient, OwnerRecord, registry_fingerprint},
    mcp::Bridge,
};
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use clap::Parser;
use nw_domain::{
    artifacts::ArtifactSummary,
    download::SaveControl,
    execution::CleanupLimits,
    metadata::{Patch as MetaPatch, Target as MetaTarget},
    mux::{CleanIntent, Stream, StreamKind},
    preview::{self as pv, program_delivery::PROGRAM_PATH},
    projects::{EntityId, ProjectId, Revision, asset_log},
    shortcuts::Keymap,
    time::{Rational, TimeRange},
    views::SnapshotPage,
};
use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, PaginatedRequestParams, ReadResourceRequestParams},
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;

const ID: &str = "10000000-0000-4000-8000-000000000001";
const ID2: &str = "20000000-0000-4000-8000-000000000002";
const CASES: &str = "\
shortcuts.inspect|shortcuts inspect
shortcuts.update|shortcuts update @km --expected-revision 3 --replay-scope sc --idempotency-key ik
interchange.ale.export|interchange export-ale --asset a1 --frame-rate 24
chapters.inspect|chapters inspect --asset a1
chapters.wave_cues|chapters wave-cues --asset a1
chapters.export|chapters export --asset a1
chapters.export|chapters export --asset a1 --include-global-metadata --keep-ranges @rn
chapters.remove|chapters remove --asset a1 --out @o
chapters.import|chapters import --asset a1 --out @o --ffmetadata @ff --include-global-metadata
metadata.patch|metadata patch --asset a1 --out @o --patch @pa
video-signaling.inspect|video-signaling inspect --asset a1 --stream 0
video-signaling.estimate|video-signaling estimate --asset a1 --stream 0 --stride 30
video-signaling.patch|video-signaling patch --asset a1 --out @o --stream 0 --range limited
video-signaling.patch|video-signaling patch --asset a1 --out @o --stream 0 --range full
video-signaling.patch|video-signaling patch-sar --asset a1 --out @o --stream 0 --sar 16/9
disposition.patch|disposition patch --asset a1 --out @o --stream 1 --add default --exclusive-default
assets.register|assets register @m --probe-timeout-seconds 30 --replay-scope sc --idempotency-key ik
assets.import_and_place|assets import-and-place --project @ID --expected-revision 3 --replay-scope sc --idempotency-key ik --path @m --sequence @ID --track @ID2 --stream-index 0 --source-start 0/1 --source-end 1/1 --at 0/1 --disable-probe-timeout
assets.register_folder|assets register-folder @rs --replay-scope sc --idempotency-key ik
assets.folder_inspect|assets folder-inspect s1
assets.list|assets list
assets.inspect|assets inspect a1
ui.asset_view_presets.list|assets view-presets list
assets.timecode.inspect|assets timecode --project @ID --revision 3 --clip @ID2
assets.timecode.update|assets update-timecode --project @ID --expected-revision 3 --replay-scope sc --idempotency-key ik --source @ID --asset @ID2 --reset
assets.timecode.update|assets update-timecode --project @ID --expected-revision 3 --replay-scope sc --idempotency-key ik --source @ID --asset @ID2 --start 01:00:00:00 --rate 24/1 --tape R1
assets.availability.scan|assets scan-availability --project @ID --revision 3 --source @ID2
assets.metadata.inspect|assets metadata --project @ID --revision 3 --asset @ID2
assets.labels.update|assets update-labels --project @ID --expected-revision 3 --replay-scope sc --idempotency-key ik --target @ID2 --label-id blue
assets.metadata.update|assets update-metadata --project @ID --expected-revision 3 --replay-scope sc --idempotency-key ik --asset @ID2 --file @lg
assets.output_suggest|assets output a1
streams.clean.resolve|streams resolve --streams-file @sp --intent-file @ip
streams.clean|streams clean --asset a1 --out @o --intent-file @ip --file-times new --replace-reviewed --limits-file @lp
streams.add|streams add --file @ap
streams.replace|streams replace --file @rp
streams.extract|streams extract --asset a1 --stream 1 --out @o
streams.extract.batch_plan|streams extract-batch --file @eb
streams.extract.folder_batch_plan|streams extract-folder --file @ef
streams.clean.report|streams report --asset a1 --intent-file @ip
plans.inspect|plans inspect p1
jobs.plan|jobs plan --asset a1 --file @jr
jobs.plan|jobs plan --asset a1 --file @jo
jobs.list|jobs list
jobs.cancel|jobs cancel j1 --replay-scope sc --idempotency-key ik
batches.list|batches list
streams.clean.batch_plan|batches plan --file @cb
media.encode_folder_plan|batches encode-folder --file @en
streams.clean.folder_batch_plan|batches plan-folder --file @cf
batches.plan_inspect|batches plan-inspect bp
batches.inspect|batches wait b1
batches.submit|batches submit --plan bp --plan-hash @bh --replay-scope sc --idempotency-key ik
batches.cancel|batches cancel b1 --replay-scope sc --idempotency-key ik
logs.status|logs status
commands.list|commands
commands.schema|commands schema commands.list
commands.list|op commands.list --params {}
commands.list|op commands.list --file @op
commands.list|op commands.list";

fn r2() -> TimeRange {
    TimeRange {
        start: Rational::ZERO,
        end: Rational::new(2, 1).unwrap(),
    }
}
fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}
fn wf(d: &Path, n: &str, v: &Value) -> PathBuf {
    let p = d.join(n);
    std::fs::write(&p, serde_json::to_vec(v).unwrap()).unwrap();
    p
}
fn amap(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}
fn orec(d: &Path, port: u16) -> OwnerRecord {
    OwnerRecord {
        canonical_root: nw_platform::files::path_text(d).unwrap(),
        root_id: "cov-r".into(),
        epoch: "cov-e".into(),
        build: "cov-b".into(),
        release_id: None,
        registry: registry_fingerprint(),
        port,
        bearer: "cov-t".into(),
    }
}
fn err_c(r: Result<Request>, e: &str) {
    match r {
        Ok(q) => panic!("expected {e}, got {}", q.command.id),
        Err(x) => assert_eq!(
            x.downcast_ref::<DomainError>().map(|d| d.code.as_str()),
            Some(e)
        ),
    }
}
fn cli(line: &str, vars: &[(&str, &str)]) -> Command {
    let mut full = vec!["nw".to_owned()];
    for tok in line.split_whitespace() {
        full.push(
            vars.iter()
                .find(|(k, _)| *k == tok)
                .map_or(tok, |(_, v)| *v)
                .to_owned(),
        );
    }
    match Args::try_parse_from(full).unwrap().command.unwrap() {
        Mode::Shortcuts { command } => Command::Shortcuts(command),
        Mode::Interchange { command } => Command::Interchange(command),
        Mode::Chapters { command } => Command::Chapters(command),
        Mode::Metadata { command } => Command::Metadata(command),
        Mode::VideoSignaling { command } => Command::VideoSignaling(command),
        Mode::Disposition { command } => Command::Disposition(command),
        Mode::Assets { command } => Command::Assets(command),
        Mode::Streams { command } => Command::Streams(command),
        Mode::Plans { command } => Command::Plans(command),
        Mode::Jobs { command } => Command::Jobs(command),
        Mode::Batches { command } => Command::Batches(command),
        Mode::Logs { command } => Command::Logs(command),
        Mode::Commands { command } => Command::Discovery(command),
        Mode::Op {
            command_id,
            params,
            file,
        } => Command::Op {
            command_id,
            params,
            file,
        },
        _ => panic!("unexpected mode"),
    }
}

#[test]
fn prepare_covers_remaining_cli_arms() {
    let d = tempfile::tempdir().unwrap();
    let (m, out) = (d.path().join("in.mkv"), d.path().join("out.mkv"));
    let (ms, os) = (m.to_str().unwrap(), out.to_str().unwrap());
    let rs = nw_platform::files::path_text(d.path()).unwrap();
    let (h, bh) = ("a".repeat(64), "b".repeat(64));
    let intent = serde_json::to_value(CleanIntent::preserving_all()).unwrap();
    let lim = serde_json::to_value(CleanupLimits::default()).unwrap();
    let ff = d.path().join("c.ffmeta");
    std::fs::write(&ff, b";FFMETADATA1\n").unwrap();
    let sel = json!({"kind":"audio","ordinal":1});
    let imp = json!({"version":1,"compatibility_profile":"ffmwiz_v1","settings":{}});
    let meta = serde_json::to_value(MetaPatch {
        target: MetaTarget::Global {},
        set: Default::default(),
        remove: vec!["title".into()],
    })
    .unwrap();
    let stms = serde_json::to_value(vec![Stream {
        index: 0,
        kind: StreamKind::Video,
        codec: "h264".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    }])
    .unwrap();
    let files: Vec<PathBuf> = [
        ("i.json", intent.clone()),
        ("km.json", serde_json::to_value(Keymap::default()).unwrap()),
        ("p.json", meta),
        ("r.json", serde_json::to_value(vec![r2()]).unwrap()),
        ("s.json", stms),
        ("lim.json", lim.clone()),
        ("a.json", json!({"target":"a1","additions":[{"asset_id":"a2","selector":{"kind":"all"}}],"output":os,"conversion":"forbid"})),
        ("rep.json", json!({"target":"a1","remove":[{"kind":"original_index","index":1}],"additions":[],"metadata":"preserve","output":os,"conversion":"forbid"})),
        ("eb.json", json!({"items":[{"target":{"asset_id":"a1","output":os},"selector":sel}],"failure_policy":"reject_all"})),
        ("ef.json", json!({"snapshot_id":"s1","snapshot_hash":h,"output_root":rs,"selector":sel,"failure_policy":"reject_all"})),
        ("jr.json", imp.clone()),
        ("jo.json", json!({"job":imp,"input_valid":true,"diagnostics":[]})),
        ("jb.json", json!({"job":imp,"input_valid":false,"diagnostics":[]})),
        ("cb.json", json!({"items":[{"asset_id":"a1","output":os}],"intent":intent,"file_times":"new","execution_limits":lim,"failure_policy":"reject_all","unresolved_policy":"reject"})),
        ("ef2.json", json!({"snapshot_id":"s1","snapshot_hash":h,"output_root":rs,"container":"matroska","codec":"h264","crf":23,"preset":"fast","audio":{"kind":"drop"},"failure_policy":"reject_all"})),
        ("cf.json", json!({"snapshot_id":"s1","snapshot_hash":h,"output_root":rs,"intent":intent,"file_times":"new","execution_limits":lim,"failure_policy":"reject_all","unresolved_policy":"reject"})),
        ("l.json", serde_json::to_value(asset_log::Fields::default()).unwrap()),
        ("op.json", json!({})),
    ].into_iter().map(|(n, v)| wf(d.path(), n, &v)).collect();
    let p = |i: usize| files[i].to_str().unwrap();
    let vars = [
        ("@ID", ID),
        ("@ID2", ID2),
        ("@m", ms),
        ("@o", os),
        ("@rs", rs.as_str()),
        ("@bh", bh.as_str()),
        ("@ff", ff.to_str().unwrap()),
        ("@ip", p(0)),
        ("@km", p(1)),
        ("@pa", p(2)),
        ("@rn", p(3)),
        ("@sp", p(4)),
        ("@lp", p(5)),
        ("@ap", p(6)),
        ("@rp", p(7)),
        ("@eb", p(8)),
        ("@ef", p(9)),
        ("@jr", p(10)),
        ("@jo", p(11)),
        ("@jb", p(12)),
        ("@cb", p(13)),
        ("@en", p(14)),
        ("@cf", p(15)),
        ("@lg", p(16)),
        ("@op", p(17)),
    ];
    for row in CASES.lines() {
        let (expected, line) = row.split_once('|').unwrap();
        let req = prepare(cli(line, &vars)).unwrap();
        assert_eq!(req.command.id, expected, "{line}");
    }
    err_c(
        prepare(cli(
            "video-signaling estimate --asset a1 --stream 0 --stride 7",
            &vars,
        )),
        "INVALID_RANGE_SAMPLING",
    );
    err_c(
        prepare(cli("jobs plan --asset a1 --file @jb", &vars)),
        "INVALID_JOB_DOCUMENT",
    );
    err_c(
        prepare(Command::Op {
            command_id: "commands.list".into(),
            params: Some("{}".into()),
            file: Some(files[17].clone()),
        }),
        "VALIDATION_ERROR",
    );
    err_c(
        prepare(Command::Assets(Assets::Register {
            path: m.clone(),
            probe: ProbePolicy {
                probe_timeout_seconds: Some(1),
                disable_probe_timeout: true,
            },
            identity: MutationIdentity {
                replay_scope: "s".into(),
                idempotency_key: "k".into(),
                request_id: None,
            },
        })),
        "VALIDATION_ERROR",
    );
    assert!(
        prepare(cli(
            "shortcuts update @km --expected-revision x --replay-scope sc --idempotency-key ik",
            &vars
        ))
        .is_err()
    );
    assert!(
        prepare(cli(
            "video-signaling patch-sar --asset a1 --out @o --stream 0 --sar bad",
            &vars
        ))
        .is_err()
    );
    std::fs::write(&ff, vec![b'a'; nw_domain::chapters::MAX_TEXT_BYTES + 1]).unwrap();
    err_c(
        prepare(cli(
            "chapters import --asset a1 --out @o --ffmetadata @ff",
            &vars,
        )),
        "RESOURCE_LIMIT",
    );
    std::fs::write(&ff, [0xff, 0xfe]).unwrap();
    err_c(
        prepare(cli(
            "chapters import --asset a1 --out @o --ffmetadata @ff",
            &vars,
        )),
        "INVALID_CHAPTERS",
    );
    let mp = d.path().join("mp.json");
    let mv = [("@mp", mp.to_str().unwrap())];
    std::fs::write(&mp, vec![b' '; nw_domain::media::MAX_PLAN_BYTES + 1]).unwrap();
    err_c(
        prepare(cli(
            "jobs submit-media --plan-file @mp --replay-scope sc --idempotency-key ik",
            &mv,
        )),
        "RESOURCE_LIMIT",
    );
    std::fs::write(&mp, [0xff]).unwrap();
    err_c(
        prepare(cli(
            "jobs submit-media --plan-file @mp --replay-scope sc --idempotency-key ik",
            &mv,
        )),
        "VALIDATION_ERROR",
    );
}

fn obs_still(id: &str, mime: &str) -> Value {
    json!({"metadata":{"observation_id":id,"target":{"kind":"registered_source","asset_id":"a1","stream_index":0,"frame_index":0},"actual_frame_index":0,"timing":null,"source_sha256":"a".repeat(64),"component_sha256":"b".repeat(64),"graph_sha256":"c".repeat(64),"frame_selection":"decoded_index","source_policy":"original_required","display_profile":"source_monitor_rgba8","fit":"contain","encoding":{"format":"png"},"delivery":"inline","width":160,"height":90,"mime_type":mime,"encoded_byte_count":3,"encoded_sha256":sha(b"PNG")},"png_base64":"UE5H"})
}
fn obs_audio() -> Value {
    json!({"metadata":{"observation_id":"aud-1","target":{"asset_id":"a1","stream_index":1},"range":{"start":0,"end":4},"sample_rate":8000,"channel_layout":"mono","frames":4,"source_sha256":"a".repeat(64),"component_sha256":"b".repeat(64),"graph_sha256":"c".repeat(64),"source_policy":"original_required","encoding":{"format":"wave_pcm16"},"delivery":"inline","mime_type":pv::WAVE_MIME_TYPE,"encoded_byte_count":3,"encoded_sha256":sha(b"WAV")},"audio_base64":"V0FW"})
}

#[tokio::test]
async fn mcp_bridge_covers_discovery_resources_call_tool_and_observations() {
    let d = tempfile::tempdir().unwrap();
    let (reply, mode) = (Arc::new(Mutex::new(json!({}))), Arc::new(Mutex::new("ok")));
    let (r2, m2) = (Arc::clone(&reply), Arc::clone(&mode));
    let router = Router::new().route("/api/v1/commands", post(move |Json(req): Json<Value>| {
        let (reply, mode) = (Arc::clone(&r2), Arc::clone(&m2));
        async move {
            let rid = req["request_id"].as_str().unwrap_or("r").to_owned();
            match *mode.lock().unwrap() {
                "dom" => (StatusCode::BAD_REQUEST, Json(json!({"error":{"code":"DENIED","message":"no","retryable":false}}))),
                "err" => (StatusCode::OK, Json(json!({"request_id":rid,"ok":false,"error":{"code":"DENIED","message":"no","retryable":false}}))),
                _ => (StatusCode::OK, Json(json!({"request_id":rid,"ok":true,"result":reply.lock().unwrap().clone()}))),
            }
        }
    }));
    let ln = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = ln.local_addr().unwrap().port();
    let srv = tokio::spawn(async move { axum::serve(ln, router).await.unwrap() });
    let bridge =
        Bridge::stdio(NativeClient::for_test_owner(orec(d.path(), port), None, false).unwrap());
    let (c_io, s_io) = tokio::io::duplex(256 * 1024);
    let st = tokio::spawn(async move { bridge.serve(s_io).await.unwrap() });
    let mcp = ().serve(c_io).await.unwrap();
    let p1 = mcp.list_tools(None).await.unwrap();
    assert!(!p1.tools.is_empty());
    if let Some(c) = p1.next_cursor {
        assert!(
            !mcp.list_tools(Some(PaginatedRequestParams::default().with_cursor(Some(c))))
                .await
                .unwrap()
                .tools
                .is_empty()
        );
    }
    for b in ["bad", "tools-v1-0", "tools-v1-99999999", "tools-v1-abc"] {
        assert!(
            mcp.list_tools(Some(
                PaginatedRequestParams::default().with_cursor(Some(b.into()))
            ))
            .await
            .is_err()
        );
    }
    *reply.lock().unwrap() = serde_json::to_value(SnapshotPage {
        schema_version: 1,
        project_revision: None,
        snapshot_id: "s1".into(),
        snapshot_expires_at: "2030-01-01T00:00:00Z".into(),
        projection: "artifacts".into(),
        items: vec![ArtifactSummary {
            artifact_id: "a1".into(),
            manifest_uri: "numera://artifact/a1/manifest".into(),
            job_id: "j1".into(),
            encoded_byte_count: "10".into(),
            sha256: "a".repeat(64),
        }],
        next_cursor: Some("c2".into()),
        event_cursor: None,
        total_count: 1,
        count_accuracy: "exact".into(),
    })
    .unwrap();
    let ls = mcp.list_resources(None).await.unwrap();
    assert_eq!(
        (ls.resources.len(), ls.next_cursor.as_deref()),
        (1, Some("c2"))
    );
    *reply.lock().unwrap() = json!({"bad":true});
    assert!(mcp.list_resources(None).await.is_err());
    *mode.lock().unwrap() = "err";
    assert!(mcp.list_resources(None).await.is_err());
    let uri = "numera://artifact/a1/manifest";
    let mut rs = ReadResourceRequestParams::new(uri);
    rs.request_state = Some("x".into());
    assert!(mcp.read_resource(rs).await.is_err());
    assert!(
        mcp.read_resource(ReadResourceRequestParams::new("https://x.invalid/m"))
            .await
            .is_err()
    );
    assert!(
        mcp.read_resource(ReadResourceRequestParams::new(uri))
            .await
            .is_err()
    );
    *mode.lock().unwrap() = "ok";
    *reply.lock().unwrap() = json!({"blob":"z".repeat(70_000)});
    assert!(
        mcp.read_resource(ReadResourceRequestParams::new(uri))
            .await
            .is_err()
    );
    *reply.lock().unwrap() = json!({"artifact_id":"a1"});
    assert_eq!(
        mcp.read_resource(ReadResourceRequestParams::new(uri))
            .await
            .unwrap()
            .contents
            .len(),
        1
    );
    let call = |id: &'static str, a: Value| {
        mcp.call_tool(CallToolRequestParams::new(id).with_arguments(amap(a)))
    };
    for b in [
        json!({"params":{},"context":{"bogus":1}}),
        json!({}),
        json!({"params":{},"credential_file":"x"}),
    ] {
        assert!(call("commands.list", b).await.is_err());
    }
    assert_eq!(
        call(
            "access.credentials.issue",
            json!({"params":{},"credential_file":"rel"})
        )
        .await
        .unwrap()
        .is_error,
        Some(true)
    );
    assert_eq!(call("commands.list", json!({"params":{},"context":{"request_id":"r1","replay_scope":"sc","idempotency_key":"ik"}})).await.unwrap().is_error, Some(false));
    for m in ["err", "dom"] {
        *mode.lock().unwrap() = m;
        assert_eq!(
            call("commands.list", json!({"params":{}}))
                .await
                .unwrap()
                .is_error,
            Some(true)
        );
    }
    *mode.lock().unwrap() = "ok";
    for v in [obs_still("o1", pv::PNG_MIME_TYPE), obs_audio()] {
        *reply.lock().unwrap() = v;
        assert_eq!(
            call(pv::OBSERVE_COMMAND, json!({"params":{}}))
                .await
                .unwrap()
                .is_error,
            Some(false)
        );
    }
    for v in [
        obs_still("o2", "image/jpeg"),
        obs_still(&"x".repeat(70_000), pv::PNG_MIME_TYPE),
    ] {
        *reply.lock().unwrap() = v;
        assert!(
            call(pv::OBSERVE_COMMAND, json!({"params":{}}))
                .await
                .is_err()
        );
    }
    drop(mcp);
    st.abort();
    srv.abort();
}

#[tokio::test]
async fn preview_delivery_covers_retained_segment_program_and_http_error_branches() {
    let d = tempfile::tempdir().unwrap();
    let payload: &'static [u8] = b"0123456789abcdef";
    let psha = sha(payload);
    let (cm, mm, pm) = (
        Arc::new(Mutex::new("src")),
        Arc::new(Mutex::new("ok")),
        Arc::new(Mutex::new("ok")),
    );
    let (cm2, mm2, pm2, p2) = (
        Arc::clone(&cm),
        Arc::clone(&mm),
        Arc::clone(&pm),
        psha.clone(),
    );
    let router = Router::new()
        .route("/api/v1/commands", post(move |Json(req): Json<Value>| {
            let (cm, psha) = (Arc::clone(&cm2), p2.clone());
            async move {
                let rid = req["request_id"].as_str().unwrap_or("r").to_owned();
                let pb = |m: &str| pv::SegmentPlayback { segment_id: ID.into(), sha256: psha.clone(), bytes: 16, mime_type: m.into(), initialization: pv::SegmentBytes { offset: 0, length: 8 }, fragments: vec![pv::SegmentBytes { offset: 8, length: 8 }], expires_in_seconds: 30 };
                let sel = pv::ProgramSegmentInput { sequence_id: EntityId::parse(ID).unwrap(), revision: Revision::parse("3").unwrap(), range: r2(), resolution: pv::ProgramPreviewResolution::Compact };
                let body = match *cm.lock().unwrap() {
                    "fail" => json!({"request_id":rid,"ok":false,"error":{"code":"DENIED","message":"no","retryable":false}}),
                    "none" => json!({"request_id":rid,"ok":true}),
                    "rid" => json!({"request_id":"other","ok":true}),
                    "rc" => json!({"request_id":rid,"ok":true,"receipt_id":"rc"}),
                    "pseg" => json!({"request_id":rid,"ok":true,"result":pv::ProgramSegment{project_id:ProjectId::parse(ID).unwrap(),selection:sel,capture_sha256:"b".repeat(64),playback:pb("video/mp4; codecs=\"avc1.64000c, mp4a.40.2\"")}}),
                    "pplay" => json!({"request_id":rid,"ok":true,"result":{"method":"POST","path":PROGRAM_PATH,"request":pv::ProgramPlaybackRequest{project_id:ProjectId::parse(ID).unwrap(),selection:sel}}}),
                    _ => json!({"request_id":rid,"ok":true,"result":{"segment_id":ID,"sha256":psha,"bytes":16,"mime_type":"video/mp4; codecs=\"avc1.64000c\"","initialization":{"offset":0,"length":8},"fragments":[{"offset":8,"length":8}],"expires_in_seconds":30,"selection":{"asset_id":"a1","video_stream":0,"audio_stream":null},"source_sha256":"b".repeat(64),"requested_range":{"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}}}}),
                };
                (StatusCode::OK, Json(body))
            }
        }))
        .route("/api/v1/previews/{id}/mp4", get(move || {
            let mm = Arc::clone(&mm2);
            async move {
                let mut h = HeaderMap::new();
                h.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("video/mp4"));
                h.insert(header::CONTENT_ENCODING, header::HeaderValue::from_static("identity"));
                match *mm.lock().unwrap() {
                    "status" => (StatusCode::NOT_FOUND, h, br#"{"error":{"code":"NOT_FOUND","message":"gone"}}"#.to_vec()),
                    "mime" => { h.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/octet-stream")); (StatusCode::OK, h, payload.to_vec()) }
                    "range" => { h.insert(header::CONTENT_RANGE, header::HeaderValue::from_static("bytes 0-15/16")); (StatusCode::OK, h, payload.to_vec()) }
                    "enc" => { h.insert(header::CONTENT_ENCODING, header::HeaderValue::from_static("gzip")); (StatusCode::OK, h, payload.to_vec()) }
                    "short" => (StatusCode::OK, h, payload[..12].to_vec()),
                    _ => (StatusCode::OK, h, payload.to_vec()),
                }
            }
        }))
        .route(PROGRAM_PATH, post(move || {
            let pm = Arc::clone(&pm2);
            async move {
                let mut h = HeaderMap::new();
                h.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("video/mp4; codecs=\"avc1.64000c, mp4a.40.2\""));
                h.insert(header::CONTENT_ENCODING, header::HeaderValue::from_static("identity"));
                match *pm.lock().unwrap() {
                    "status" => (StatusCode::INTERNAL_SERVER_ERROR, h, br#"{"error":{"code":"FAILED","message":"boom"}}"#.to_vec()),
                    "mime" => { h.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/plain")); (StatusCode::OK, h, payload.to_vec()) }
                    "empty" => (StatusCode::OK, h, Vec::new()),
                    _ => (StatusCode::OK, h, payload.to_vec()),
                }
            }
        }));
    let ln = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = ln.local_addr().unwrap().port();
    let srv = tokio::spawn(async move { axum::serve(ln, router).await.unwrap() });
    let cli = NativeClient::for_test_owner(orec(d.path(), port), None, false).unwrap();
    let dir = d.path();
    let save = |req: &Request, n: &str| {
        let path = dir.join(n);
        let ctl = Arc::new(SaveControl::default());
        let req = req.clone();
        let cli = &cli;
        async move { cli.save_preview(&req, &path, None, &ctl).await }
    };
    let sreq = Request::query(
        "previews.source_segment",
        json!({"asset_id":"a1","video_stream":0,"audio_stream":null}),
    );
    assert!(save(&sreq, "s.mp4").await.unwrap().ok);
    assert_eq!(std::fs::read(d.path().join("s.mp4")).unwrap(), payload);
    let cancel = Arc::new(SaveControl::default());
    cancel.cancel();
    assert!(
        cli.save_preview(&sreq, &d.path().join("c.mp4"), None, &cancel)
            .await
            .is_err()
    );
    *cm.lock().unwrap() = "fail";
    assert!(!save(&sreq, "f.mp4").await.unwrap().ok);
    for b in ["none", "rid", "rc"] {
        *cm.lock().unwrap() = b;
        assert!(save(&sreq, &format!("{b}.mp4")).await.is_err());
    }
    *cm.lock().unwrap() = "src";
    for b in ["status", "mime", "range", "enc", "short"] {
        *mm.lock().unwrap() = b;
        assert!(save(&sreq, &format!("m-{b}.mp4")).await.is_err());
    }
    assert!(
        save(&Request::query("commands.list", json!({})), "w.mp4")
            .await
            .is_err()
    );
    *mm.lock().unwrap() = "ok";
    *cm.lock().unwrap() = "pseg";
    let mut psr = Request::query(
        pv::PROGRAM_SEGMENT_COMMAND,
        json!({"sequence_id":ID,"revision":"3","range":{"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}}}),
    );
    psr.project = Some(commands::ProjectRef {
        id: ID.into(),
        expected_revision: None,
    });
    assert!(save(&psr, "ps.mp4").await.unwrap().ok);
    assert_eq!(std::fs::read(d.path().join("ps.mp4")).unwrap(), payload);
    *cm.lock().unwrap() = "pplay";
    let mut ppr = Request::query(pv::PROGRAM_PLAYBACK_COMMAND, psr.params.clone());
    ppr.project = psr.project.clone();
    assert!(save(&ppr, "pp.mp4").await.unwrap().ok);
    assert_eq!(std::fs::read(d.path().join("pp.mp4")).unwrap(), payload);
    for b in ["status", "mime", "empty"] {
        *pm.lock().unwrap() = b;
        assert!(save(&ppr, &format!("p-{b}.mp4")).await.is_err());
    }
    srv.abort();
}
