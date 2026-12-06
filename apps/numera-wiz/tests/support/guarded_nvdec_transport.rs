//! Verify the hosted owner transports using the guarded NVIDIA decode request.
use super::Cli;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{
    DomainError,
    avc_export::H264Profile,
    commands::{Request, Response},
    preview::{self, Frame, FrameInput, nvdec},
    projects::{hash, validate_id},
    records::Asset,
};
use rmcp::{
    RoleClient, ServiceExt,
    model::CallToolRequestParams,
    service::RunningService,
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio_util::sync::CancellationToken;

const COMMAND: &str = "media.preview_frame";
const PROFILE: &str = "nvdec-transport";
const DEVICE: &str = "GPU-12345678-9abc-4def-8abc-1234567890ab";

async fn capture_fixture(cli: &Cli, path: &Path) {
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=128x72:rate=24:duration=1",
        "-map",
        "0:v:0",
        "-frames:v",
        "6",
        "-c:v",
        "libx264",
        "-preset",
        "medium",
        "-profile:v",
        "high",
        "-vf",
        "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        "-x264-params",
        "colorprim=bt709:transfer=bt709:colormatrix=bt709",
        "-threads",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_range",
        "tv",
        "-f",
        "matroska",
        path.to_str().unwrap(),
    ]
    .map(String::from);
    nw_platform::process::run(
        &cli.components.join("ffmpeg"),
        &args,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
}

async fn capture_main10(cli: &Cli, path: &Path, profile: nvdec::Profile) {
    let (encoder, preset, setting) = match profile {
        nvdec::Profile::HevcMain10Matroska => (
            "libx265",
            "ultrafast",
            [
                "-x265-params",
                "colorprim=bt709:transfer=bt709:colormatrix=bt709:range=limited",
            ],
        ),
        nvdec::Profile::Av1Main10Matroska => ("libsvtav1", "12", ["-svtav1-params", "lp=1"]),
        _ => panic!("Expected a 10-bit fixture profile"),
    };
    let mut args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-n",
        "-filter_threads",
        "1",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=256x256:rate=24:duration=1",
        "-an",
        "-frames:v",
        "6",
        "-c:v",
        encoder,
        "-threads",
        "2",
        "-pix_fmt",
        "yuv420p10le",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_range",
        "tv",
        "-preset",
        preset,
        "-vf",
        "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
    ]
    .map(String::from)
    .to_vec();
    args.extend(setting.map(String::from));
    args.push(path.to_str().unwrap().into());
    nw_platform::process::run(
        &cli.components.join("ffmpeg"),
        &args,
        Duration::from_secs(30),
        8192,
        CancellationToken::new(),
    )
    .await
    .unwrap();
}

async fn verify_main10(
    cli: &Cli,
    root: &Path,
    stdio: &RunningService<RoleClient, ()>,
    mut register: Request,
    main10: nvdec::Profile,
) -> (Value, Request) {
    let (cli_profile, eight_bit, probe_labels) = match main10 {
        nvdec::Profile::HevcMain10Matroska => (
            "hevc-main10",
            nvdec::Profile::HevcMainMatroska,
            [json!("Main 10"), json!("2"), json!(2)],
        ),
        nvdec::Profile::Av1Main10Matroska => (
            "av1-main10",
            nvdec::Profile::Av1MainMatroska,
            [json!("Main"), json!("0"), json!(0)],
        ),
        _ => panic!("Expected a 10-bit fixture profile"),
    };
    let source = root.join(format!("{cli_profile}.mkv"));
    capture_main10(cli, &source, main10).await;
    register.params = json!({"path":source});
    register.idempotency_key = Some(format!("nvdec-transport-source-{cli_profile}"));
    let registered = mcp(stdio, &register).await;
    assert_eq!(registered["ok"], true, "{registered}");
    let asset: Asset = serde_json::from_value(registered["result"].clone()).unwrap();
    assert_eq!(nvdec::Profile::for_source(&asset, 0).unwrap(), main10);
    assert_eq!(main10.decoded_surface(), nvdec::Surface::CudaP010le);
    assert_eq!(eight_bit.decoded_surface(), nvdec::Surface::CudaNv12);
    assert_eq!(
        main10.source_bytes(&asset, 0).unwrap(),
        std::fs::metadata(&source).unwrap().len()
    );
    assert_eq!(
        eight_bit.source_bytes(&asset, 0).unwrap_err().code,
        "VIDEO_DECODE_UNSUPPORTED"
    );
    for label in probe_labels {
        assert!(main10.accepts_probe_profile(&label));
    }
    let wrong_profile = if main10 == nvdec::Profile::HevcMain10Matroska {
        "Main"
    } else {
        "High"
    };
    for (field, value) in [
        ("profile", json!(wrong_profile)),
        ("pix_fmt", json!("yuv420p12le")),
        ("field_order", json!("tt")),
        ("color_transfer", json!("smpte2084")),
    ] {
        let mut wrong = asset.clone();
        wrong.probe.stream_details.get_mut(&0).unwrap()[field] = value;
        assert_eq!(
            main10.source_bytes(&wrong, 0).unwrap_err().code,
            "VIDEO_DECODE_UNSUPPORTED"
        );
        assert!(nvdec::Profile::for_source(&wrong, 0).is_err());
    }
    if main10 == nvdec::Profile::Av1Main10Matroska {
        let detail = &asset.probe.stream_details[&0];
        assert!(main10.accepts_probe_details(detail));
        for invalid in [
            "av01.0.00M.08.0.110.01.01.01.0",
            "av01.0.00M.12.0.110.01.01.01.0",
            "av01.0.00M.10.0.110.09.01.01.0",
            "av01.0.00M.10.0.110.01.01.01.1",
        ] {
            let mut wrong = asset.clone();
            wrong.probe.stream_details.get_mut(&0).unwrap()["mime_codec_string"] = json!(invalid);
            assert!(nvdec::Profile::for_source(&wrong, 0).is_err());
        }
        let args = vec!["-c:v".into(), "av1".into()];
        assert_ne!(
            main10.graph_sha256(&args).unwrap(),
            eight_bit.graph_sha256(&args).unwrap()
        );
    }

    let (cpu, status) = typed_cli(cli, &asset, false, false).await;
    assert_eq!(status, 0, "{cpu}");
    let frame: Frame = serde_json::from_value(cpu["result"].clone()).unwrap();
    assert_eq!(frame.source_sha256, asset.identity.sha256);
    assert!(frame.native_nvdec.is_none());
    let rgba = STANDARD.decode(&frame.rgba_base64).unwrap();
    assert_eq!(rgba.len(), preview::RGBA_BYTES);

    // The hosted Linux owner reaches the platform gate with authentic 10-bit media.
    let (required, status) = cli
        .human(&[
            "media",
            "preview-frame",
            "--asset",
            &asset.id,
            "--stream",
            "0",
            "--gpu-device",
            DEVICE,
            "--gpu-profile",
            cli_profile,
        ])
        .await;
    assert_eq!(
        status,
        i32::from(nvdec::unavailable().exit_code()),
        "{required}"
    );
    assert_eq!(required["error"]["code"], "GPU_ROUTE_UNAVAILABLE");
    let input = FrameInput {
        asset_id: asset.id,
        stream_index: 0,
        frame: 0,
        compute: Some(nvdec::ComputePolicy::required_profile(DEVICE, main10).unwrap()),
    };
    let mut request = Request::query(COMMAND, serde_json::to_value(input).unwrap());
    request.request_id = format!("guarded-nvdec-transport-{cli_profile}");
    let response = mcp(stdio, &request).await;
    assert_eq!(response["error"]["code"], "PERMISSION_DENIED");
    (
        json!({
            "source_sha256":asset.identity.sha256,
            "cpu_rgba_sha256":hash(&rgba),
            "required_error_code":required["error"]["code"],
        }),
        request,
    )
}

async fn mcp(peer: &RunningService<RoleClient, ()>, request: &Request) -> Value {
    let mut context = json!({"request_id": request.request_id});
    if let Some(scope) = &request.replay_scope {
        context["replay_scope"] = json!(scope);
    }
    if let Some(key) = &request.idempotency_key {
        context["idempotency_key"] = json!(key);
    }
    let args = rmcp::object!({"params": request.params, "context": context});
    let response = peer
        .call_tool(CallToolRequestParams::new(request.command.id.clone()).with_arguments(args))
        .await
        .unwrap();
    let value = serde_json::to_value(response).unwrap();
    let response = value["structuredContent"].clone();
    assert_eq!(response["request_id"], request.request_id);
    response
}

async fn typed_cli(cli: &Cli, asset: &Asset, scoped: bool, compute: bool) -> (Value, i32) {
    let mut args = Vec::new();
    if scoped {
        args.extend(["--access-profile", PROFILE]);
    }
    args.extend([
        "media",
        "preview-frame",
        "--asset",
        &asset.id,
        "--stream",
        "0",
        "--frame",
        "0",
    ]);
    if compute {
        args.extend(["--gpu-device", DEVICE]);
    }
    let (response, status) = cli.human(&args).await;
    let cli_id = response["request_id"]
        .as_str()
        .and_then(|id| id.strip_prefix("cli-"))
        .expect("Typed preview must return its generated CLI request ID");
    validate_id(cli_id).expect("Generated CLI request ID must have a canonical UUID suffix");
    (response, status)
}

fn assert_same_response(mut actual: Value, mut expected: Value) {
    for response in [&mut actual, &mut expected] {
        // The transport helpers already verified the CLI-generated or exact wire request ID.
        let request_id = response
            .as_object_mut()
            .unwrap()
            .remove("request_id")
            .unwrap();
        assert!(
            request_id
                .as_str()
                .is_some_and(|id| (1..=128).contains(&id.len()))
        );
        assert!(response.get("receipt_id").is_none());
    }
    assert!(
        actual == expected,
        "Guarded preview response differed across transports"
    );
}

async fn direct_command(
    client: &reqwest::Client,
    endpoint: &str,
    token: &str,
    request: &Request,
) -> Value {
    let response: Value = client
        .post(format!("{endpoint}/api/v1/commands"))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(response["request_id"], request.request_id);
    response
}

pub(super) async fn verify(directory: &Path) {
    let root = directory.join("guarded-nvdec");
    std::fs::create_dir(&root).unwrap();
    let cli = Cli {
        data: root.join("state"),
        components: std::env::var_os("NW_CAPTION_COMPONENTS")
            .expect("Hosted standard CPU media components")
            .into(),
        request_timeout: Duration::from_secs(40),
    };
    let source = root.join("fixture.mkv");
    capture_fixture(&cli, &source).await;
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let profile = cli
        .mutation(
            scope["replay_scope"].as_str().unwrap(),
            "nvdec-transport-profile",
            "access.profiles.put",
            json!({"name":PROFILE,"expected_revision":null,"enabled":true,"mode":"operate",
                "owned_object_access":true,"allowed_command_ids":["access.replay_scope.create","assets.register",COMMAND],
                "object_grants":[],"read_roots":[root],"write_roots":[]}),
        )
        .await;
    assert_eq!(profile["ok"], true, "{profile}");

    let mut command = cli.command();
    command.args(["bridge", "--access-profile", PROFILE]);
    let stdio = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let scope = mcp(
        &stdio,
        &Request::query("access.replay_scope.create", json!({})),
    )
    .await;
    assert_eq!(scope["ok"], true, "{scope}");
    let mut register = Request::query("assets.register", json!({"path":source}));
    register.replay_scope = Some(scope["result"]["replay_scope"].as_str().unwrap().into());
    register.idempotency_key = Some("nvdec-transport-source".into());
    let registered = mcp(&stdio, &register).await;
    assert_eq!(registered["ok"], true, "{registered}");
    assert!(registered["receipt_id"].is_string());
    let (hevc_main10, hevc_required) = verify_main10(
        &cli,
        &root,
        &stdio,
        register.clone(),
        nvdec::Profile::HevcMain10Matroska,
    )
    .await;
    let (av1_main10, av1_required) = verify_main10(
        &cli,
        &root,
        &stdio,
        register,
        nvdec::Profile::Av1Main10Matroska,
    )
    .await;
    let asset: Asset = serde_json::from_value(registered["result"].clone()).unwrap();
    let profile = &asset.probe.stream_details[&0]["profile"];
    assert_eq!(H264Profile::from_probe(profile), Some(H264Profile::High));
    assert_eq!(
        H264Profile::from_probe(&json!("100")),
        H264Profile::from_probe(&json!("High"))
    );
    assert_eq!(
        H264Profile::from_probe(&json!(100)),
        Some(H264Profile::High)
    );
    assert!(H264Profile::from_probe(&json!("110")).is_none());
    assert_eq!(
        nvdec::source_bytes(&asset, 0).unwrap(),
        std::fs::metadata(&source).unwrap().len()
    );
    let hevc = nvdec::Profile::HevcMainMatroska;
    assert!(hevc.accepts_probe_profile(&json!("Main")) && hevc.accepts_probe_profile(&json!("1")));
    assert!(hevc.accepts_probe_profile(&json!(1)));
    assert!(
        !hevc.accepts_probe_profile(&json!("Main 10")) && !hevc.accepts_probe_profile(&json!("2"))
    );
    assert_eq!(
        hevc.source_bytes(&asset, 0).unwrap_err().code,
        "VIDEO_DECODE_UNSUPPORTED"
    );

    let av1 = nvdec::Profile::Av1MainMatroska;
    let av1_header = "av01.0.00M.08.0.110.01.01.01.0";
    for probe_profile in [json!("Main"), json!("0"), json!(0)] {
        assert!(av1.accepts_probe_details(&json!({
            "profile":probe_profile,"mime_codec_string":av1_header,
        })));
    }
    for wrong_header in [
        "av01.0.00M.10.0.110.01.01.01.0",
        "av01.0.00M.08.0.110.02.02.01.0",
        "av01.0.00M.08.0.110.01.01.01.1",
        "av01.0.00M.08",
    ] {
        assert!(!av1.accepts_probe_details(&json!({
            "profile":"Main","mime_codec_string":wrong_header,
        })));
    }
    assert!(!av1.accepts_probe_details(&json!({
        "profile":"High","mime_codec_string":av1_header,
    })));
    assert_eq!(
        av1.source_bytes(&asset, 0).unwrap_err().code,
        "VIDEO_DECODE_UNSUPPORTED"
    );

    let mut input = FrameInput {
        asset_id: asset.id.clone(),
        stream_index: 0,
        frame: 0,
        compute: None,
    };
    let mut cpu = Request::query(COMMAND, serde_json::to_value(&input).unwrap());
    cpu.request_id = "guarded-nvdec-transport-cpu".into();
    input.compute = Some(nvdec::ComputePolicy::required(DEVICE).unwrap());
    let mut required = Request::query(COMMAND, serde_json::to_value(input).unwrap());
    required.request_id = "guarded-nvdec-transport-required".into();
    let (baseline, status) = typed_cli(&cli, &asset, false, false).await;
    assert_eq!(status, 0, "{baseline}");
    assert_eq!(baseline["ok"], true);
    let frame: Frame = serde_json::from_value(baseline["result"].clone()).unwrap();
    assert_eq!(frame.asset_id, asset.id);
    assert_eq!(frame.source_sha256, asset.identity.sha256);
    assert_eq!((frame.stream_index, frame.frame), (0, 0));
    assert_eq!(
        (frame.width, frame.height),
        (preview::WIDTH, preview::HEIGHT)
    );
    assert!(baseline["result"].get("native_nvdec").is_none());
    let rgba = STANDARD.decode(&frame.rgba_base64).unwrap();
    assert_eq!(rgba.len(), preview::RGBA_BYTES);
    let (pixels, trailing_bytes) = rgba.as_chunks::<4>();
    assert!(trailing_bytes.is_empty());
    assert!(
        pixels
            .iter()
            .any(|pixel| pixel[0] != pixel[1] && pixel[3] == 255)
    );

    let unavailable = nvdec::unavailable();
    let exit = i32::from(unavailable.exit_code());
    let owner_error =
        serde_json::to_value(Response::error(&required.request_id, unavailable)).unwrap();
    let (guarded, status) = typed_cli(&cli, &asset, false, true).await;
    assert_eq!(status, exit, "{guarded}");
    assert_same_response(guarded, owner_error.clone());
    let mut command = cli.command();
    command.args(["bridge", "--native-owner"]);
    let owner = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    assert_eq!(mcp(&owner, &required).await, owner_error);
    for request in [&hevc_required, &av1_required] {
        let response = mcp(&owner, request).await;
        assert_eq!(response["error"], owner_error["error"]);
    }
    assert_same_response(mcp(&owner, &cpu).await, baseline.clone());
    owner.cancel().await.unwrap();

    let refusal = DomainError::new(
        "PERMISSION_DENIED",
        "Required NVIDIA decode must be selected by the local owner",
    );
    let exit = i32::from(refusal.exit_code());
    let scoped_error =
        serde_json::to_value(Response::error(&required.request_id, refusal)).unwrap();
    let (guarded, status) = typed_cli(&cli, &asset, true, true).await;
    assert_eq!(status, exit, "{guarded}");
    assert_same_response(guarded, scoped_error.clone());
    for selected in ["hevc-main", "hevc-main10", "av1-main", "av1-main10"] {
        let (guarded, status) = cli
            .human(&[
                "--access-profile",
                PROFILE,
                "media",
                "preview-frame",
                "--asset",
                &asset.id,
                "--stream",
                "0",
                "--gpu-device",
                DEVICE,
                "--gpu-profile",
                selected,
            ])
            .await;
        assert_eq!(status, exit, "{guarded}");
        assert_same_response(guarded, scoped_error.clone());
    }
    let (scoped_cpu, status) = typed_cli(&cli, &asset, true, false).await;
    assert_eq!(status, 0, "{scoped_cpu}");
    assert_same_response(scoped_cpu, baseline.clone());
    assert_eq!(mcp(&stdio, &required).await, scoped_error);
    let cpu_reply = mcp(&stdio, &cpu).await;
    assert_same_response(cpu_reply.clone(), baseline);
    stdio.cancel().await.unwrap();

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let token_path = root.join("auth/http-token");
    let mut server = cli
        .command()
        .args([
            "serve",
            "--port",
            &port.to_string(),
            "--access-profile",
            PROFILE,
            "--token-file",
        ])
        .arg(&token_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(45), async {
        while !token_path.exists() {
            assert!(
                server.try_wait().unwrap().is_none(),
                "NVDEC HTTP controller exited before credential export"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("NVDEC HTTP credential deadline exceeded");
    let bearer =
        String::from_utf8(nw_platform::security::read_private(&token_path, 256).unwrap()).unwrap();
    let endpoint = format!("http://127.0.0.1:{port}");
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap();
    let transport = StreamableHttpClientTransport::with_client(
        client.clone(),
        StreamableHttpClientTransportConfig::with_uri(format!("{endpoint}/mcp"))
            .auth_header(&bearer),
    );
    let http = ().serve(transport).await.unwrap();
    assert_eq!(mcp(&http, &required).await, scoped_error);
    for request in [&hevc_required, &av1_required] {
        assert_eq!(mcp(&http, request).await["error"], scoped_error["error"]);
        assert_eq!(
            direct_command(&client, &endpoint, &bearer, request).await["error"],
            scoped_error["error"]
        );
    }
    assert!(
        mcp(&http, &cpu).await == cpu_reply,
        "Scoped MCP HTTP pixels differ"
    );
    assert_eq!(
        direct_command(&client, &endpoint, &bearer, &required).await,
        scoped_error
    );
    assert!(
        direct_command(&client, &endpoint, &bearer, &cpu).await == cpu_reply,
        "Scoped canonical HTTP pixels differ"
    );
    http.cancel().await.unwrap();
    server.kill().await.unwrap();
    server.wait().await.unwrap();

    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/owner-evidence");
    std::fs::create_dir_all(&evidence).unwrap();
    std::fs::write(evidence.join("guarded-nvdec-transports.json"),
        serde_json::to_vec_pretty(&json!({"scope":"Hosted guarded transport behavior",
            "required_owner_error":owner_error["error"],"required_scoped_error":scoped_error["error"],
            "owner_transports":["typed_cli","native_owner_stdio_mcp"],
            "scoped_transports":["typed_cli","stdio_mcp","streamable_http_mcp","canonical_http"],
            "registered_original_sha256":asset.identity.sha256,"shared_cpu_rgba_sha256":hash(&rgba),
            "hevc_main10":hevc_main10,"av1_main10":av1_main10,
            "hardware_decode_exercised":false,"browser_ui_exercised":false
        })).unwrap()).unwrap();
}
