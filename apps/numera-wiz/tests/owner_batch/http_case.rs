//! Verify Streamable HTTP parity and retained folder publication.
use super::*;

use super::{explicit_case::ExplicitEvidence, intake_case::PreparedIntake};

pub(super) struct HttpEvidence {
    pub(super) http: Peer,
    pub(super) server: tokio::process::Child,
    pub(super) http_scope: String,
    pub(super) http_result: Value,
    pub(super) folder_group: Value,
    pub(super) tree_group: Value,
    pub(super) folder_extract_batch: Value,
}

pub(super) async fn run(
    media: &fixture::Media,
    evidence: &Path,
    intake_case: &PreparedIntake,
    explicit: &ExplicitEvidence,
) -> HttpEvidence {
    let PreparedIntake {
        second,
        cli,
        intake,
        second_relative,
        stdio,
        sdk_assets,
        sdk_folder,
        folder_destination,
        clean_folder,
        folder_input,
        sdk_folder_batch,
        ..
    } = intake_case;
    let ExplicitEvidence {
        intent,
        completed,
        sdk_extraction_input,
        sdk_extraction,
        ..
    } = explicit;

    let second_relative = *second_relative;
    let folder_items = sdk_folder_batch["plan"]["items"].as_array().unwrap();
    let bind = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = bind.local_addr().unwrap().port();
    drop(bind);
    let token_file = media.directory.path().join("auth/batch-http-token");
    let server_log = evidence.join("batch-http-controller-stderr.log");
    let mut server = cli
        .command()
        .args([
            "serve",
            "--port",
            &port.to_string(),
            "--access-profile",
            "batch-operator",
            "--token-file",
        ])
        .arg(&token_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&server_log).unwrap())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let startup = std::time::Instant::now();
    while !token_file.exists() {
        assert!(
            server.try_wait().unwrap().is_none(),
            "HTTP owner exited before credential export"
        );
        assert!(
            startup.elapsed() < Duration::from_secs(60),
            "HTTP owner startup exceeded bound"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let token =
        String::from_utf8(nw_platform::security::read_private(&token_file, 256).unwrap()).unwrap();
    let transport = StreamableHttpClientTransport::with_client(
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
            .auth_header(&token),
    );
    let http = ().serve(transport).await.unwrap();
    let http_scope =
        call!(http, "access.replay_scope.create", json!({}), json!({}))["replay_scope"]
            .as_str()
            .unwrap()
            .to_owned();
    let http_outputs = [
        media.directory.path().join("http-remux.mkv"),
        media.directory.path().join("http-copy.mkv"),
    ];
    let http_plan = call!(
        http,
        "streams.clean.batch_plan",
        input(sdk_assets, &http_outputs, intent, "reject_all"),
        json!({})
    );
    let http_batch = call!(
        http,
        "batches.submit",
        json!({"plan_id":http_plan["id"],"plan_hash":http_plan["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"http-batch"})
    );
    let http_result = finished!(http, http_batch["batch_id"]);
    assert_eq!(http_result["succeeded"], 2);
    assert_eq!(http_result["media"], completed["result"]["media"]);
    assert_eq!(http_result["companions"], completed["result"]["companions"]);
    assert_eq!(
        std::fs::read(second).unwrap(),
        std::fs::read(&http_outputs[1]).unwrap()
    );
    let http_extraction = call!(
        http,
        "streams.extract.batch_plan",
        sdk_extraction_input,
        json!({})
    );
    assert_eq!(http_extraction["hash"], sdk_extraction["hash"]);
    // The retained snapshot stays authoritative when the live directory gains another file.
    std::fs::copy(&media.source, intake.join("new-after-snapshot.mkv")).unwrap();
    let http_folder_batch = call!(
        http,
        "streams.clean.folder_batch_plan",
        folder_input.clone(),
        json!({})
    );
    assert_eq!(
        http_folder_batch["plan"]["hash"],
        sdk_folder_batch["plan"]["hash"]
    );
    assert_eq!(http_folder_batch["excluded"], sdk_folder_batch["excluded"]);
    let folder_group = call!(
        http,
        "batches.submit",
        json!({"plan_id":http_folder_batch["plan"]["id"],"plan_hash":http_folder_batch["plan"]["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"folder-batch"})
    );
    let folder_group_result = finished!(http, folder_group["batch_id"]);
    assert_eq!(folder_group_result["succeeded"], 2);
    for (item, source) in folder_items.iter().zip([&media.source, second]) {
        let output = folder_destination.join(item["output_name"].as_str().unwrap());
        assert_eq!(
            std::fs::read(output).unwrap(),
            std::fs::read(source).unwrap()
        );
    }
    let tree_root = media.directory.path().join("preserved-folder-output");
    let tree_child = tree_root.join("nested-é");
    std::fs::create_dir(&tree_root).unwrap();
    let mut tree_input = folder_batch_input(clean_folder, &tree_root);
    tree_input["output_layout"] = json!("preserve_tree");
    tree_input["copy_companions"] = json!(true);
    let missing_child = sdk!(
        stdio,
        "streams.clean.folder_batch_plan",
        tree_input.clone(),
        json!({})
    );
    assert_eq!(
        missing_child["error"]["code"],
        "OUTPUT_DIRECTORY_UNAVAILABLE"
    );
    assert!(!tree_child.exists());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(intake.join("nested-é"), &tree_child).unwrap();
        let symlink = sdk!(
            stdio,
            "streams.clean.folder_batch_plan",
            tree_input.clone(),
            json!({})
        );
        assert_eq!(symlink["error"]["code"], "OUTPUT_DIRECTORY_UNAVAILABLE");
        std::fs::remove_file(&tree_child).unwrap();
    }
    std::fs::create_dir(&tree_child).unwrap();
    let collision = tree_root.join("-first-فارسی.mkv");
    std::fs::write(&collision, b"existing destination").unwrap();
    let companion_collision = tree_root.join("notes.txt");
    std::fs::write(&companion_collision, b"existing companion destination").unwrap();
    let document = media.directory.path().join("preserved-folder-output.json");
    std::fs::write(&document, serde_json::to_vec(&tree_input).unwrap()).unwrap();
    let (tree_cli, status) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "batches",
            "plan-folder",
            "--file",
            document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{tree_cli}");
    let tree_plan = call!(
        http,
        "streams.clean.folder_batch_plan",
        tree_input.clone(),
        json!({})
    );
    let tree_stdio = call!(
        stdio,
        "streams.clean.folder_batch_plan",
        tree_input,
        json!({})
    );
    let tree_plan = &tree_plan["plan"];
    assert_eq!(tree_cli["result"]["plan"]["hash"], tree_plan["hash"]);
    assert_eq!(tree_stdio["plan"]["hash"], tree_plan["hash"]);
    let tree_paths = [
        tree_root.join("-first-فارسی (2).mkv"),
        tree_root.join(second_relative),
    ];
    let tree_items = tree_plan["items"].as_array().unwrap();
    assert_eq!(tree_items.len(), 3);
    for (item, path) in tree_items.iter().zip(&tree_paths) {
        assert_eq!(item["output_path"], json!(path));
        assert!(item["companion"].is_null());
        assert!(!path.exists());
    }
    let notes = tree_root.join("notes (2).txt");
    assert_eq!(tree_items[2]["output_path"], json!(notes));
    assert_eq!(
        tree_items[2]["companion"]["snapshot_id"],
        clean_folder["id"]
    );
    let source_notes = intake.join("notes.txt");
    let original_notes = std::fs::read(&source_notes).unwrap();
    std::fs::write(&source_notes, b"changed since retained intake").unwrap();
    let changed = sdk!(
        http,
        "batches.submit",
        json!({"plan_id":tree_plan["id"],"plan_hash":tree_plan["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"changed-companion"})
    );
    assert_eq!(changed["error"]["code"], "SOURCE_CHANGED");
    assert!(!notes.exists());
    assert!(tree_paths.iter().all(|path| !path.exists()));
    std::fs::write(source_notes, &original_notes).unwrap();
    let tree_group = call!(
        http,
        "batches.submit",
        json!({"plan_id":tree_plan["id"],"plan_hash":tree_plan["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"preserved-folder-batch"})
    );
    let tree_result = finished!(http, tree_group["batch_id"]);
    assert_eq!(tree_result["succeeded"], 3);
    assert_eq!(tree_result["media"]["remuxed"], 0);
    assert_eq!(tree_result["media"]["copied_unchanged"], 2);
    assert_eq!(tree_result["companions"]["total"], 1);
    assert_eq!(tree_result["companions"]["copied"], 1);
    assert_eq!(
        tree_result["companions"]["successful_input_bytes"],
        original_notes.len().to_string()
    );
    assert_eq!(
        tree_result["companions"]["successful_output_bytes"],
        original_notes.len().to_string()
    );
    assert_eq!(tree_result["successful_video_size_delta_bytes"], "0");
    assert_eq!(
        tree_result["items"][2]["companion"],
        tree_items[2]["companion"]
    );
    let videos = [&media.source, second];
    let video_bytes: u64 = videos
        .iter()
        .map(|path| std::fs::metadata(path).unwrap().len())
        .sum();
    assert_eq!(
        tree_result["successful_video_input_bytes"],
        video_bytes.to_string()
    );
    assert_eq!(
        tree_result["successful_video_output_bytes"],
        video_bytes.to_string()
    );
    for (path, source) in tree_paths.iter().zip(videos) {
        assert_eq!(std::fs::read(path).unwrap(), std::fs::read(source).unwrap());
    }
    assert_eq!(std::fs::read(collision).unwrap(), b"existing destination");
    assert_eq!(std::fs::read(notes).unwrap(), original_notes);
    assert_eq!(
        std::fs::read(companion_collision).unwrap(),
        b"existing companion destination"
    );
    let extraction_root = media.directory.path().join("retained-folder-extraction");
    std::fs::create_dir(&extraction_root).unwrap();
    let folder_extraction = json!({
        "snapshot_id":sdk_folder["id"],"snapshot_hash":sdk_folder["hash"],
        "output_root":extraction_root,"selector":{"kind":"audio","ordinal":2},
        "failure_policy":"continue_with_rejected"
    });
    let mut reject_intake = folder_extraction.clone();
    reject_intake["failure_policy"] = json!("reject_all");
    assert_eq!(
        sdk!(
            stdio,
            "streams.extract.folder_batch_plan",
            reject_intake,
            json!({})
        )["error"]["code"],
        "FOLDER_INTAKE_FAILED"
    );
    let extraction_document = media
        .directory
        .path()
        .join("retained-folder-extraction.json");
    std::fs::write(
        &extraction_document,
        serde_json::to_vec(&folder_extraction).unwrap(),
    )
    .unwrap();
    let (typed_folder_extraction, status) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "streams",
            "extract-folder",
            "--file",
            extraction_document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{typed_folder_extraction}");
    let folder_extraction_stdio = call!(
        stdio,
        "streams.extract.folder_batch_plan",
        folder_extraction.clone(),
        json!({})
    );
    let folder_extraction_http = call!(
        http,
        "streams.extract.folder_batch_plan",
        folder_extraction,
        json!({})
    );
    let folder_extract_plan = &folder_extraction_http["plan"];
    assert_eq!(
        folder_extract_plan["hash"],
        folder_extraction_stdio["plan"]["hash"]
    );
    assert_eq!(
        folder_extract_plan["hash"],
        typed_folder_extraction["result"]["plan"]["hash"]
    );
    assert_eq!(folder_extract_plan["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        folder_extract_plan["items"][0]["extraction"]["source_index"],
        2
    );
    assert_eq!(
        folder_extract_plan["items"][1]["error"]["code"],
        "STREAM_NOT_FOUND"
    );
    assert!(
        folder_extraction_http["excluded"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["outcome"] == "probe_failed")
    );
    assert_eq!(std::fs::read_dir(&extraction_root).unwrap().count(), 0);
    let folder_extract_batch = call!(
        http,
        "batches.submit",
        json!({"plan_id":folder_extract_plan["id"],"plan_hash":folder_extract_plan["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"retained-folder-extract"})
    );
    let extraction_result = finished!(http, folder_extract_batch["batch_id"]);
    assert_eq!(extraction_result["succeeded"], 1);
    assert_eq!(extraction_result["failed"], 1);
    let extracted = extraction_root.join(
        folder_extract_plan["items"][0]["output_name"]
            .as_str()
            .unwrap(),
    );
    let mut expected_audio = packets(&media.bin, &media.source).await[&2].clone();
    for packet in &mut expected_audio {
        packet["stream_index"] = json!(0);
    }
    assert_eq!(packets(&media.bin, &extracted).await[&0], expected_audio);
    let destination_entries = || {
        std::fs::read_dir(folder_destination)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let kind = entry.file_type().unwrap();
                (entry.file_name().into_string().unwrap(), kind)
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let published = destination_entries();
    let output_names: std::collections::BTreeSet<_> = folder_items
        .iter()
        .map(|item| item["output_name"].as_str().unwrap())
        .collect();
    assert_eq!(published.len(), output_names.len() * 2);
    for (name, kind) in &published {
        if output_names.contains(name.as_str()) {
            assert!(kind.is_file(), "Published output must be a regular file");
        } else {
            assert!(kind.is_dir());
            assert!(
                name.strip_prefix(".numera-job-")
                    .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()),
                "Unexpected output-directory entry {name}"
            );
        }
    }
    let destination_collision = call!(
        http,
        "streams.clean.folder_batch_plan",
        folder_input,
        json!({})
    );
    assert!(
        destination_collision["plan"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["error"]["code"] == "OUTPUT_COLLISION" && item["plan"].is_null())
    );
    assert_eq!(destination_entries(), published);
    HttpEvidence {
        http,
        server,
        http_scope,
        http_result,
        folder_group,
        tree_group,
        folder_extract_batch,
    }
}
