//! Exercise both official stdio handshakes, scoped artifacts, and explicit delegation.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::observation_case::*;

pub(super) async fn run(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
    source: &RegisteredSource,
    id: &str,
    evidence: &TransportEvidence<'_>,
    cleanup_evidence: &mut CleanupEvidence,
) {
    let RegisteredSource {
        asset,
        response: registered,
        ..
    } = source;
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
    let capabilities = &initial.capabilities;
    let profile = json!({"name":"operator","expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,"allowed_command_ids":["projects.list","projects.create","projects.inspect","sequences.create",nw_domain::projects::subsequence::COMMAND,"sequences.inspect","timeline.navigate_gap",nw_domain::projects::frame_match::COMMAND,"audio.gain.update","clips.place","clips.move","clips.split",nw_domain::projects::through_edits::JOIN,"clips.remove","history.undo","history.redo","commands.list","commands.schema","access.replay_scope.create","media.probe","media.preview_frame","previews.observe","media.analyze.volume","media.analyze.loudness","media.analyze.reference","media.analyze.stream","media.analyze.audio_tracks","media.report","capabilities.inspect","capabilities.refresh","config.import.ffmwiz","assets.register","interchange.ale.export","streams.clean","streams.extract","streams.clean.report","plans.inspect","jobs.plan","jobs.submit","jobs.inspect","jobs.list","jobs.cancel","artifacts.list","artifacts.manifest","artifacts.read_chunk"],"object_grants":[],"read_roots":[media.directory.path()],"write_roots":[media.directory.path()]});
    assert_eq!(
        cli.mutation(
            scope,
            "create-operator",
            "access.profiles.put",
            profile.clone()
        )
        .await["ok"],
        true
    );
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", "operator"]);
    let stdio = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    assert_eq!(
        call!(
            stdio,
            "config.import.ffmwiz",
            config_import.clone(),
            json!({})
        ),
        *imported
    );
    let mut blocked = config_import.clone();
    blocked["source"] = json!(format!(
        "{FFM_WIZ_CONFIG}raw_ffmpeg_args=-i unexpected.mkv\n"
    ));
    let blocked = call!(stdio, "config.import.ffmwiz", blocked, json!({}));
    assert_eq!(blocked["input_valid"], false);
    assert_eq!(
        blocked["diagnostics"].as_array().unwrap().last().unwrap()["code"],
        "expert_options_require_typed_review"
    );

    assert_eq!(
        &call!(stdio, "capabilities.refresh", json!({}), json!({})),
        capabilities
    );
    let device_denied = stdio
        .call_tool(
            CallToolRequestParams::new("capabilities.refresh")
                .with_arguments(rmcp::object!({"params":{"devices":true}})),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(device_denied).unwrap()["structuredContent"]["error"]["code"],
        "PERMISSION_DENIED"
    );
    let private_preview = stdio
        .call_tool(
            CallToolRequestParams::new("media.preview_frame").with_arguments(
                rmcp::object!({"params":{"asset_id":asset["id"],"stream_index":0,"frame":2}}),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(private_preview).unwrap()["structuredContent"]["error"]["code"],
        "OBJECT_NOT_FOUND"
    );
    let private_still = stdio
        .call_tool(
            CallToolRequestParams::new("previews.observe")
                .with_arguments(rmcp::object!({"params": still_observation_input(asset)})),
        )
        .await
        .unwrap();
    let private_still = serde_json::to_value(private_still).unwrap();
    assert_eq!(
        private_still["structuredContent"]["error"]["code"],
        "OBJECT_NOT_FOUND"
    );
    assert_eq!(private_still["content"][0]["type"], "text");
    let observed = call!(
        stdio,
        "media.probe",
        json!({"path":media.source}),
        json!({})
    );
    assert_eq!(observed["streams"].as_array().unwrap().len(), 3);
    // A path grant does not authorize an object created by another principal.
    let denied = stdio
        .call_tool(
            CallToolRequestParams::new("jobs.inspect")
                .with_arguments(rmcp::object!({"params":{"id":id}})),
        )
        .await
        .unwrap();
    let denied = serde_json::to_value(denied).unwrap();
    assert_eq!(
        denied["structuredContent"]["error"]["code"],
        "OBJECT_NOT_FOUND"
    );
    let absent = stdio
        .call_tool(
            CallToolRequestParams::new("jobs.inspect")
                .with_arguments(rmcp::object!({"params":{"id":"absent-job"}})),
        )
        .await
        .unwrap();
    assert_eq!(
        denied["structuredContent"]["error"],
        serde_json::to_value(absent).unwrap()["structuredContent"]["error"],
        "Official MCP must not disclose unauthorized object existence"
    );
    let operator_scope =
        call!(stdio, "access.replay_scope.create", json!({}), json!({}))["replay_scope"]
            .as_str()
            .unwrap()
            .to_owned();
    let asset_registration = json!({
        "params": {"path": media.source},
        "context": {"replay_scope": operator_scope, "idempotency_key": "register-stdio"}
    })
    .as_object()
    .unwrap()
    .clone();
    let operator_registration = stdio
        .call_tool(
            CallToolRequestParams::new("assets.register")
                .with_arguments(asset_registration.clone()),
        )
        .await
        .unwrap();
    let operator_registration = serde_json::to_value(operator_registration).unwrap();
    let registration = &operator_registration["structuredContent"];
    assert_eq!(registration["ok"], true, "{operator_registration}");
    let receipt_id = registration["receipt_id"].as_str().unwrap();
    assert!(!receipt_id.is_empty());
    let operator_asset = registration["result"].clone();
    assert_eq!(
        call!(
            stdio,
            "jobs.plan",
            json!({"asset_id":operator_asset["id"],"job_document":declarative["job"]}),
            json!({})
        )["hash"],
        config_plan["hash"],
    );
    let compared = call!(
        stdio,
        "media.analyze.audio_tracks",
        json!({"asset_id":operator_asset["id"],"stream_indices":[1,2]}),
        json!({})
    );
    assert_eq!(compared["duplicate_groups"], json!([]));
    assert_eq!(compared["tracks"].as_array().unwrap().len(), 2);
    assert_audio_extraction(&call!(
        stdio,
        "streams.extract",
        json!({"asset_id":operator_asset["id"],"stream_index":1,
        "output":media.directory.path().join("stdio-extraction.mkv")}),
        json!({})
    ));
    let volume = call!(
        stdio,
        "media.analyze.volume",
        json!({"asset_id":operator_asset["id"],"stream_index":1}),
        json!({})
    );
    assert_volume(&volume, &operator_asset);
    for format in [None, Some("text"), Some("json")] {
        let mut params = json!({"asset_id":operator_asset["id"]});
        if let Some(format) = format {
            params["format"] = json!(format);
        }
        let report = call!(stdio, "media.report", params.clone(), json!({}));
        assert_eq!(report, cli.query("media.report", params).await);
        assert_eq!(report["format"].as_str(), format);
    }
    assert_loudness(
        &call!(
            stdio,
            "media.analyze.loudness",
            json!({"asset_id":operator_asset["id"],"stream_index":1}),
            json!({})
        ),
        &operator_asset,
    );
    assert_identical_video(
        &call!(
            stdio,
            "media.analyze.reference",
            reference_input(&operator_asset),
            json!({})
        ),
        &operator_asset,
    );
    assert_frame_observations(
        &call!(
            stdio,
            "media.analyze.stream",
            frame_observation_input(&operator_asset),
            json!({})
        ),
        &operator_asset,
    );
    let wrong_stream = stdio
        .call_tool(
            CallToolRequestParams::new("media.analyze.volume").with_arguments(
                rmcp::object!({"params":{"asset_id":operator_asset["id"],"stream_index":0}}),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(wrong_stream).unwrap()["structuredContent"]["error"]["code"],
        "INPUT_DENIED"
    );
    let stdio_preview = call!(
        stdio,
        "media.preview_frame",
        json!({"asset_id":operator_asset["id"],"stream_index":0,"frame":2}),
        json!({})
    );
    assert!(
        stdio_preview["rgba_base64"] == source_preview["rgba_base64"],
        "stdio preview pixels differ"
    );
    let stdio_still = stdio
        .call_tool(
            CallToolRequestParams::new("previews.observe").with_arguments(
                rmcp::object!({"params": still_observation_input(&operator_asset)}),
            ),
        )
        .await
        .unwrap();
    assert_mcp_still(
        serde_json::to_value(stdio_still).unwrap(),
        &operator_asset,
        observed_still,
    );
    let stdio_audio = stdio
        .call_tool(
            CallToolRequestParams::new("previews.observe")
                .with_arguments(rmcp::object!({"params":audio_observation_input(&operator_asset)})),
        )
        .await
        .unwrap();
    assert_mcp_audio(
        serde_json::to_value(stdio_audio).unwrap(),
        &operator_asset,
        audio,
    );
    for (ordinal, (path, probe, cli_preview)) in still_sources.iter().enumerate() {
        let still = call!(
            stdio,
            "assets.register",
            json!({"path":path}),
            json!({"replay_scope":operator_scope,"idempotency_key":format!("register-still-stdio-{ordinal}")})
        );
        assert_eq!(&still["probe"], probe);
        let preview = call!(
            stdio,
            "media.preview_frame",
            json!({"asset_id":still["id"],"stream_index":0,"frame":0}),
            json!({})
        );
        assert_eq!(preview["source_sha256"], cli_preview["source_sha256"]);
        assert!(preview["rgba_base64"] == cli_preview["rgba_base64"]);
    }
    let stdio_project_semantics = project_sdk!(stdio, operator_scope, operator_asset, "stdio");
    assert_eq!(stdio_project_semantics, *cli_project_semantics);
    let report = call!(
        stdio,
        "streams.clean.report",
        json!({"asset_ids":[operator_asset["id"]],"intent":fixture::rules()}),
        json!({})
    );
    assert_eq!(report["resolved_files"], 1);
    assert_eq!(
        report["files"][0]["selected_original_indices"],
        json!([0, 1, 2])
    );
    let mut rules = fixture::rules();
    rules.audio_order = vec![2, 1];
    rules.stream_tag_patches = vec![StreamTagPatch {
        kind: StreamKind::Audio,
        source_indices: vec![2],
        original_languages: vec![],
        language: TagPatch::Keep,
        title: TagPatch::Set {
            value: "SDK stdio first".into(),
        },
    }];
    let output = media.directory.path().join("stdio-remux.mkv");
    let plan = call!(
        stdio,
        "streams.clean",
        json!({"asset_id":operator_asset["id"],"output":output,"intent":rules,"file_times":"require_reviewed"}),
        json!({})
    );
    let accepted = call!(
        stdio,
        "jobs.submit",
        json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        json!({"replay_scope":operator_scope,"idempotency_key":"submit-stdio"})
    );
    let job = cli.completed(accepted["job_id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "succeeded", "{job}");
    assert_eq!(job["file_times"]["policy"], "require_reviewed");
    assert_eq!(job["file_times"]["preserved"], true);
    assert_eq!(job["file_times"]["desired"], job["file_times"]["observed"]);
    let observed = fixture::probe(&media.bin, &output).await;
    assert_eq!(observed["streams"][1]["tags"]["language"], "fas");
    assert_eq!(observed["streams"][1]["tags"]["title"], "SDK stdio first");

    let stdio_artifact_id = format!("job-{}", accepted["job_id"].as_str().unwrap());
    let stdio_manifest = call!(
        stdio,
        "artifacts.manifest",
        json!({"artifact_id":stdio_artifact_id}),
        json!({})
    );
    let resource = stdio
        .read_resource(rmcp::model::ReadResourceRequestParams::new(
            stdio_manifest["manifest_uri"].as_str().unwrap(),
        ))
        .await
        .unwrap();
    assert_artifact_resource(resource, &stdio_manifest);
    assert_eq!(stdio_manifest["sha256"], job["artifact"]["sha256"]);
    assert_eq!(stdio_manifest["suggested_name"], "stdio-remux.mkv");
    let chunk = call!(
        stdio,
        "artifacts.read_chunk",
        json!({"artifact_id":stdio_artifact_id,"expected_sha256":stdio_manifest["sha256"],"offset":"131067","length":31}),
        json!({})
    );
    assert_eq!(
        STANDARD
            .decode(chunk["data_base64"].as_str().unwrap())
            .unwrap(),
        std::fs::read(&output).unwrap()[131067..131098]
    );
    {
        let mut scoped_cli_finish_rules = fixture::rules();
        scoped_cli_finish_rules.audio_order = vec![2, 1];
        scoped_cli_finish_rules.stream_tag_patches = vec![StreamTagPatch {
            kind: StreamKind::Audio,
            source_indices: vec![2],
            original_languages: vec![],
            language: TagPatch::Keep,
            title: TagPatch::Set {
                value: "Scoped CLI finish".into(),
            },
        }];
        let scoped_cli_finish_output = media.directory.path().join("scoped-cli-finish-remux.mkv");
        let scoped_cli_finish_plan = call!(
            stdio,
            "streams.clean",
            json!({"asset_id":operator_asset["id"],"output":scoped_cli_finish_output,"intent":scoped_cli_finish_rules,"file_times":"require_reviewed"}),
            json!({})
        );
        assert_eq!(
            scoped_cli_finish_plan["output_path"],
            json!(scoped_cli_finish_output)
        );
        let scoped_cli_finish_parent: nw_domain::records::NativeObjectIdentity =
            serde_json::from_value(
                scoped_cli_finish_plan["required_rights"]["output_create"]["parent_object"].clone(),
            )
            .unwrap();
        // Keep this fixture below the owner's 30-second destination-claim deadline.
        let scoped_cli_finish_accepted = tokio::time::timeout(Duration::from_secs(20), async {
            let _claim = nw_platform::claims::DestinationClaims::try_acquire(vec![
                nw_platform::claims::Destination::reviewed(
                    &scoped_cli_finish_output,
                    &scoped_cli_finish_parent,
                )
                .unwrap(),
            ])
            .unwrap();
            assert!(!scoped_cli_finish_output.exists());

            // The OS claim excludes publication until after the selected CLI exits.
            let (scoped_cli_finish_accepted, scoped_cli_finish_exit) = cli
                .human(&[
                    "--access-profile",
                    "operator",
                    "jobs",
                    "submit",
                    "--plan",
                    scoped_cli_finish_plan["id"].as_str().unwrap(),
                    "--plan-hash",
                    scoped_cli_finish_plan["hash"].as_str().unwrap(),
                    "--replay-scope",
                    &operator_scope,
                    "--idempotency-key",
                    "submit-scoped-cli-finish",
                    "--request-id",
                    "scoped-cli-finish-request",
                ])
                .await;
            assert_eq!(scoped_cli_finish_exit, 0, "{scoped_cli_finish_accepted}");
            assert_eq!(scoped_cli_finish_accepted["ok"], true);
            assert_eq!(
                scoped_cli_finish_accepted["request_id"],
                "scoped-cli-finish-request"
            );
            assert!(
                scoped_cli_finish_accepted["receipt_id"]
                    .as_str()
                    .is_some_and(|scoped_cli_finish_receipt| !scoped_cli_finish_receipt.is_empty())
            );
            let scoped_cli_finish_job_id = scoped_cli_finish_accepted["result"]["job_id"]
                .as_str()
                .filter(|scoped_cli_finish_id| !scoped_cli_finish_id.is_empty())
                .unwrap();
            let scoped_cli_finish_pending = call!(
                stdio,
                "jobs.inspect",
                json!({"id":scoped_cli_finish_job_id}),
                json!({})
            );
            assert!(
                ["queued", "running", "verifying"]
                    .contains(&scoped_cli_finish_pending["state"].as_str().unwrap()),
                "{scoped_cli_finish_pending}"
            );
            assert!(scoped_cli_finish_pending["artifact"].is_null());
            assert!(!scoped_cli_finish_output.exists());
            scoped_cli_finish_accepted
        })
        .await
        .expect("Scoped CLI submit and inspect exceeded the held destination fixture deadline");
        let scoped_cli_finish_job_id = scoped_cli_finish_accepted["result"]["job_id"]
            .as_str()
            .unwrap();

        let mut scoped_cli_finish_command = cli.command();
        scoped_cli_finish_command.args(["bridge", "--access-profile", "operator"]);
        let scoped_cli_finish_stdio =
            ().serve(TokioChildProcess::new(scoped_cli_finish_command).unwrap())
                .await
                .unwrap();
        let scoped_cli_finish_replay = scoped_cli_finish_stdio
            .call_tool(
                CallToolRequestParams::new("jobs.submit").with_arguments(
                    json!({"params":{"plan_id":scoped_cli_finish_plan["id"],"plan_hash":scoped_cli_finish_plan["hash"]},"context":{"request_id":"scoped-cli-finish-request","replay_scope":operator_scope,"idempotency_key":"submit-scoped-cli-finish"}})
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap();
        let scoped_cli_finish_replay = serde_json::to_value(scoped_cli_finish_replay).unwrap();
        assert_eq!(
            scoped_cli_finish_replay["structuredContent"],
            scoped_cli_finish_accepted
        );
        let scoped_cli_finish_job = cli.completed(scoped_cli_finish_job_id).await;
        assert_eq!(
            scoped_cli_finish_job["state"], "succeeded",
            "{scoped_cli_finish_job}"
        );
        assert_eq!(
            scoped_cli_finish_job["file_times"]["policy"],
            "require_reviewed"
        );
        assert_eq!(scoped_cli_finish_job["file_times"]["preserved"], true);
        assert_eq!(
            scoped_cli_finish_job["file_times"]["desired"],
            scoped_cli_finish_job["file_times"]["observed"]
        );
        let scoped_cli_finish_artifact_id = format!("job-{scoped_cli_finish_job_id}");
        let scoped_cli_finish_manifest = call!(
            scoped_cli_finish_stdio,
            "artifacts.manifest",
            json!({"artifact_id":scoped_cli_finish_artifact_id}),
            json!({})
        );
        assert_eq!(
            scoped_cli_finish_manifest["sha256"],
            scoped_cli_finish_job["artifact"]["sha256"]
        );
        assert_eq!(
            scoped_cli_finish_manifest["suggested_name"],
            "scoped-cli-finish-remux.mkv"
        );
        let scoped_cli_finish_chunk = call!(
            scoped_cli_finish_stdio,
            "artifacts.read_chunk",
            json!({"artifact_id":scoped_cli_finish_artifact_id,"expected_sha256":scoped_cli_finish_manifest["sha256"],"offset":"0","length":29}),
            json!({})
        );
        assert_eq!(
            STANDARD
                .decode(scoped_cli_finish_chunk["data_base64"].as_str().unwrap())
                .unwrap(),
            std::fs::read(&scoped_cli_finish_output).unwrap()[..29]
        );
        let scoped_cli_finish_observed =
            fixture::probe(&media.bin, &scoped_cli_finish_output).await;
        assert_eq!(
            scoped_cli_finish_observed["streams"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            scoped_cli_finish_observed["streams"][1]["tags"]["language"],
            "fas"
        );
        assert_eq!(
            scoped_cli_finish_observed["streams"][1]["tags"]["title"],
            "Scoped CLI finish"
        );
        scoped_cli_finish_stdio.cancel().await.unwrap();
    }
    // Delegation is an explicit object action; it never borrows the creator's authority.
    let delegated_output = media.directory.path().join("delegated-copy.mkv");
    let delegated_plan = cli.query("streams.clean", json!({"asset_id":registered["result"]["id"],"output":delegated_output,"intent":fixture::rules()})).await;
    let equivalent = call!(
        stdio,
        "streams.clean",
        json!({"asset_id":operator_asset["id"],"output":delegated_output,"intent":fixture::rules()}),
        json!({})
    );
    assert_ne!(equivalent["id"], delegated_plan["id"]);
    assert_eq!(equivalent["schema_version"], 2);
    assert_eq!(
        equivalent["hash"], delegated_plan["hash"],
        "Equivalent native-file requirements must not hash creation principal, profile revision, registration ID or review timestamp"
    );
    assert_eq!(
        equivalent["required_rights"],
        delegated_plan["required_rights"]
    );
    let mut delegated_policy = profile.clone();
    delegated_policy["expected_revision"] = json!(1);
    delegated_policy["object_grants"] = json!([
        {"kind":"plan","id":delegated_plan["id"],"actions":["read","submit"]},
        {"kind":"job","id":id,"actions":["read"]}
    ]);
    assert_eq!(
        cli.mutation(
            scope,
            "delegate-plan-and-job",
            "access.profiles.put",
            delegated_policy.clone()
        )
        .await["ok"],
        true
    );
    let inspected = call!(
        stdio,
        "plans.inspect",
        json!({"id":delegated_plan["id"]}),
        json!({})
    );
    assert_eq!(inspected["hash"], delegated_plan["hash"]);
    assert!(
        inspected["argv_template"].is_null(),
        "Scoped views omit private invocation internals"
    );
    let shared_job = call!(stdio, "jobs.inspect", json!({"id":id}), json!({}));
    assert!(shared_job["prepared_stages"].is_null());
    assert!(shared_job["plan"]["ffmpeg"].get("path").is_none());
    assert!(shared_job["plan"]["ffmpeg"]["sha256"].is_string());
    let control = stdio.call_tool(CallToolRequestParams::new("jobs.cancel").with_arguments(json!({"params":{"id":id},"context":{"replay_scope":operator_scope,"idempotency_key":"denied-shared-control"}}).as_object().unwrap().clone())).await.unwrap();
    assert_eq!(
        serde_json::to_value(control).unwrap()["structuredContent"]["error"]["code"],
        "OBJECT_NOT_FOUND"
    );
    let delegated_job = call!(
        stdio,
        "jobs.submit",
        json!({"plan_id":delegated_plan["id"],"plan_hash":delegated_plan["hash"]}),
        json!({"replay_scope":operator_scope,"idempotency_key":"delegated-submit"})
    );
    let copy = cli
        .completed(delegated_job["job_id"].as_str().unwrap())
        .await;
    assert_eq!(copy["state"], "succeeded");
    assert_eq!(copy["plan"]["hash"], equivalent["hash"]);
    cleanup_evidence.assert_and_observe(
        CleanupRoute::OfficialMcpStdioDelegated,
        media,
        &equivalent,
        &copy,
        &delegated_output,
    );
    delegated_policy["expected_revision"] = json!(2);
    delegated_policy["owned_object_access"] = json!(false);
    delegated_policy["object_grants"][0]["actions"] = json!(["read"]);
    assert_eq!(
        cli.mutation(
            scope,
            "withdraw-inherited-and-submit",
            "access.profiles.put",
            delegated_policy
        )
        .await["ok"],
        true
    );
    let visible = call!(stdio, "jobs.list", json!({}), json!({}));
    assert_eq!(
        visible["total_count"], 1,
        "Only the explicit read grant survives withdrawal of inherited creator access"
    );
    assert_eq!(visible["items"][0]["id"], id);
    let replay = stdio
        .call_tool(CallToolRequestParams::new("assets.register").with_arguments(asset_registration))
        .await
        .unwrap();
    let replay = serde_json::to_value(replay).unwrap();
    let replay = &replay["structuredContent"];
    assert_eq!(replay["ok"], false);
    assert_eq!(replay["error"]["code"], "RECEIPT_RESULT_RESTRICTED");
    assert_eq!(replay["receipt_id"], receipt_id);
    let result_digest = hex::encode(Sha256::digest(serde_json::to_vec(&operator_asset).unwrap()));
    assert_eq!(
        replay["result"],
        json!({
            "receipt_id": receipt_id,
            "completion_state": "completed",
            "result_digest": result_digest
        })
    );
    let mut restored = profile.clone();
    restored["expected_revision"] = json!(3);
    assert_eq!(
        cli.mutation(
            scope,
            "restore-operator-for-http",
            "access.profiles.put",
            restored
        )
        .await["ok"],
        true
    );
    stdio.cancel().await.unwrap();

    let mut modern_command = cli.command();
    modern_command.args(["bridge", "--access-profile", "operator"]);
    let modern_stdio = ()
        .serve_with_lifecycle(
            TokioChildProcess::new(modern_command).unwrap(),
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();
    let modern_manifest = modern_stdio
        .read_resource(rmcp::model::ReadResourceRequestParams::new(
            stdio_manifest["manifest_uri"].as_str().unwrap(),
        ))
        .await
        .unwrap();
    assert_artifact_resource(modern_manifest, &stdio_manifest);
    let modern_chunk = call!(
        modern_stdio,
        "artifacts.read_chunk",
        json!({"artifact_id":stdio_artifact_id,"expected_sha256":stdio_manifest["sha256"],"offset":"0","length":29}),
        json!({})
    );
    assert_eq!(
        STANDARD
            .decode(modern_chunk["data_base64"].as_str().unwrap())
            .unwrap(),
        std::fs::read(&output).unwrap()[..29]
    );
    modern_stdio.cancel().await.unwrap();
}
