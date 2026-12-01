//! Real file intake and its project receipt are exercised in the existing owner-media journey.
use super::{Cli, fixture};
use serde_json::{Value, json};

pub async fn verify(cli: &Cli, media: &fixture::Media, scope: &str) {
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
    let asset = cli
        .query("assets.inspect", json!({"id":created["asset_id"]}))
        .await;
    let source = inspect_entity(cli, project, &created["source_id"]).await;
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
    let before_undo = inspect_entity(cli, project, clip).await;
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
    let restored = inspect_entity(cli, project, clip).await;
    assert_eq!(restored["project_revision"], "4");
    assert_eq!(restored["entity"], before_undo["entity"]);
}

async fn inspect_entity(cli: &Cli, project: &str, id: &Value) -> Value {
    let (response, exit) = cli
        .human(&[
            "projects",
            "inspect",
            "--project",
            project,
            "--projection",
            "entity",
            "--entity",
            id.as_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{response}");
    response["result"].clone()
}
