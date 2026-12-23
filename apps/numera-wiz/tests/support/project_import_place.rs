//! Real file intake and its project receipt are exercised in the existing owner-media journey.
use super::{Cli, fixture};
use serde_json::{Value, json};

pub async fn verify(media: &fixture::Media, timeout: std::time::Duration) {
    // This project has its own owner so earlier transport cases do not consume its read leases.
    let cli = &Cli {
        data: media.directory.path().join("import-place-owner"),
        components: media.bin.clone(),
        request_timeout: timeout,
    };
    let issued = cli.query("access.replay_scope.create", json!({})).await;
    let scope = issued["replay_scope"].as_str().unwrap();
    let name = "New import and placement";
    let created = cli
        .mutation(
            scope,
            "import-place-project",
            "projects.create",
            json!({"name":name}),
        )
        .await;
    assert_eq!(created["ok"], true, "{created}");
    let project = created["result"]["project_id"].as_str().unwrap();
    let (sequence, exit) = cli
        .human(&[
            "sequences",
            "create",
            "--project",
            project,
            "--expected-revision",
            "0",
            "--name",
            name,
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4",
            "--video-track",
            "Video",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "import-place-sequence",
        ])
        .await;
    assert_eq!(exit, 0, "{sequence}");
    let sequence_id = sequence["result"]["created"]["sequence_id"]
        .as_str()
        .unwrap();
    let track = sequence["result"]["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap();
    let new_file = media.directory.path().join("atomic-new-import.mkv");
    std::fs::copy(&media.source, &new_file).unwrap();
    let args = [
        "assets",
        "import-and-place",
        "--project",
        project,
        "--expected-revision",
        "1",
        "--path",
        new_file.to_str().unwrap(),
        "--sequence",
        sequence_id,
        "--track",
        track,
        "--stream-index",
        "0",
        "--source-start",
        "0",
        "--source-end",
        "1",
        "--at",
        "0",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "import-place-accept",
    ];
    let (placed, exit) = cli.human(&args).await;
    assert_eq!(exit, 0, "{placed}");
    assert!(placed["receipt_id"].is_string());
    let (replayed, exit) = cli.human(&args).await;
    assert_eq!(exit, 0, "{replayed}");
    assert_eq!(replayed["receipt_id"], placed["receipt_id"]);
    assert_eq!(replayed["result"], placed["result"]);
    assert_eq!(placed["result"]["revision"], "2");

    let created = &placed["result"]["created"];
    let mut reads = ProjectReads {
        cli,
        project,
        snapshot: None,
    };
    let asset = cli
        .query("assets.inspect", json!({"id":created["asset_id"]}))
        .await;
    let source = reads.inspect(&created["source_id"]).await;
    assert_eq!(source["entity"]["asset_id"], asset["id"]);
    assert_eq!(
        source["entity"]["content_sha256"],
        asset["identity"]["sha256"]
    );
    assert_eq!(source["entity"]["stream_index"], 0);
    assert_eq!(
        std::fs::canonicalize(asset["identity"]["path"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(&new_file).unwrap()
    );

    let count = cli.query("assets.list", json!({"limit":128})).await["total_count"].clone();
    let mut collision = args;
    let revision = collision
        .iter()
        .position(|arg| *arg == "--expected-revision")
        .unwrap()
        + 1;
    collision[revision] = "2";
    collision[args.len() - 1] = "import-place-collision";
    let (rejected, exit) = cli.human(&collision).await;
    assert_ne!(exit, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "CLIP_COLLISION");
    assert!(rejected["receipt_id"].is_null());
    assert_eq!(
        cli.query("assets.list", json!({"limit":128})).await["total_count"],
        count
    );

    let clip = &created["clip_ids"][0];
    let before_undo = reads.inspect(clip).await;
    assert_eq!(before_undo["project_revision"], "2");
    assert_eq!(before_undo["entity"]["source_id"], created["source_id"]);
    for (operation, revision) in [("undo", "2"), ("redo", "3")] {
        let (result, exit) = cli
            .human(&[
                "history",
                operation,
                "--project",
                project,
                "--expected-revision",
                revision,
                "--replay-scope",
                scope,
                "--idempotency-key",
                operation,
            ])
            .await;
        assert_eq!(exit, 0, "{result}");
        assert_eq!(
            cli.query("assets.inspect", json!({"id":created["asset_id"]}))
                .await["id"],
            asset["id"]
        );
    }
    let restored = reads.inspect(clip).await;
    assert_eq!(restored["project_revision"], "4");
    assert_eq!(restored["entity"], before_undo["entity"]);
    verify_project_labels(&mut reads, scope, sequence_id, track, created, &asset).await;
    super::source_availability::verify(
        cli,
        scope,
        project,
        sequence_id,
        track,
        &created["source_id"],
        &new_file,
    )
    .await;
}

async fn verify_project_labels(
    reads: &mut ProjectReads<'_>,
    scope: &str,
    sequence: &str,
    track: &str,
    created: &Value,
    asset: &Value,
) {
    let cli = reads.cli;
    let project = reads.project;
    let source = &created["source_id"];
    let clip = &created["clip_ids"][0];
    let args = [
        "assets",
        "update-labels",
        "--project",
        project,
        "--expected-revision",
        "4",
        "--target",
        source.as_str().unwrap(),
        "--target",
        clip.as_str().unwrap(),
        "--label-id",
        "violet",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "label-atomic",
    ];
    let previous_source = reads.inspect(source).await["entity"].clone();
    assert!(previous_source.get("label_id").is_none());
    let mut invalid = args;
    invalid[9] = "00000000-0000-4000-8000-000000000057";
    invalid[15] = "label-unknown-target";
    let (rejected, exit) = cli.human(&invalid).await;
    assert_ne!(exit, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "OBJECT_NOT_FOUND");
    assert_eq!(reads.inspect(source).await["entity"], previous_source);

    let (applied, exit) = cli.human(&args).await;
    assert_eq!(exit, 0, "{applied}");
    assert_eq!(applied["result"]["revision"], "5");
    let (replay, exit) = cli.human(&args).await;
    assert_eq!(exit, 0, "{replay}");
    assert_eq!(applied["receipt_id"], replay["receipt_id"]);
    let mut labeled_source = reads.inspect(source).await["entity"].clone();
    assert_eq!(
        labeled_source.as_object_mut().unwrap().remove("label_id"),
        Some(json!("violet"))
    );
    assert_eq!(labeled_source, previous_source);
    assert_eq!(reads.inspect(clip).await["entity"]["label_id"], "violet");
    let (bin, exit) = cli
        .human(&["assets", "query", "--project", project, "--revision", "5"])
        .await;
    assert_eq!(exit, 0, "{bin}");
    let row = bin["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == *source)
        .unwrap();
    assert_eq!(row["label_id"], "violet");
    let (viewport, exit) = cli
        .human(&[
            "sequences",
            "inspect",
            "--project",
            project,
            "--sequence",
            sequence,
            "--projection",
            "viewport",
            "--track",
            track,
            "--start",
            "0",
            "--end",
            "4",
            "--revision",
            "5",
        ])
        .await;
    assert_eq!(exit, 0, "{viewport}");
    assert_eq!(viewport["result"]["items"][0]["id"], *clip);
    assert_eq!(viewport["result"]["items"][0]["label_id"], "violet");

    let (cleared, exit) = cli
        .human(&[
            "assets",
            "update-labels",
            "--project",
            project,
            "--expected-revision",
            "5",
            "--target",
            clip.as_str().unwrap(),
            "--label-id",
            "none",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "label-clear",
        ])
        .await;
    assert_eq!(exit, 0, "{cleared}");
    assert_eq!(cleared["result"]["revision"], "6");
    assert!(
        reads.inspect(clip).await["entity"]
            .get("label_id")
            .is_none()
    );
    let (undo, exit) = cli
        .human(&[
            "history",
            "undo",
            "--project",
            project,
            "--expected-revision",
            "6",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "label-undo-clear",
        ])
        .await;
    assert_eq!(exit, 0, "{undo}");
    assert_eq!(reads.inspect(clip).await["entity"]["label_id"], "violet");
    assert_eq!(reads.inspect(source).await["entity"]["label_id"], "violet");
    assert_eq!(
        cli.query("assets.inspect", json!({"id":asset["id"]})).await,
        *asset
    );
}

struct ProjectReads<'a> {
    cli: &'a Cli,
    project: &'a str,
    snapshot: Option<String>,
}

impl ProjectReads<'_> {
    async fn inspect(&mut self, id: &Value) -> Value {
        let mut args = vec![
            "projects",
            "inspect",
            "--project",
            self.project,
            "--projection",
            "entity",
            "--entity",
            id.as_str().unwrap(),
        ];
        if let Some(snapshot) = &self.snapshot {
            args.extend(["--replace-snapshot", snapshot]);
        }
        let (response, exit) = self.cli.human(&args).await;
        assert_eq!(exit, 0, "{response}");
        let result = &response["result"];
        self.snapshot = Some(result["snapshot_id"].as_str().unwrap().to_owned());
        result.clone()
    }
}
