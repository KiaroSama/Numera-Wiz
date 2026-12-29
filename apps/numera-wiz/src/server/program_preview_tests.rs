//! Offline behavioral tests for program_preview routes, human command prep, and MCP schema helpers.
use super::*;
use crate::human::{self, Command, Discovery, Effects, Gpu, Logs};
use crate::mcp;
use axum::{
    Json,
    body::to_bytes,
    extract::{Extension, OriginalUri, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri},
};
use clap::Parser;
use nw_domain::{
    effect_catalog, gpu_accel,
    preview::{
        ProgramPlaybackRequest, ProgramPreviewResolution, ProgramSegmentInput,
        program_delivery::{PROGRAM_MONITOR_HEADER, PROGRAM_MONITOR_REQUEST},
    },
    projects::{EntityId, ProjectId, Revision},
    time::{Rational, TimeRange},
};
use rmcp::ServerHandler;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex as SyncMutex, atomic::AtomicUsize},
    time::Instant,
};

#[derive(Parser)]
struct EffectsCli {
    #[command(subcommand)]
    cmd: Effects,
}

#[derive(Parser)]
struct GpuCli {
    #[command(subcommand)]
    cmd: Gpu,
}
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;

async fn test_owner() -> (tempfile::TempDir, Arc<Owner>, String, String) {
    let data = tempfile::tempdir().expect("tempdir");
    let service = Service::open(data.path().to_owned(), None)
        .await
        .expect("open service");
    let port = 43210;
    let origin = format!("http://127.0.0.1:{port}");
    let token = service
        .credential_for_origin("browser", Some(origin.clone()))
        .expect("issue browser token");
    let record = OwnerRecord {
        canonical_root: "unit-program-preview".into(),
        root_id: service.store.root_id().into(),
        epoch: service.epoch.clone(),
        build: "unit".into(),
        release_id: None,
        registry: registry_fingerprint(),
        port,
        bearer: "private-owner-token".into(),
    };
    let owner = Arc::new(Owner {
        service,
        record,
        leases: Mutex::new(HashMap::new()),
        public: Mutex::new(None),
        public_active: Arc::new(AtomicUsize::new(0)),
        stop: CancellationToken::new(),
        active: Arc::new(AtomicUsize::new(0)),
        idle_since: SyncMutex::new(Instant::now()),
        slots: Arc::new(Semaphore::new(32)),
        pairing: Mutex::new(HashMap::new()),
    });
    (data, owner, origin, token)
}

fn test_authority(
    owner: &Arc<Owner>,
    origin: Option<String>,
    token: Option<String>,
    listener_stop: CancellationToken,
) -> artifacts::DownloadAuthority {
    let context = owner
        .service
        .profile_context("browser")
        .expect("browser context");
    artifacts::DownloadAuthority {
        owner: Arc::clone(owner),
        token,
        origin,
        context,
        listener_stop,
    }
}

fn sample_playback_request() -> ProgramPlaybackRequest {
    ProgramPlaybackRequest {
        project_id: ProjectId::parse(uuid::Uuid::new_v4().to_string()).expect("project id"),
        selection: ProgramSegmentInput {
            sequence_id: EntityId::parse(uuid::Uuid::new_v4().to_string()).expect("seq id"),
            revision: Revision::parse("1").expect("rev"),
            range: TimeRange {
                start: Rational::ZERO,
                end: Rational::new(1, 1).expect("end"),
            },
            resolution: ProgramPreviewResolution::Compact,
        },
    }
}

async fn response_json(response: Response) -> (StatusCode, HeaderMap, Value) {
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("read body");
    let body: Value = serde_json::from_slice(&bytes).expect("json error body");
    (status, headers, body)
}

#[tokio::test]
async fn program_preview_open_rejects_query_params_and_invalid_monitor_headers() {
    let (_data, owner, origin, token) = test_owner().await;
    let authority = test_authority(&owner, Some(origin), Some(token), CancellationToken::new());
    let req = sample_playback_request();

    let response = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(authority.clone()),
        OriginalUri("/api/v1/previews/program?extra=1".parse::<Uri>().unwrap()),
        None,
        HeaderMap::new(),
        Json(req.clone()),
    )
    .await;
    let (status, _headers, body) = response_json(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "VALIDATION_ERROR");

    let mut wrong_version = HeaderMap::new();
    wrong_version.insert(PROGRAM_MONITOR_HEADER, HeaderValue::from_static("v2"));
    let response = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(authority.clone()),
        OriginalUri("/api/v1/previews/program".parse::<Uri>().unwrap()),
        None,
        wrong_version,
        Json(req.clone()),
    )
    .await;
    let (status, _headers, body) = response_json(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "VALIDATION_ERROR");

    let mut duplicate = HeaderMap::new();
    duplicate.append(
        PROGRAM_MONITOR_HEADER,
        HeaderValue::from_static(PROGRAM_MONITOR_REQUEST),
    );
    duplicate.append(
        PROGRAM_MONITOR_HEADER,
        HeaderValue::from_static(PROGRAM_MONITOR_REQUEST),
    );
    let response = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(authority),
        OriginalUri("/api/v1/previews/program".parse::<Uri>().unwrap()),
        None,
        duplicate,
        Json(req),
    )
    .await;
    let (status, _headers, body) = response_json(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "VALIDATION_ERROR");
}

#[tokio::test]
async fn program_preview_open_checks_authority_and_handles_missing_project() {
    let (_data, owner, origin, token) = test_owner().await;
    let stopped = CancellationToken::new();
    stopped.cancel();
    let stopped_auth = test_authority(&owner, Some(origin.clone()), Some(token.clone()), stopped);
    let req = sample_playback_request();

    let response = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(stopped_auth),
        OriginalUri("/api/v1/previews/program".parse::<Uri>().unwrap()),
        None,
        HeaderMap::new(),
        Json(req.clone()),
    )
    .await;
    let (status, _headers, body) = response_json(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "OWNER_STOPPING");

    let bad_token_auth = test_authority(
        &owner,
        Some(origin.clone()),
        Some("not-a-real-bearer".into()),
        CancellationToken::new(),
    );
    let response = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(bad_token_auth),
        OriginalUri("/api/v1/previews/program".parse::<Uri>().unwrap()),
        None,
        HeaderMap::new(),
        Json(req.clone()),
    )
    .await;
    let (status, _headers, body) = response_json(response).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "AUTHENTICATION_REQUIRED");

    let valid_auth = test_authority(&owner, Some(origin), Some(token), CancellationToken::new());
    let mut monitored = HeaderMap::new();
    monitored.insert(
        PROGRAM_MONITOR_HEADER,
        HeaderValue::from_static(PROGRAM_MONITOR_REQUEST),
    );
    let response = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(valid_auth),
        OriginalUri("/api/v1/previews/program".parse::<Uri>().unwrap()),
        None,
        monitored,
        Json(req),
    )
    .await;
    let (status, _headers, body) = response_json(response).await;
    assert!(
        status.is_client_error(),
        "unexpected status {status}: {body}"
    );
    assert_ne!(body["error"]["code"], "VALIDATION_ERROR");
}

#[tokio::test]
async fn program_preview_monitor_refresh_and_close_enforce_query_authority_and_decision_header() {
    let (_data, owner, origin, token) = test_owner().await;
    let id = uuid::Uuid::new_v4();
    let valid_auth = test_authority(
        &owner,
        Some(origin.clone()),
        Some(token.clone()),
        CancellationToken::new(),
    );

    let query_uri: Uri = format!("/api/v1/previews/program/{id}/monitor?foo=bar")
        .parse()
        .unwrap();
    let refresh_q = program_preview::refresh_monitor(
        Path(id),
        Extension(valid_auth.clone()),
        OriginalUri(query_uri.clone()),
    )
    .await;
    let (status, _headers, body) = response_json(refresh_q).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "VALIDATION_ERROR");

    let close_q = program_preview::close_monitor(
        Path(id),
        Extension(valid_auth.clone()),
        OriginalUri(query_uri),
    )
    .await;
    let (status, _headers, body) = response_json(close_q).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "VALIDATION_ERROR");

    let clean_uri: Uri = format!("/api/v1/previews/program/{id}/monitor")
        .parse()
        .unwrap();
    let refresh_missing = program_preview::refresh_monitor(
        Path(id),
        Extension(valid_auth.clone()),
        OriginalUri(clean_uri.clone()),
    )
    .await;
    let (status, headers, body) = response_json(refresh_missing).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "OBJECT_NOT_FOUND");
    assert_eq!(
        headers
            .get(program_preview::TEST_MONITOR_DECISION)
            .and_then(|value| value.to_str().ok()),
        Some("OBJECT_NOT_FOUND")
    );

    let close_missing = program_preview::close_monitor(
        Path(id),
        Extension(valid_auth),
        OriginalUri(clean_uri.clone()),
    )
    .await;
    let (status, headers, body) = response_json(close_missing).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "OBJECT_NOT_FOUND");
    assert!(
        headers
            .get(program_preview::TEST_MONITOR_DECISION)
            .is_none()
    );

    let stopped = CancellationToken::new();
    stopped.cancel();
    let stopped_auth = test_authority(&owner, Some(origin), Some(token), stopped);
    let refresh_stopped =
        program_preview::refresh_monitor(Path(id), Extension(stopped_auth), OriginalUri(clean_uri))
            .await;
    let (status, headers, body) = response_json(refresh_stopped).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "OWNER_STOPPING");
    assert_eq!(
        headers
            .get(program_preview::TEST_MONITOR_DECISION)
            .and_then(|value| value.to_str().ok()),
        Some("OWNER_STOPPING")
    );
}

#[test]
fn human_prepare_covers_effects_gpu_discovery_logs_and_op_commands() {
    let list_cli = EffectsCli::try_parse_from([
        "effects",
        "list",
        "--domain",
        "video",
        "--category",
        " color ",
        "--search",
        " brightness ",
        "--gpu-only",
        "--runnable-only",
        "--limit",
        "25",
        "--offset",
        "5",
    ])
    .expect("parse effects list");
    let list_req = human::prepare(Command::Effects(list_cli.cmd)).expect("effects list");
    assert_eq!(list_req.command.id, effect_catalog::LIST_COMMAND);
    assert_eq!(list_req.params["domain"], "video");
    assert_eq!(list_req.params["category"], "color");
    assert_eq!(list_req.params["search"], "brightness");
    assert_eq!(list_req.params["gpu_only"], true);
    assert_eq!(list_req.params["limit"], 25);
    assert_eq!(list_req.params["offset"], 5);

    let inspect_cli =
        EffectsCli::try_parse_from(["effects", "inspect", "nw.video.color.brightness_contrast"])
            .expect("parse effects inspect");
    let inspect_req = human::prepare(Command::Effects(inspect_cli.cmd)).expect("effects inspect");
    assert_eq!(inspect_req.command.id, effect_catalog::INSPECT_COMMAND);

    let blank_cli =
        EffectsCli::try_parse_from(["effects", "inspect", "   "]).expect("parse blank inspect");
    let empty_inspect =
        human::prepare(Command::Effects(blank_cli.cmd)).expect_err("blank capability rejected");
    assert!(empty_inspect.to_string().contains("capability_id"));

    let plan_cli = EffectsCli::try_parse_from([
        "effects",
        "plan",
        "nw.video.color.brightness_contrast",
        "--param",
        "brightness=0.25",
        "--prefer-gpu",
        "--width",
        "1280",
        "--height",
        "720",
    ])
    .expect("parse effects plan");
    let plan_req = human::prepare(Command::Effects(plan_cli.cmd)).expect("effects plan");
    assert_eq!(plan_req.command.id, effect_catalog::PLAN_COMMAND);
    assert_eq!(plan_req.params["prefer_gpu"], true);
    assert_eq!(plan_req.params["width"], 1280);

    let apply_cli = EffectsCli::try_parse_from([
        "effects",
        "apply",
        "nw.video.color.brightness_contrast",
        "--project",
        "proj-1",
        "--clip",
        "clip-1",
        "--param",
        "contrast=1.1",
    ])
    .expect("parse effects apply");
    let apply_req = human::prepare(Command::Effects(apply_cli.cmd)).expect("effects apply");
    assert_eq!(apply_req.command.id, effect_catalog::APPLY_COMMAND);
    assert_eq!(apply_req.params["project_id"], "proj-1");
    assert_eq!(apply_req.params["clip_id"], "clip-1");

    let status_cli =
        GpuCli::try_parse_from(["gpu", "status", "--probe"]).expect("parse gpu status");
    let status_req = human::prepare(Command::Gpu(status_cli.cmd)).expect("gpu status");
    assert_eq!(status_req.command.id, gpu_accel::STATUS_COMMAND);
    assert_eq!(status_req.params["probe"], true);

    let config_cli = GpuCli::try_parse_from([
        "gpu",
        "configure",
        "--mode",
        "max-throughput",
        "--backend",
        "vulkan",
        "--zero-copy=true",
        "--playback=true",
        "--decode=true",
        "--filters=true",
        "--encode=true",
        "--render=true",
        "--allow-cpu-fallback=true",
        "--extra-hw-frames",
        "24",
    ])
    .expect("parse gpu configure");
    let config_req = human::prepare(Command::Gpu(config_cli.cmd)).expect("gpu configure");
    assert_eq!(config_req.command.id, gpu_accel::CONFIGURE_COMMAND);
    assert_eq!(config_req.params["mode"], "max_throughput");
    assert_eq!(config_req.params["preferred_backend"], "vulkan");

    let bench_cli = GpuCli::try_parse_from([
        "gpu",
        "benchmark",
        "--codec",
        "hevc",
        "--frames",
        "30",
        "--width",
        "1280",
        "--height",
        "720",
    ])
    .expect("parse gpu benchmark");
    let bench_req = human::prepare(Command::Gpu(bench_cli.cmd)).expect("gpu benchmark");
    assert_eq!(bench_req.command.id, gpu_accel::BENCHMARK_COMMAND);
    assert_eq!(bench_req.params["codec"], "hevc");

    assert_eq!(
        human::prepare(Command::Logs(Logs::Status))
            .unwrap()
            .command
            .id,
        "logs.status"
    );
    assert_eq!(
        human::prepare(Command::Discovery(None)).unwrap().command.id,
        "commands.list"
    );
    assert_eq!(
        human::prepare(Command::Discovery(Some(Discovery::List)))
            .unwrap()
            .command
            .id,
        "commands.list"
    );
    let schema = human::prepare(Command::Discovery(Some(Discovery::Schema {
        id: "projects.inspect".into(),
    })))
    .unwrap();
    assert_eq!(schema.command.id, "commands.schema");
    assert_eq!(schema.params["id"], "projects.inspect");

    let op_empty = human::prepare(Command::Op {
        command_id: "logs.status".into(),
        params: None,
        file: None,
    })
    .unwrap();
    assert_eq!(op_empty.params, json!({}));

    let op_inline = human::prepare(Command::Op {
        command_id: "commands.schema".into(),
        params: Some(r#"{"id":"logs.status"}"#.into()),
        file: None,
    })
    .unwrap();
    assert_eq!(op_inline.params["id"], "logs.status");

    let temp = tempfile::tempdir().expect("tempdir");
    let json_path = temp.path().join("params.json");
    std::fs::write(&json_path, r#"{"id":"commands.list"}"#).expect("write params");
    let op_file = human::prepare(Command::Op {
        command_id: "commands.schema".into(),
        params: None,
        file: Some(json_path.clone()),
    })
    .unwrap();
    assert_eq!(op_file.params["id"], "commands.list");

    let both_err = human::prepare(Command::Op {
        command_id: "commands.schema".into(),
        params: Some("{}".into()),
        file: Some(json_path),
    })
    .expect_err("cannot pass both params and file");
    assert!(both_err.to_string().contains("either --params or --file"));
}

#[tokio::test]
async fn mcp_tool_schema_and_bridge_metadata_match_active_commands() {
    let (_data, owner, _origin, _token) = test_owner().await;
    let bridge = mcp::Bridge::http(Arc::clone(&owner.service));
    let info = bridge.get_info();
    assert_eq!(info.server_info.name, "numera-wiz");
    assert!(info.capabilities.tools.is_some());
    assert!(info.capabilities.resources.is_some());
    assert!(bridge.supported_protocol_versions().len() >= 2);

    assert!(mcp::tool("does.not.exist").is_none());
    assert!(bridge.get_tool("does.not.exist").is_none());

    let list_tool = mcp::tool("commands.list").expect("commands.list tool");
    assert_eq!(list_tool.name, "commands.list");
    assert_eq!(
        list_tool.input_schema.get("additionalProperties"),
        Some(&json!(false))
    );
    assert!(bridge.get_tool("commands.list").is_some());

    let create_tool = mcp::tool("projects.inspect").expect("project-scoped tool");
    assert_eq!(
        create_tool.input_schema["required"],
        json!(["params", "context"])
    );
    assert!(create_tool.output_schema.is_some());
    assert!(create_tool.input_schema["properties"]["context"]["properties"]["project"].is_object());
}
