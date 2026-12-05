//! Prepare the shared owner and both typed CLI and SDK intake snapshots.
use super::*;

pub(super) struct PreparedIntake {
    pub(super) second: PathBuf,
    pub(super) cli: Cli,
    pub(super) scope: String,
    pub(super) intake: PathBuf,
    pub(super) second_relative: &'static str,
    pub(super) owner_folder: Value,
    pub(super) assets: Vec<Value>,
    pub(super) stdio: Peer,
    pub(super) sdk_scope: String,
    pub(super) sdk_assets: Vec<Value>,
    pub(super) sdk_folder: Value,
    pub(super) folder_accepted: Value,
    pub(super) folder_destination: PathBuf,
    pub(super) clean_folder: Value,
    pub(super) folder_input: Value,
    pub(super) sdk_folder_batch: Value,
}

pub(super) async fn run(media: &fixture::Media) -> PreparedIntake {
    let second = media.directory.path().join("second-é.mkv");
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-i",
        media.source.to_str().unwrap(),
        "-map",
        "0:0",
        "-map",
        "0:1",
        "-c",
        "copy",
        "-f",
        "matroska",
        second.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &args,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let cli = Cli {
        data: media.directory.path().join("data"),
        components: media.bin.clone(),
        request_timeout: Duration::from_secs(60),
    };
    let (scope, status) = cli
        .human(&["access", "replay-scope", "create", "--json"])
        .await;
    assert_eq!(status, 0, "{scope}");
    let scope = scope["result"]["replay_scope"].as_str().unwrap().to_owned();
    let intake = media.directory.path().join("intake-folder");
    let second_relative = "nested-é/-first-فارسی.mkv";
    std::fs::create_dir_all(intake.join("nested-é")).unwrap();
    std::fs::create_dir_all(intake.join("excluded")).unwrap();
    std::fs::copy(&media.source, intake.join("-first-فارسی.mkv")).unwrap();
    std::fs::copy(&second, intake.join(second_relative)).unwrap();
    std::fs::write(
        intake.join("broken.mkv"),
        b"Unsupported media remains visible",
    )
    .unwrap();
    std::fs::write(intake.join("notes.txt"), b"Companion byte inventory only").unwrap();
    std::fs::write(intake.join("excluded/hidden.mkv"), b"Must not be probed").unwrap();
    let folder_params = json!({"path":intake,"recursive":true,"exclude_relative":["excluded"],
        "companion_policy":"inventory","probe_timeout":{"mode":"finite","seconds":30}});
    let (folder_reply, status) = cli
        .human(&[
            "assets",
            "register-folder",
            intake.to_str().unwrap(),
            "--recursive",
            "--exclude-relative",
            "excluded",
            "--companion-policy",
            "inventory",
            "--probe-timeout-seconds",
            "30",
            "--replay-scope",
            &scope,
            "--idempotency-key",
            "folder-native",
        ])
        .await;
    assert_eq!(status, 0, "{folder_reply}");
    let owner_folder = folder_reply["result"].clone();
    assert_eq!(owner_folder["complete"], true);
    let folder_entries = owner_folder["entries"].as_array().unwrap();
    assert_eq!(folder_entries.len(), 5);
    assert_eq!(
        folder_entries
            .iter()
            .filter(|entry| entry["outcome"] == "registered")
            .count(),
        2
    );
    assert!(
        folder_entries
            .iter()
            .any(|entry| entry["relative_path"] == "broken.mkv" && entry["error"].is_object())
    );
    assert!(
        folder_entries
            .iter()
            .any(|entry| entry["relative_path"] == "excluded" && entry["outcome"] == "excluded")
    );
    assert!(
        folder_entries
            .iter()
            .any(|entry| entry["relative_path"] == "notes.txt"
                && entry["outcome"] == "companion_inventoried")
    );
    let folder_replay = cli
        .mutation(
            &scope,
            "folder-native",
            "assets.register_folder",
            folder_params.clone(),
        )
        .await;
    assert_eq!(folder_replay["receipt_id"], folder_reply["receipt_id"]);
    assert_eq!(folder_replay["result"], owner_folder);
    let inspected_folder = cli
        .human(&[
            "assets",
            "folder-inspect",
            owner_folder["id"].as_str().unwrap(),
        ])
        .await;
    assert_eq!(inspected_folder.1, 0);
    assert_eq!(inspected_folder.0["result"], owner_folder);
    let mut assets = Vec::new();
    for (ordinal, path) in [&media.source, &second].into_iter().enumerate() {
        let reply = cli
            .mutation(
                &scope,
                &format!("register-{ordinal}"),
                "assets.register",
                json!({"path":path,"probe_timeout":{"mode":"finite","seconds":30}}),
            )
            .await;
        assert_eq!(reply["ok"], true, "{reply}");
        assets.push(reply["result"].clone());
    }
    let (profile, status) = cli
        .human(&[
            "access",
            "profiles",
            "create",
            "--name",
            "batch-operator",
            "--read-root",
            media.directory.path().to_str().unwrap(),
            "--write-root",
            media.directory.path().to_str().unwrap(),
            "--json",
        ])
        .await;
    assert_eq!(status, 0, "{profile}");
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", "batch-operator"]);
    let stdio = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let sdk_scope =
        call!(stdio, "access.replay_scope.create", json!({}), json!({}))["replay_scope"]
            .as_str()
            .unwrap()
            .to_owned();
    let mut sdk_assets = Vec::new();
    for (ordinal, path) in [&media.source, &second].into_iter().enumerate() {
        sdk_assets.push(call!(
            stdio,
            "assets.register",
            json!({"path":path}),
            json!({"replay_scope":sdk_scope,"idempotency_key":format!("register-{ordinal}")})
        ));
    }
    let sdk_folder = call!(
        stdio,
        "assets.register_folder",
        folder_params,
        json!({"replay_scope":sdk_scope,"idempotency_key":"folder-sdk"})
    );
    let sdk_folder_inspected = call!(
        stdio,
        "assets.folder_inspect",
        json!({"id":sdk_folder["id"]}),
        json!({})
    );
    assert_eq!(sdk_folder_inspected, sdk_folder);
    let sdk_folder_entries = sdk_folder["entries"].as_array().unwrap();
    let native_projection = folder_entries
        .iter()
        .map(|entry| {
            json!({
                "path":entry["relative_path"],"kind":entry["kind"],"outcome":entry["outcome"],
                "sha256":entry["identity"]["sha256"],"error_code":entry["error"]["code"]
            })
        })
        .collect::<Vec<_>>();
    let sdk_projection = sdk_folder_entries
        .iter()
        .map(|entry| {
            json!({
                "path":entry["relative_path"],"kind":entry["kind"],"outcome":entry["outcome"],
                "sha256":entry["identity"]["sha256"],"error_code":entry["error"]["code"]
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(native_projection, sdk_projection);
    assert!(
        sdk_folder_entries
            .iter()
            .filter(|entry| entry["error"].is_object())
            .all(|entry| entry["error"]["message"].is_null())
    );
    let first_folder_asset = sdk_folder_entries
        .iter()
        .find(|entry| entry["relative_path"] == "-first-فارسی.mkv")
        .unwrap();
    let folder_output = media.directory.path().join("folder-copy.mkv");
    let folder_plan = call!(
        stdio,
        "streams.clean",
        json!({"asset_id":first_folder_asset["asset_id"],
        "output":folder_output,"intent":fixture::rules()}),
        json!({})
    );
    assert_eq!(folder_plan["resolution"]["action"], "copy_unchanged");
    let folder_accepted = call!(
        stdio,
        "jobs.submit",
        json!({"plan_id":folder_plan["id"],"plan_hash":folder_plan["hash"]}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"folder-copy-job"})
    );
    let (folder_completed, status) = cli
        .human(&[
            "jobs",
            "wait",
            folder_accepted["job_id"].as_str().unwrap(),
            "--timeout-seconds",
            "30",
        ])
        .await;
    assert_eq!(status, 0, "{folder_completed}");
    assert_eq!(folder_completed["result"]["state"], "succeeded");
    assert_eq!(
        std::fs::read(&folder_output).unwrap(),
        std::fs::read(&media.source).unwrap()
    );
    let folder_destination = media.directory.path().join("folder-batch-output");
    std::fs::create_dir(&folder_destination).unwrap();
    let rejected_intake = sdk!(
        stdio,
        "streams.clean.folder_batch_plan",
        folder_batch_input(&sdk_folder, &folder_destination),
        json!({})
    );
    assert_eq!(rejected_intake["error"]["code"], "FOLDER_INTAKE_FAILED");
    let partial_destination = media.directory.path().join("folder-continue-output");
    std::fs::create_dir(&partial_destination).unwrap();
    let mut partial_intake = folder_batch_input(&sdk_folder, &partial_destination);
    partial_intake["failure_policy"] = json!("continue_with_rejected");
    let partial_intake = call!(
        stdio,
        "streams.clean.folder_batch_plan",
        partial_intake,
        json!({})
    );
    assert_eq!(partial_intake["plan"]["items"].as_array().unwrap().len(), 2);
    assert!(
        partial_intake["excluded"].as_array().unwrap().iter().any(|entry| {
            entry["outcome"] == "probe_failed"
                && sdk_folder["entries"][entry["index"].as_u64().unwrap() as usize]["relative_path"]
                    == "broken.mkv"
        })
    );
    assert_eq!(std::fs::read_dir(&partial_destination).unwrap().count(), 0);
    let intake_ledger = &partial_intake["plan"]["folder_intake"];
    assert_eq!(intake_ledger["snapshot_id"], sdk_folder["id"]);
    assert_eq!(intake_ledger["snapshot_hash"], sdk_folder["hash"]);
    assert_eq!(intake_ledger["failures"].as_array().unwrap().len(), 1);
    let failure = &intake_ledger["failures"][0];
    let failed_row = &sdk_folder_entries[failure["index"].as_u64().unwrap() as usize];
    assert_eq!(failed_row["relative_path"], "broken.mkv");
    assert_eq!(failure["outcome"], failed_row["outcome"]);
    assert_eq!(failure["error_code"], failed_row["error"]["code"]);
    assert!(failure.get("output_path").is_none());
    let retained_partial = call!(
        stdio,
        "batches.plan_inspect",
        json!({"id":partial_intake["plan"]["id"]}),
        json!({})
    );
    assert_eq!(retained_partial["folder_intake"], *intake_ledger);

    let partial_submit =
        json!({"plan_id":partial_intake["plan"]["id"],"plan_hash":partial_intake["plan"]["hash"]});
    let replay_context =
        json!({"replay_scope":sdk_scope,"idempotency_key":"continue-with-failed-intake"});
    let partial_accepted = sdk!(
        stdio,
        "batches.submit",
        partial_submit.clone(),
        replay_context.clone()
    );
    assert_eq!(partial_accepted["ok"], true, "{partial_accepted}");
    let partial_replay = sdk!(stdio, "batches.submit", partial_submit, replay_context);
    assert_eq!(partial_replay["receipt_id"], partial_accepted["receipt_id"]);
    assert_eq!(partial_replay["result"], partial_accepted["result"]);
    let partial_batch_id = partial_accepted["result"]["batch_id"].as_str().unwrap();
    let partial_finished = finished!(stdio, partial_batch_id);
    assert_eq!(partial_finished["total"], 3);
    assert_eq!(partial_finished["finished"], 3);
    assert_eq!(partial_finished["succeeded"], 2);
    assert_eq!(partial_finished["failed"], 1);
    assert_eq!(partial_finished["outcome"], "partial_failure");
    assert_eq!(partial_finished["folder_intake"], *intake_ledger);
    assert_eq!(partial_finished["successful_video_size_delta_bytes"], "0");
    let partial_items = partial_finished["items"].as_array().unwrap();
    assert_eq!(partial_items.len(), 2);
    let mut reviewed_names: std::collections::BTreeSet<_> = partial_items
        .iter()
        .map(|item| item["output_name"].as_str().unwrap())
        .collect();
    let mut saved_bytes = Vec::new();
    for entry in std::fs::read_dir(&partial_destination).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let name = entry.file_name().into_string().unwrap();
        if reviewed_names.remove(name.as_str()) {
            assert!(kind.is_file(), "Published output must be a regular file");
            saved_bytes.push(std::fs::read(entry.path()).unwrap());
        } else {
            assert!(
                kind.is_dir()
                    && name
                        .strip_prefix(".numera-job-")
                        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()),
                "Unexpected partial destination entry {name}"
            );
        }
    }
    assert!(
        reviewed_names.is_empty(),
        "Reviewed outputs were not published"
    );
    saved_bytes.sort_unstable();
    let mut original_bytes = [
        std::fs::read(&media.source).unwrap(),
        std::fs::read(&second).unwrap(),
    ];
    original_bytes.sort_unstable();
    assert_eq!(saved_bytes.as_slice(), original_bytes.as_slice());
    let (observed_partial, status) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "batches",
            "wait",
            partial_batch_id,
        ])
        .await;
    assert_ne!(status, 0);
    assert_eq!(observed_partial["error"]["code"], "PARTIAL_BATCH_FAILURE");
    assert_eq!(observed_partial["result"], partial_finished);

    let foreign_intake = sdk!(
        stdio,
        "streams.clean.folder_batch_plan",
        folder_batch_input(&owner_folder, &folder_destination),
        json!({})
    );
    assert_eq!(foreign_intake["error"]["code"], "OBJECT_NOT_FOUND");
    let clean_folder = call!(
        stdio,
        "assets.register_folder",
        json!({"path":intake,"recursive":true,"exclude_relative":["broken.mkv","excluded"],
            "companion_policy":"inventory","probe_timeout":{"mode":"finite","seconds":30}}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"folder-batch-snapshot"})
    );
    let missing_output = folder_destination.join("missing");
    let source_child = intake.join("excluded");
    let ungranted_output = tempfile::tempdir().unwrap();
    for (path, expected) in [
        (intake.as_path(), "SOURCE_OUTPUT_ALIAS"),
        (source_child.as_path(), "SOURCE_OUTPUT_ALIAS"),
        (media.directory.path(), "SOURCE_OUTPUT_ALIAS"),
        (missing_output.as_path(), "PATH_DENIED"),
        (ungranted_output.path(), "PATH_DENIED"),
    ] {
        let result = sdk!(
            stdio,
            "streams.clean.folder_batch_plan",
            folder_batch_input(&clean_folder, path),
            json!({})
        );
        assert_eq!(result["error"]["code"], expected, "{result}");
    }
    assert!(!missing_output.exists());
    let mut bad_digest = folder_batch_input(&clean_folder, &folder_destination);
    bad_digest["snapshot_hash"] = "00".repeat(32).into();
    let mismatch = sdk!(
        stdio,
        "streams.clean.folder_batch_plan",
        bad_digest,
        json!({})
    );
    assert_eq!(mismatch["error"]["code"], "FOLDER_SNAPSHOT_MISMATCH");
    let companions = media.directory.path().join("companions");
    std::fs::create_dir(&companions).unwrap();
    for count in [1, 33] {
        for number in 0..count {
            std::fs::write(companions.join(format!("{number}.txt")), b"inventory").unwrap();
        }
        let snapshot = call!(
            stdio,
            "assets.register_folder",
            json!({"path":companions,"recursive":false,"exclude_relative":[],
                "companion_policy":"exclude"}),
            json!({"replay_scope":sdk_scope,"idempotency_key":format!("folder-bound-{count}")})
        );
        let response = sdk!(
            stdio,
            "streams.clean.folder_batch_plan",
            folder_batch_input(&snapshot, &folder_destination),
            json!({})
        );
        let expected = if count == 1 {
            "FOLDER_EMPTY"
        } else {
            "FOLDER_INTAKE_INCOMPLETE"
        };
        assert_eq!(response["error"]["code"], expected, "{response}");
    }
    let folder_input = folder_batch_input(&clean_folder, &folder_destination);
    let folder_document = media.directory.path().join("folder-batch.json");
    std::fs::write(&folder_document, serde_json::to_vec(&folder_input).unwrap()).unwrap();
    let (folder_cli, status) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "batches",
            "plan-folder",
            "--file",
            folder_document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{folder_cli}");
    let sdk_folder_batch = call!(
        stdio,
        "streams.clean.folder_batch_plan",
        folder_input.clone(),
        json!({})
    );
    assert_eq!(
        folder_cli["result"]["plan"]["hash"],
        sdk_folder_batch["plan"]["hash"]
    );
    assert_eq!(sdk_folder_batch["snapshot_id"], clean_folder["id"]);
    assert_eq!(sdk_folder_batch["snapshot_hash"], clean_folder["hash"]);
    let exclusions = sdk_folder_batch["excluded"].as_array().unwrap();
    assert_eq!(exclusions.len(), 3);
    assert!(exclusions.iter().any(|entry| {
        let index = entry["index"].as_u64().unwrap() as usize;
        clean_folder["entries"][index]["relative_path"] == "notes.txt"
            && entry["outcome"] == "companion_inventoried"
    }));
    let folder_items = sdk_folder_batch["plan"]["items"].as_array().unwrap();
    assert_eq!(folder_items.len(), 2);
    assert_ne!(
        folder_items[0]["output_name"],
        folder_items[1]["output_name"]
    );
    for item in folder_items {
        assert_eq!(item["action"], "copy_unchanged");
        let name = item["output_name"].as_str().unwrap();
        assert!(name.is_ascii() && name.len() <= 96 && name.ends_with(".mkv"));
        assert!(!name.contains(['/', '\\']));
    }
    assert_eq!(std::fs::read_dir(&folder_destination).unwrap().count(), 0);
    let retained_folder_batch = call!(
        stdio,
        "batches.plan_inspect",
        json!({"id":sdk_folder_batch["plan"]["id"]}),
        json!({})
    );
    assert_eq!(retained_folder_batch, sdk_folder_batch["plan"]);
    PreparedIntake {
        second,
        cli,
        scope,
        intake,
        second_relative,
        owner_folder,
        assets,
        stdio,
        sdk_scope,
        sdk_assets,
        sdk_folder,
        folder_accepted,
        folder_destination,
        clean_folder,
        folder_input,
        sdk_folder_batch,
    }
}
