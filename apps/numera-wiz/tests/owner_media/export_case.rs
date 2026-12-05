//! Review and complete CLI exports, verify transfer integrity and exercise chapter and audio operations.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::execution::{CleanupLimits, DeadlinePolicy};

fn contains_manifest_path(value: &Value, path: &str) -> bool {
    match value {
        Value::String(text) => text.contains(path),
        Value::Array(items) => items.iter().any(|item| contains_manifest_path(item, path)),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key.contains(path) || contains_manifest_path(value, path)),
        _ => false,
    }
}

pub(super) async fn run(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
    source: &RegisteredSource,
    initial: &InitialEvidence,
    cleanup_evidence: &mut CleanupEvidence,
) -> String {
    let RegisteredSource {
        asset, intent_file, ..
    } = source;
    let InitialEvidence {
        chapter_asset,
        chapter_export,
        ..
    } = initial;
    let (report, exit) = cli
        .human(&[
            "streams",
            "report",
            "--asset",
            asset["id"].as_str().unwrap(),
            "--intent-file",
            intent_file.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{report}");
    let report = report["result"].clone();
    assert_eq!(report["resolved_files"], 1);
    assert_eq!(
        report["files"][0]["selected_original_indices"],
        json!([0, 1, 2])
    );
    assert_eq!(report["unique_streams"].as_array().unwrap().len(), 3);
    let output = media.directory.path().join("cli-copy.mkv");
    let limits_file = media.directory.path().join("cli-limits.json");
    let limits = CleanupLimits {
        probe: DeadlinePolicy::Finite { seconds: 150 },
        ..CleanupLimits::default()
    };
    limits.validate().unwrap();
    assert_ne!(limits, CleanupLimits::default());
    std::fs::write(&limits_file, serde_json::to_vec(&limits).unwrap()).unwrap();
    let (plan, exit) = cli
        .human(&[
            "streams",
            "clean",
            "--asset",
            asset["id"].as_str().unwrap(),
            "--out",
            output.to_str().unwrap(),
            "--intent-file",
            intent_file.to_str().unwrap(),
            "--limits-file",
            limits_file.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{plan}");
    let plan = plan["result"].clone();
    let expected_limits = serde_json::to_value(&limits).unwrap();
    assert_eq!(plan["execution_limits"], expected_limits);
    let (inspected, exit) = cli
        .human(&["plans", "inspect", plan["id"].as_str().unwrap()])
        .await;
    assert_eq!(exit, 0, "{inspected}");
    assert_eq!(inspected["result"]["hash"], plan["hash"]);
    assert_eq!(inspected["result"]["execution_limits"], expected_limits);
    let submit = json!({"plan_id":plan["id"],"plan_hash":plan["hash"]});
    let submission_args = [
        "jobs",
        "submit",
        "--plan",
        plan["id"].as_str().unwrap(),
        "--plan-hash",
        plan["hash"].as_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "submit-cli",
    ];
    let (accepted, exit) = cli.human(&submission_args).await;
    assert_eq!(exit, 0, "{accepted}");
    let (repeated, exit) = cli.human(&submission_args).await;
    assert_eq!(exit, 0, "{repeated}");
    assert_eq!(accepted["request_id"], repeated["request_id"]);
    assert_eq!(accepted["result"]["job_id"], repeated["result"]["job_id"]);
    assert_eq!(accepted["ok"], true, "{accepted}");
    let id = accepted["result"]["job_id"].as_str().unwrap();
    let job = cli.completed(id).await;
    assert_eq!(job["state"], "succeeded", "{job}");
    assert_eq!(job["progress"]["stage"], "verify_source_bytes");
    assert_eq!(job["progress"]["completed_bytes"], job["artifact"]["bytes"]);
    assert_eq!(job["progress"]["total_bytes"], job["artifact"]["bytes"]);
    assert_eq!(job["file_times"]["policy"], "preserve_best_effort");
    assert_eq!(job["file_times"]["preserved"], true);
    assert_eq!(job["plan"]["hash"], plan["hash"]);
    cleanup_evidence.assert_and_observe(CleanupRoute::TypedCli, media, &plan, &job, &output);
    let artifact_id = format!("job-{id}");
    let (manifest, exit) = cli
        .human(&["artifacts", "manifest", "--artifact-id", &artifact_id])
        .await;
    assert_eq!(exit, 0, "{manifest}");
    let manifest = manifest["result"].clone();
    assert_eq!(manifest["sha256"], job["artifact"]["sha256"]);
    assert_eq!(manifest["suggested_name"], "cli-copy.mkv");
    let escaped_path = r#"{"nested":[{"local":"C:\\Numera Wiz\\workspace\\clip.mkv"}]}"#;
    let decoded_path: Value = serde_json::from_str(escaped_path).unwrap();
    assert!(contains_manifest_path(
        &decoded_path,
        r"C:\Numera Wiz\workspace"
    ));
    let directory = media.directory.path();
    let canonical_directory = directory.canonicalize().unwrap();
    for path in [directory, canonical_directory.as_path()] {
        assert!(
            !contains_manifest_path(&manifest, path.to_str().unwrap()),
            "Artifact manifest exposed its local workspace"
        );
    }
    let saved_path = media.directory.path().join("client-saved-copy.mkv");
    let (saved, exit) = cli
        .human(&[
            "artifacts",
            "save",
            "--artifact-id",
            &artifact_id,
            "--expected-sha256",
            manifest["sha256"].as_str().unwrap(),
            "--out",
            saved_path.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{saved}");
    assert_eq!(saved["result"]["sha256"], manifest["sha256"]);
    assert_eq!(
        saved["result"]["encoded_byte_count"],
        manifest["encoded_byte_count"]
    );
    let saved_bytes = std::fs::read(&saved_path).unwrap();
    assert_eq!(saved_bytes, std::fs::read(&output).unwrap());
    let sentinel = b"Unrelated existing destination\n";
    assert_ne!(saved_bytes.as_slice(), &sentinel[..]);
    std::fs::write(&saved_path, sentinel).unwrap();
    let (collision, exit) = cli
        .human(&[
            "artifacts",
            "save",
            "--artifact-id",
            &artifact_id,
            "--expected-sha256",
            manifest["sha256"].as_str().unwrap(),
            "--out",
            saved_path.to_str().unwrap(),
        ])
        .await;
    assert_ne!(exit, 0);
    assert_eq!(collision["error"]["code"], "OUTPUT_COLLISION");
    assert_eq!(
        std::fs::read(&saved_path).unwrap().as_slice(),
        &sentinel[..]
    );
    let wrong_path = media.directory.path().join("wrong-client-digest.mkv");
    let (changed, exit) = cli
        .human(&[
            "artifacts",
            "save",
            "--artifact-id",
            &artifact_id,
            "--expected-sha256",
            &"0".repeat(64),
            "--out",
            wrong_path.to_str().unwrap(),
        ])
        .await;
    assert_ne!(exit, 0);
    assert_eq!(changed["error"]["code"], "ARTIFACT_CHANGED");
    assert!(!wrong_path.exists());
    let denied_path = media.directory.path().join("foreign-client-copy.mkv");
    let (denied, exit) = cli
        .human(&[
            "--access-profile",
            "human-setup",
            "artifacts",
            "save",
            "--artifact-id",
            &artifact_id,
            "--expected-sha256",
            manifest["sha256"].as_str().unwrap(),
            "--out",
            denied_path.to_str().unwrap(),
        ])
        .await;
    assert_ne!(exit, 0);
    assert_eq!(denied["error"]["code"], "OBJECT_NOT_FOUND");
    assert!(!denied_path.exists());
    let (chunk, exit) = cli
        .human(&[
            "artifacts",
            "read-chunk",
            "--artifact-id",
            &artifact_id,
            "--expected-sha256",
            manifest["sha256"].as_str().unwrap(),
            "--offset",
            "3",
            "--length",
            "29",
        ])
        .await;
    assert_eq!(exit, 0, "{chunk}");
    let chunk = chunk["result"].clone();
    assert_eq!(
        STANDARD
            .decode(chunk["data_base64"].as_str().unwrap())
            .unwrap(),
        std::fs::read(&output).unwrap()[3..32]
    );
    let replay = cli
        .mutation(scope, "submit-cli", "jobs.submit", submit)
        .await;
    assert_eq!(accepted["receipt_id"], replay["receipt_id"]);
    assert_eq!(accepted["result"]["job_id"], replay["result"]["job_id"]);
    assert_eq!(
        cli.query("jobs.list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    chapter_roundtrip::remove(cli, media, scope, chapter_asset).await;
    chapter_roundtrip::import(cli, media, scope, chapter_export).await;
    chapter_roundtrip::verify_dispositions(cli, media, scope, chapter_asset).await;
    chapter_roundtrip::verify_metadata(cli, media, scope, chapter_asset).await;

    {
        let extraction = media.directory.path().join("extracted-primary-audio.mkv");
        let (reviewed, exit) = cli
            .human(&[
                "streams",
                "extract",
                "--asset",
                asset["id"].as_str().unwrap(),
                "--stream",
                "1",
                "--out",
                extraction.to_str().unwrap(),
            ])
            .await;
        assert_eq!(exit, 0, "{reviewed}");
        let reviewed = &reviewed["result"];
        assert_audio_extraction(reviewed);
        assert!(!extraction.exists());
        let accepted = cli
            .mutation(
                scope,
                "extract-primary-audio",
                "jobs.submit",
                json!({"plan_id":reviewed["id"],"plan_hash":reviewed["hash"]}),
            )
            .await;
        assert_eq!(accepted["ok"], true, "{accepted}");
        let job = cli
            .completed(accepted["result"]["job_id"].as_str().unwrap())
            .await;
        assert_eq!(job["state"], "succeeded", "{job}");
        let output_probe = fixture::probe(&media.bin, &extraction).await;
        let output_tags = nw_engine::parse_probe(output_probe.clone())
            .unwrap()
            .global_tags;
        let encoder = asset["probe"]["global_tags"]["encoder"].as_str().unwrap();
        assert_eq!(
            output_tags.get("encoder").map(String::as_str),
            Some(encoder)
        );
        if encoder == "Lavf" {
            assert!(
                reviewed["argv_template"]
                    .as_array()
                    .unwrap()
                    .windows(2)
                    .any(|args| args[0] == "-fflags" && args[1] == "+bitexact")
            );
        }
        let output_streams = output_probe["streams"].as_array().unwrap();
        assert_eq!(output_streams.len(), 1);
        assert_eq!(output_streams[0]["codec_name"], "pcm_s16le");
        assert_eq!(output_streams[0]["tags"]["language"], "eng");
    }

    {
        let reference = media.directory.path().join("duplicate-audio-tracks.mkv");
        let helper = media.bin.join(if cfg!(windows) {
            "ffmpeg.exe"
        } else {
            "ffmpeg"
        });
        let result = tokio::process::Command::new(helper)
            .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
            .arg(&media.source)
            .args([
                "-map", "0:1", "-map", "0:2", "-map", "0:1", "-c", "copy", "-f", "matroska",
            ])
            .arg(&reference)
            .output()
            .await
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let registered = cli
            .mutation(
                scope,
                "register-decode-comparison",
                "assets.register",
                json!({"path":reference}),
            )
            .await;
        assert_eq!(registered["ok"], true, "{registered}");
        let (comparison, exit) = cli
            .human(&[
                "media",
                "compare-audio",
                "--asset",
                registered["result"]["id"].as_str().unwrap(),
                "--stream",
                "0",
                "--stream",
                "1",
                "--stream",
                "2",
            ])
            .await;
        assert_eq!(exit, 0, "{comparison}");
        let report = &comparison["result"];
        assert_eq!(report["duplicate_groups"], json!([[0, 2]]));
        assert_eq!(
            report["source_sha256"],
            registered["result"]["identity"]["sha256"]
        );
        let tracks = report["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 3);
        for track in tracks {
            let digest = track["decoded_pcm_sha256"].as_str().unwrap();
            assert!(
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
                "Invalid decoded PCM SHA-256: {digest}"
            );
        }
        assert_eq!(
            tracks[0]["decoded_pcm_sha256"],
            tracks[2]["decoded_pcm_sha256"]
        );
        assert_ne!(
            tracks[0]["decoded_pcm_sha256"],
            tracks[1]["decoded_pcm_sha256"]
        );
    }

    id.to_owned()
}
