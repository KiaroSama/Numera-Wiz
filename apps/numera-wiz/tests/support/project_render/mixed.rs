//! Verify mixed timeline acknowledgement, recovery and submission.
use super::{Cli, FiniteTimeline, Value, json};

#[path = "mixed_gain.rs"]
mod gain;

async fn enable_mixed(cli: &Cli, scope: &str, key: &str) -> String {
    let (reviewed, code) = cli
        .human(&["maintenance", "media-v2", "promotion-plan"])
        .await;
    assert_eq!(code, 0, "{}", reviewed["error"]);
    let reviewed = &reviewed["result"];
    assert_eq!(reviewed["kind"], "generation_promotion_v2");
    assert!(
        reviewed["source"]["guard_revision"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            > 0
    );
    let review_file = cli.data.join("mixed-enablement-review.json");
    std::fs::write(&review_file, serde_json::to_vec(reviewed).unwrap()).unwrap();
    let accept = [
        "maintenance",
        "media-v2",
        "accept",
        "--plan-file",
        review_file.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        key,
        "--request-id",
        key,
    ];
    let (accepted, code) = cli.human(&accept).await;
    assert_eq!(code, 0, "{}", accepted["error"]);
    assert_eq!(accepted["result"]["enablement_id"], reviewed["id"]);
    assert!(accepted["receipt_id"].is_string());
    let (replayed, code) = cli.human(&accept).await;
    assert_eq!(code, 0, "{}", replayed["error"]);
    assert_eq!(replayed["receipt_id"], accepted["receipt_id"]);
    reviewed["id"].as_str().unwrap().to_owned()
}

async fn restore_unadopted_mixed(cli: &Cli, scope: &str, enablement: &str) {
    let (reviewed, code) = cli
        .human(&["maintenance", "media-v2", "restore", "plan", enablement])
        .await;
    assert_eq!(code, 0, "{}", reviewed["error"]);
    let review = &reviewed["result"];
    assert_eq!(review["kind"], "generation_promotion_restoration_v2");
    let file = cli.data.join("mixed-restoration-review.json");
    std::fs::write(&file, serde_json::to_vec(review).unwrap()).unwrap();
    let accept = [
        "maintenance",
        "media-v2",
        "restore",
        "accept",
        "--plan-file",
        file.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "mixed-restore-owner",
        "--request-id",
        "mixed-restore-owner",
    ];
    let (accepted, code) = cli.human(&accept).await;
    assert_eq!(code, 0, "{}", accepted["error"]);
    assert_eq!(accepted["result"]["restoration_id"], review["id"]);
    let id = review["id"].as_str().unwrap();
    let (inspected, code) = cli
        .human(&["maintenance", "media-v2", "restore", "inspect", id])
        .await;
    assert_eq!(code, 0, "{}", inspected["error"]);
    assert_eq!(inspected["result"]["status"], "armed");
    assert_eq!(inspected["result"]["plan"], *review);
    let (replayed, code) = cli.human(&accept).await;
    assert_eq!(code, 0, "{}", replayed["error"]);
    assert_eq!(replayed["receipt_id"], accepted["receipt_id"]);
}

pub(super) async fn accepted_mixed_timeline(
    cli: &Cli,
    project: &str,
    sequence: &str,
    finite: &FiniteTimeline,
) {
    use nw_domain::media::MediaPlanV2;
    use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};

    let settings = [
        "timeline",
        "render",
        "--mixed",
        "--project",
        project,
        "--revision",
        "4",
        "--sequence",
        sequence,
        "--end",
        "2",
    ];
    let (before, code) = cli.human(&settings).await;
    assert_ne!(code, 0);
    assert_eq!(before["error"]["code"], "STORE_VERSION_UNSUPPORTED");

    let (issued, code) = cli
        .human(&["access", "replay-scope", "create", "--json"])
        .await;
    assert_eq!(code, 0);
    let scope = issued["result"]["replay_scope"].as_str().unwrap();
    let first = enable_mixed(cli, scope, "mixed-enablement-owner").await;
    restore_unadopted_mixed(cli, scope, &first).await;
    let (restored, code) = cli.human(&settings).await;
    assert_ne!(code, 0);
    assert_eq!(restored["error"]["code"], "STORE_VERSION_UNSUPPORTED");
    let finite_job = submit_media_after_restoration(cli, scope, finite).await;
    let second = enable_mixed(cli, scope, "mixed-enablement-successor").await;
    assert_ne!(second, first);
    let preserved = cli
        .query("jobs.inspect", json!({"id":finite_job["id"]}))
        .await;
    assert_eq!(preserved, finite_job);

    let (review, code) = cli.human(&settings).await;
    assert_eq!(code, 0, "{}", review["error"]);
    let mixed: MediaPlanV2 = serde_json::from_value(review["result"].clone()).unwrap();
    mixed.validate_hash().unwrap();
    assert_eq!(mixed.payload.sources.len(), 2);
    let mut bridge = cli.command();
    bridge.args(["bridge", "--native-owner"]);
    let sdk = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let response = sdk.call_tool(CallToolRequestParams::new("timeline.render_mixed").with_arguments(
        rmcp::object!({"params":{"contract_kind":"media_v2","sequence_id":sequence,"revision":"4",
            "range":{"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}},
            "output":{"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le","destination":{"kind":"download"}}},
            "context":{"project":{"id":project}}}),
    )).await.unwrap();
    let response = serde_json::to_value(response).unwrap();
    let body = &response["structuredContent"];
    assert_eq!(body["ok"], true, "{}", body["error"]);
    assert_eq!(body["result"]["hash"], mixed.hash);
    assert_eq!(body["result"]["payload"], review["result"]["payload"]);
    sdk.cancel().await.unwrap();

    let raw = format!("\n{}\n", serde_json::to_string_pretty(&mixed).unwrap());
    let review_file = cli.data.join("mixed-render-review.json");
    std::fs::write(&review_file, &raw).unwrap();
    let submit = [
        "jobs",
        "submit-media",
        "--plan-file",
        review_file.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "mixed-owner-job",
        "--request-id",
        "mixed-owner-job",
    ];
    let (accepted, code) = cli.human(&submit).await;
    assert_eq!(code, 0, "{}", accepted["error"]);
    let id = accepted["result"]["job_id"].as_str().unwrap();
    let (waited, code) = cli
        .human(&["jobs", "wait", id, "--timeout-seconds", "30"])
        .await;
    assert_eq!(code, 0, "{}", waited["error"]);
    let job = &waited["result"];
    assert_eq!(job["id"], id);
    assert_eq!(job["state"], "succeeded", "{}", job["error"]);
    assert_eq!(job["envelope_version"], 2);
    assert_eq!(job["payload_kind"], "media_job_v2");
    assert_eq!(
        job["payload_sha256"],
        nw_domain::projects::hash(raw.as_bytes())
    );
    let artifact = format!("media-{id}-output");
    let manifest = cli
        .query("artifacts.manifest", json!({"artifact_id":artifact}))
        .await;
    let actual = nw_platform::files::identity(
        &cli.data.join("exports").join(format!("media-{id}.mkv")),
        &tokio_util::sync::CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(manifest["sha256"], actual.sha256);
    assert_eq!(manifest["encoded_byte_count"], actual.bytes);
    let (replayed, code) = cli.human(&submit).await;
    assert_eq!(code, 0, "{}", replayed["error"]);
    assert_eq!(replayed["receipt_id"], accepted["receipt_id"]);
    assert_eq!(replayed["result"]["job_id"], id);
    let (refused, code) = cli
        .human(&["maintenance", "media-v2", "restore", "plan", &second])
        .await;
    assert_ne!(code, 0);
    assert_eq!(refused["error"]["code"], "RESTORATION_REFUSED");

    gain::verify_mixed_cli_pcm(cli, scope).await;
}

async fn submit_media_after_restoration(cli: &Cli, scope: &str, finite: &FiniteTimeline) -> Value {
    let (review, code) = cli
        .human(&[
            "timeline",
            "render",
            "--project",
            &finite.project,
            "--revision",
            "4",
            "--sequence",
            &finite.sequence,
            "--end",
            "5/2",
        ])
        .await;
    assert_eq!(code, 0, "{}", review["error"]);
    assert_eq!(review["result"]["payload_kind"], "media_v1");
    let file = cli.data.join("finite-media-after-mixed-restoration.json");
    let raw = serde_json::to_vec(&review["result"]).unwrap();
    std::fs::write(&file, &raw).unwrap();
    let submit = [
        "jobs",
        "submit-media",
        "--plan-file",
        file.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "media-v1-after-mixed-restore",
        "--request-id",
        "media-v1-after-mixed-restore",
    ];
    let (accepted, code) = cli.human(&submit).await;
    assert_eq!(code, 0, "{}", accepted["error"]);
    let id = accepted["result"]["job_id"].as_str().unwrap();
    let job = cli.completed(id).await;
    assert_eq!(job["state"], "succeeded", "{}", job["error"]);
    assert_eq!(job["payload_kind"], "media_job_v1");
    assert_eq!(job["payload_sha256"], nw_domain::projects::hash(&raw));
    reopen_restored_publication(cli, &job, id).await;
    let (replayed, code) = cli.human(&submit).await;
    assert_eq!(code, 0, "{}", replayed["error"]);
    assert_eq!(replayed["receipt_id"], accepted["receipt_id"]);
    assert_eq!(replayed["result"], accepted["result"]);
    job
}

async fn reopen_restored_publication(cli: &Cli, job: &Value, id: &str) {
    use nw_platform::{files, security};
    use std::time::Duration;

    let owner_file = cli.data.join("runtime/owner.json");
    let owner_identity = || {
        let raw = security::read_private(&owner_file, 16384).unwrap();
        let owner: Value = serde_json::from_slice(&raw).unwrap();
        (
            owner["root_id"].as_str().unwrap().to_owned(),
            owner["epoch"].as_str().unwrap().to_owned(),
        )
    };
    let (root, epoch) = owner_identity();
    tokio::time::timeout(Duration::from_secs(65), async {
        loop {
            match files::RootLock::acquire(&cli.data.join("state")) {
                Ok(lease) => {
                    drop(lease);
                    break;
                }
                Err(error) => assert_eq!(error.code, "OWNER_BUSY", "{error:?}"),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("The first owner must release its root before the restart");

    let reopened = cli.query("jobs.inspect", json!({"id":id})).await;
    assert_eq!(&reopened, job);
    let (reopened_root, reopened_epoch) = owner_identity();
    assert_eq!(reopened_root, root);
    assert_ne!(reopened_epoch, epoch);
    let manifest = cli
        .query(
            "artifacts.manifest",
            json!({"artifact_id":format!("media-{id}-output")}),
        )
        .await;
    let path = cli.data.join("exports").join(format!("media-{id}.mkv"));
    let actual = files::identity(&path, &tokio_util::sync::CancellationToken::new()).unwrap();
    assert_eq!(manifest["sha256"], actual.sha256);
    assert_eq!(manifest["encoded_byte_count"], actual.bytes);
    assert_eq!(job["artifact"]["sha256"], actual.sha256);
    assert_eq!(job["artifact"]["bytes"], actual.bytes);
}
