//! Exercise official HTTP lifecycle, browser upload, range delivery and redacted owner logs.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};

use super::observation_case::*;

pub(super) async fn run(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
    evidence: &TransportEvidence<'_>,
    cleanup_evidence: &mut CleanupEvidence,
) {
    let TransportEvidence {
        configuration,
        initial,
        configured,
        observation,
        cli_project_semantics,
    } = *evidence;
    let Configuration {
        request: config_import,
        imported,
        ..
    } = configuration;
    let ConfiguredPlan {
        declarative,
        config_plan,
        ..
    } = configured;
    let MediaObservation {
        audio,
        source_preview,
        observed_still,
        still_sources,
    } = observation;
    let InitialEvidence {
        capabilities,
        ale,
        expected_ale: expected,
        ..
    } = initial;
    let planned_output = &configured.planned_output;
    let token_file = media.directory.path().join("auth/http-token");
    let evidence = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/owner-evidence")
        .join(format!("http-controller-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&evidence).unwrap();
    let (mut server, port) = start_controller(cli, &token_file, &evidence).await;
    let token =
        String::from_utf8(nw_platform::security::read_private(&token_file, 256).unwrap()).unwrap();
    let issued_file = media.directory.path().join("auth/revocation-token");
    let selected_port = port.to_string();
    let issue_args = [
        "access",
        "tokens",
        "issue",
        "--for-access-profile",
        "operator",
        "--port",
        &selected_port,
        "--out",
        issued_file.to_str().unwrap(),
        "--json",
    ];
    let (issued, status) = cli.human(&issue_args).await;
    assert_eq!(status, 0, "{issued}");
    let issued_bearer =
        String::from_utf8(nw_platform::security::read_private(&issued_file, 256).unwrap()).unwrap();
    assert!(
        !issued.to_string().contains(&issued_bearer),
        "Token stdout contains metadata only"
    );
    let (collision, status) = cli.human(&issue_args).await;
    assert_eq!(status, 4);
    assert_eq!(collision["error"]["code"], "OUTPUT_COLLISION");
    assert_eq!(
        nw_platform::security::read_private(&issued_file, 256).unwrap(),
        issued_bearer.as_bytes()
    );
    let direct = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let endpoint = format!("http://127.0.0.1:{port}/api/v1/commands");
    let response = direct
        .post(&endpoint)
        .bearer_auth(&issued_bearer)
        .json(&Request::query("commands.list", json!({})))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let (revoked, status) = cli
        .human(&[
            "access",
            "tokens",
            "revoke",
            "--token-id",
            issued["token_id"].as_str().unwrap(),
            "--json",
        ])
        .await;
    assert_eq!(status, 0, "{revoked}");
    assert_eq!(revoked["result"]["revoked"], true);
    assert_eq!(
        direct
            .post(&endpoint)
            .bearer_auth(&issued_bearer)
            .json(&Request::query("commands.list", json!({})))
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::UNAUTHORIZED
    );
    for (ordinal, (lifecycle, cleanup_route)) in [
        (
            ClientLifecycleMode::Initialize,
            CleanupRoute::OfficialMcpHttpInitialize,
        ),
        (
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
            CleanupRoute::OfficialMcpHttpDiscover,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let transport = StreamableHttpClientTransport::with_client(
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
                .auth_header(&token),
        );
        let http = ().serve_with_lifecycle(transport, lifecycle).await.unwrap();
        assert_eq!(
            call!(
                http,
                "config.import.ffmwiz",
                config_import.clone(),
                json!({})
            ),
            *imported
        );

        assert_eq!(
            &call!(http, "capabilities.refresh", json!({}), json!({})),
            capabilities
        );
        let probed = call!(http, "media.probe", json!({"path":media.source}), json!({}));
        assert_eq!(probed["streams"].as_array().unwrap().len(), 3);
        assert_eq!(probed["streams"][1]["tags"]["language"], "eng");
        let scope = call!(http, "access.replay_scope.create", json!({}), json!({}))["replay_scope"]
            .as_str()
            .unwrap()
            .to_owned();
        let scoped_wave = call!(
            http,
            "assets.register",
            json!({"path":media.directory.path().join("rf64-cue.wav")}),
            json!({"replay_scope":scope,"idempotency_key":format!("register-ale-http-{ordinal}")})
        );
        let scoped_ale = call!(
            http,
            "interchange.ale.export",
            json!({"asset_ids":[scoped_wave["id"]]}),
            json!({})
        );
        assert_eq!(scoped_ale["document_sha256"], ale["document_sha256"]);
        assert_eq!(scoped_ale["document"], *expected);
        let asset = call!(
            http,
            "assets.register",
            json!({"path":media.source}),
            json!({"replay_scope":scope,"idempotency_key":format!("register-http-{ordinal}")})
        );
        assert_eq!(
            call!(
                http,
                "jobs.plan",
                json!({"asset_id":asset["id"],"job_document":declarative["job"]}),
                json!({})
            )["hash"],
            config_plan["hash"],
        );
        let compared = call!(
            http,
            "media.analyze.audio_tracks",
            json!({"asset_id":asset["id"],"stream_indices":[1,2]}),
            json!({})
        );
        assert_eq!(compared["duplicate_groups"], json!([]));
        assert_eq!(compared["tracks"].as_array().unwrap().len(), 2);
        assert_audio_extraction(&call!(
            http,
            "streams.extract",
            json!({"asset_id":asset["id"],"stream_index":1,
            "output":media.directory.path().join(format!("http-extraction-{ordinal}.mkv"))}),
            json!({})
        ));
        let volume = call!(
            http,
            "media.analyze.volume",
            json!({"asset_id":asset["id"],"stream_index":1}),
            json!({})
        );
        assert_volume(&volume, &asset);
        for format in [None, Some("text"), Some("json")] {
            let mut params = json!({"asset_id":asset["id"]});
            if let Some(format) = format {
                params["format"] = json!(format);
            }
            let report = call!(http, "media.report", params.clone(), json!({}));
            assert_eq!(report, cli.query("media.report", params).await);
            assert_eq!(report["format"].as_str(), format);
        }
        assert_loudness(
            &call!(
                http,
                "media.analyze.loudness",
                json!({"asset_id":asset["id"],"stream_index":1}),
                json!({})
            ),
            &asset,
        );
        assert_identical_video(
            &call!(
                http,
                "media.analyze.reference",
                reference_input(&asset),
                json!({})
            ),
            &asset,
        );
        assert_frame_observations(
            &call!(
                http,
                "media.analyze.stream",
                frame_observation_input(&asset),
                json!({})
            ),
            &asset,
        );
        let tag = format!("http-{ordinal}");
        let http_project_semantics = project_sdk!(http, scope, asset, &tag);
        assert_eq!(http_project_semantics, *cli_project_semantics);
        let http_preview = call!(
            http,
            "media.preview_frame",
            json!({"asset_id":asset["id"],"stream_index":0,"frame":2}),
            json!({})
        );
        assert!(
            http_preview["rgba_base64"] == source_preview["rgba_base64"],
            "HTTP preview pixels differ"
        );
        let http_still = http
            .call_tool(
                CallToolRequestParams::new("previews.observe")
                    .with_arguments(rmcp::object!({"params": still_observation_input(&asset)})),
            )
            .await
            .unwrap();
        assert_mcp_still(
            serde_json::to_value(http_still).unwrap(),
            &asset,
            observed_still,
        );
        let http_audio = http
            .call_tool(
                CallToolRequestParams::new("previews.observe")
                    .with_arguments(rmcp::object!({"params":audio_observation_input(&asset)})),
            )
            .await
            .unwrap();
        assert_mcp_audio(serde_json::to_value(http_audio).unwrap(), &asset, audio);
        for (index, (path, probe, cli_preview)) in still_sources.iter().enumerate() {
            let still = call!(
                http,
                "assets.register",
                json!({"path":path}),
                json!({"replay_scope":scope,"idempotency_key":format!("register-still-http-{ordinal}-{index}")})
            );
            assert_eq!(&still["probe"], probe);
            let preview = call!(
                http,
                "media.preview_frame",
                json!({"asset_id":still["id"],"stream_index":0,"frame":0}),
                json!({})
            );
            assert_eq!(preview["source_sha256"], cli_preview["source_sha256"]);
            assert!(preview["rgba_base64"] == cli_preview["rgba_base64"]);
        }
        let report = call!(
            http,
            "streams.clean.report",
            json!({"asset_ids":[asset["id"]],"intent":fixture::rules()}),
            json!({})
        );
        assert_eq!(report["resolved_files"], 1);
        assert_eq!(
            report["files"][0]["selected_original_indices"],
            json!([0, 1, 2])
        );
        let output = media.directory.path().join(format!("http-{ordinal}.mkv"));
        let plan = call!(
            http,
            "streams.clean",
            json!({"asset_id":asset["id"],"output":output,"intent":fixture::rules()}),
            json!({})
        );
        let submit = json!({"plan_id":plan["id"],"plan_hash":plan["hash"]});
        let identity =
            json!({"replay_scope":scope,"idempotency_key":format!("submit-http-{ordinal}")});
        let accepted = call!(http, "jobs.submit", submit.clone(), identity.clone());
        let repeated = call!(http, "jobs.submit", submit, identity);
        assert_eq!(accepted["job_id"], repeated["job_id"]);
        let job = cli.completed(accepted["job_id"].as_str().unwrap()).await;
        assert_eq!(job["state"], "succeeded", "{job}");
        assert_eq!(job["plan"]["hash"], plan["hash"]);
        cleanup_evidence.assert_and_observe(cleanup_route, media, &plan, &job, &output);
        let artifact_id = format!("job-{}", accepted["job_id"].as_str().unwrap());
        let manifest = call!(
            http,
            "artifacts.manifest",
            json!({"artifact_id":artifact_id}),
            json!({})
        );
        assert_eq!(manifest["suggested_name"], format!("http-{ordinal}.mkv"));
        assert_eq!(manifest["sha256"], job["artifact"]["sha256"]);
        let resource = http
            .read_resource(rmcp::model::ReadResourceRequestParams::new(
                manifest["manifest_uri"].as_str().unwrap(),
            ))
            .await
            .unwrap();
        assert_artifact_resource(resource, &manifest);
        let chunk = call!(
            http,
            "artifacts.read_chunk",
            json!({"artifact_id":artifact_id,"expected_sha256":manifest["sha256"],"offset":"0","length":31}),
            json!({})
        );
        assert_eq!(
            STANDARD
                .decode(chunk["data_base64"].as_str().unwrap())
                .unwrap(),
            std::fs::read(&media.source).unwrap()[..31]
        );
        http.cancel().await.unwrap();
    }
    let configured = cli
        .mutation(
            scope,
            "configured-copy",
            "jobs.submit",
            json!({"plan_id":config_plan["id"],"plan_hash":config_plan["hash"]}),
        )
        .await;
    assert_eq!(configured["ok"], true, "{configured}");
    let completed_config = cli
        .completed(configured["result"]["job_id"].as_str().unwrap())
        .await;
    assert_eq!(completed_config["state"], "succeeded", "{completed_config}");
    let projected = fixture::probe(&media.bin, planned_output).await;
    assert_eq!(projected["streams"][1]["tags"]["language"], "fas");
    assert_eq!(projected["streams"][2]["tags"]["language"], "eng");
    configured_audio::verify(cli, media, scope).await;
    configured_sparse_audio::verify(cli, media, scope).await;

    // Browser intake bytes use their own bounded route; canonical registration/job
    // acceptance still uses the same official SDK and durable receipt contracts.
    let browser_token_file = media.directory.path().join("auth/browser-token");
    let (issued, status) = cli
        .human(&[
            "access",
            "tokens",
            "issue",
            "--for-access-profile",
            "browser",
            "--port",
            &port.to_string(),
            "--out",
            browser_token_file.to_str().unwrap(),
            "--json",
        ])
        .await;
    assert_eq!(status, 0, "{issued}");
    let browser_bearer =
        String::from_utf8(nw_platform::security::read_private(&browser_token_file, 256).unwrap())
            .unwrap();
    assert!(
        !issued.to_string().contains(&browser_bearer),
        "Token issuance must never print a bearer"
    );
    let bearer = browser_bearer.as_str();
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let endpoint = format!("http://127.0.0.1:{port}");
    let fixture_bytes = std::fs::read(&media.source).unwrap();
    let ticket: Value = client
        .post(format!("{endpoint}/api/v1/uploads"))
        .bearer_auth(bearer)
        .json(
            &json!({"display_name":"Browser original.mkv","bytes":fixture_bytes.len().to_string()}),
        )
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let completed: Value = client
        .put(format!(
            "{endpoint}/api/v1/uploads/{}",
            ticket["upload_id"].as_str().unwrap()
        ))
        .bearer_auth(bearer)
        .header("Content-Type", "application/octet-stream")
        .body(fixture_bytes.clone())
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(completed["upload_id"], ticket["upload_id"]);
    let transport = StreamableHttpClientTransport::with_client(
        client.clone(),
        StreamableHttpClientTransportConfig::with_uri(format!("{endpoint}/mcp"))
            .auth_header(bearer),
    );
    let browser = ().serve(transport).await.unwrap();
    let browser_scope =
        call!(browser, "access.replay_scope.create", json!({}), json!({}))["replay_scope"]
            .as_str()
            .unwrap()
            .to_owned();
    let identity =
        json!({"replay_scope":browser_scope,"idempotency_key":"register-browser-intake"});
    let asset = call!(
        browser,
        "assets.register",
        json!({"upload_id":ticket["upload_id"]}),
        identity.clone()
    );
    let retry = call!(
        browser,
        "assets.register",
        json!({"upload_id":ticket["upload_id"]}),
        identity
    );
    assert_eq!(asset["id"], retry["id"]);
    assert_eq!(asset["display_name"], "Browser original.mkv");
    let owner_suggestion = cli
        .query("assets.output_suggest", json!({"id":asset["id"]}))
        .await;
    let owner_output = std::path::Path::new(owner_suggestion["output"].as_str().unwrap());
    assert_eq!(
        owner_output.parent().unwrap().canonicalize().unwrap(),
        cli.data.join("exports").canonicalize().unwrap()
    );
    assert!(!owner_output.exists(), "The suggestion allocates no file");
    let denied: Value = client
        .post(format!("{endpoint}/api/v1/commands"))
        .bearer_auth(&token)
        .json(&Request::query(
            "media.probe",
            json!({"path":asset["identity"]["path"]}),
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(denied["ok"], false);
    assert_eq!(denied["error"]["code"], "PERMISSION_DENIED");
    let destination = call!(
        browser,
        "assets.output_suggest",
        json!({"id":asset["id"]}),
        json!({})
    );
    let plan = call!(
        browser,
        "streams.clean",
        json!({"asset_id":asset["id"],"output":destination["output"],"intent":fixture::rules()}),
        json!({})
    );
    let accepted = call!(
        browser,
        "jobs.submit",
        json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        json!({"replay_scope":browser_scope,"idempotency_key":"submit-browser-intake"})
    );
    let job = cli.completed(accepted["job_id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "succeeded");
    assert_eq!(
        std::fs::read(destination["output"].as_str().unwrap()).unwrap(),
        fixture_bytes
    );
    // The browser profile has write-only exports. Its job purpose still admits exact output reads.
    let artifact_id = format!("job-{}", accepted["job_id"].as_str().unwrap());
    let manifest = call!(
        browser,
        "artifacts.manifest",
        json!({"artifact_id":artifact_id}),
        json!({})
    );
    let canonical_data = cli.data.canonicalize().unwrap();
    for path in [cli.data.as_path(), canonical_data.as_path()] {
        assert!(
            !contains_manifest_path(&manifest, path.to_str().unwrap()),
            "Browser manifest exposed its local data directory"
        );
    }
    let bytes_url = format!("{endpoint}{}", manifest["bytes_route"].as_str().unwrap());
    let etag = format!("\"{}\"", manifest["sha256"].as_str().unwrap());
    let response = client
        .get(&bytes_url)
        .bearer_auth(bearer)
        .header("If-Match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["etag"], etag);
    assert_eq!(response.bytes().await.unwrap().as_ref(), fixture_bytes);
    for (range, start, end) in [
        ("bytes=3-19", 3, 20),
        ("bytes=-13", fixture_bytes.len() - 13, fixture_bytes.len()),
        ("bytes=131067-131097", 131067, 131098),
    ] {
        let response = client
            .get(&bytes_url)
            .bearer_auth(bearer)
            .header("Range", range)
            .header("If-Match", &etag)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            response.headers()[reqwest::header::CONTENT_RANGE],
            format!("bytes {start}-{}/{}", end - 1, fixture_bytes.len())
        );
        assert_eq!(
            response.bytes().await.unwrap().as_ref(),
            &fixture_bytes[start..end]
        );
    }
    assert_eq!(
        client
            .get(&bytes_url)
            .bearer_auth(bearer)
            .header("Range", "bytes=0-1,4-5")
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::RANGE_NOT_SATISFIABLE
    );
    assert_eq!(
        client
            .get(&bytes_url)
            .bearer_auth(bearer)
            .header("If-Match", format!("\"{}\"", "0".repeat(64)))
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        client
            .get(&bytes_url)
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::NOT_FOUND,
        "A copied output route supplies no object authority"
    );
    let original = std::path::Path::new(destination["output"].as_str().unwrap());
    std::fs::rename(original, original.with_extension("retained-original")).unwrap();
    std::fs::write(original, &fixture_bytes).unwrap();
    assert_eq!(
        client
            .get(&bytes_url)
            .bearer_auth(bearer)
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::PRECONDITION_FAILED,
        "Identical replacement bytes are not the published physical object"
    );
    browser.cancel().await.unwrap();
    let topology_bearer = tokio::time::timeout(
        Duration::from_secs(120),
        project_topology::run(
            cli,
            scope,
            port,
            &media.directory.path().join("auth/topology-token"),
        ),
    )
    .await
    .expect("Whole public topology transport phase exceeded 120 seconds");
    tokio::time::timeout(
        Duration::from_secs(60),
        project_topology::verify_track_lanes(cli, port, &topology_bearer),
    )
    .await
    .expect("Cross-lane transport phase exceeded 60 seconds");
    let mix_peak_bearer = tokio::time::timeout(
        Duration::from_secs(90),
        mix_peak_case::verify(cli, media.directory.path(), scope, port),
    )
    .await
    .expect("Mix peak parity exceeded 90 seconds");
    let clock_bearer = tokio::time::timeout(
        Duration::from_secs(90),
        clock_case::verify(cli, media, scope, port),
    )
    .await
    .expect("Original source clock parity exceeded 90 seconds");
    let status = cli.query("logs.status", json!({})).await;
    assert_eq!(status["configured"], true);
    assert_eq!(status["writer_healthy"], true);
    assert_eq!(status["retained_file_limit"], 5);
    let logs = std::path::Path::new(status["directory"].as_str().unwrap());
    let mut events = 0;
    for bytes in retained_log_snapshot(logs) {
        let text = std::str::from_utf8(&bytes).unwrap();
        for value in [
            &token,
            &issued_bearer,
            &browser_bearer,
            &topology_bearer,
            &mix_peak_bearer,
            &clock_bearer,
        ] {
            assert!(
                !text.contains(value.as_str()),
                "Protected logs must not contain a transport bearer"
            );
        }
        for line in bytes
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            let row = nw_domain::commands::decode_json(line).unwrap();
            assert!(
                ["INFO", "WARNING", "ERROR", "DEBUG"].contains(&row["level"].as_str().unwrap())
            );
            assert!(row["timestamp"].is_string());
            if row.get("fields").is_some() {
                events += 1;
            }
        }
    }
    assert!(
        events > 0,
        "Actual detached-owner work must produce protected structured events"
    );
    server.kill().await.unwrap();
    server.wait().await.unwrap();
}

fn retained_log_snapshot(logs: &Path) -> Vec<Vec<u8>> {
    'snapshot: for _ in 0..3 {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(logs).unwrap() {
            let path = entry.unwrap().path();
            if path
                .extension()
                .is_some_and(|extension| extension == "jsonl")
            {
                match nw_platform::security::read_private(&path, 2 * 1024 * 1024 + 1024) {
                    Ok(bytes) => files.push(bytes),
                    Err(error) => {
                        if matches!(
                            std::fs::symlink_metadata(&path),
                            Err(status) if status.kind() == std::io::ErrorKind::NotFound
                        ) {
                            continue 'snapshot;
                        }
                        panic!("Failed to read protected owner log: {error}");
                    }
                }
            }
        }
        return files;
    }
    panic!("Could not capture a complete protected owner log listing during rotation");
}

async fn start_controller(
    cli: &Cli,
    token_file: &Path,
    evidence: &Path,
) -> (tokio::process::Child, u16) {
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    let mut attempt = 1;
    'launch: loop {
        let bind = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = bind.local_addr().unwrap().port();
        let server_log = evidence.join(format!("http-controller-stderr-{attempt}.log"));
        let log = std::fs::File::create_new(&server_log).unwrap();
        drop(bind);
        let mut server = cli
            .command()
            .args([
                "serve",
                "--port",
                &port.to_string(),
                "--access-profile",
                "operator",
                "--token-file",
            ])
            .arg(token_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let endpoint = json!(format!("http://127.0.0.1:{port}")).to_string();
        let endpoint_field = format!("endpoint={}", endpoint.escape_debug());
        loop {
            if let Some(status) = server.try_wait().unwrap() {
                let log = std::fs::read_to_string(&server_log).unwrap();
                let port_in_use = log.lines().any(|line| {
                    line.split_once(" [ERROR] Operation failed ")
                        .is_some_and(|(_, fields)| {
                            fields
                                .split_ascii_whitespace()
                                .any(|field| field == "code=PORT_IN_USE")
                        })
                });
                if attempt == 1
                    && !status.success()
                    && port_in_use
                    && !token_file.exists()
                    && std::time::Instant::now() < deadline
                {
                    attempt += 1;
                    continue 'launch;
                }
                panic!(
                    "HTTP controller exited before protected credential export: {status}; {log}"
                );
            }
            if token_file.is_file()
                && std::fs::read_to_string(&server_log)
                    .unwrap()
                    .lines()
                    .any(|line| {
                        line.split_once(" [INFO] Scoped HTTP API/MCP ready; credential omitted ")
                            .is_some_and(|(_, fields)| {
                                fields
                                    .split_ascii_whitespace()
                                    .any(|field| field == endpoint_field)
                            })
                    })
            {
                return (server, port);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "HTTP controller startup deadline exceeded; {}",
                std::fs::read_to_string(&server_log).unwrap()
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}
