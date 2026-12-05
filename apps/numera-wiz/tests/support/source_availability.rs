//! The existing hosted import journey checks real mixed source availability.
use super::Cli;
use serde_json::{Value, json};
use std::path::Path;

pub async fn verify(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    track: &str,
    ready: &Value,
    original: &Path,
) {
    let changed = original.with_file_name("changed-selected-source.mkv");
    let absent = original.with_file_name("missing-selected-source.mkv");
    let hold = original.with_file_name("moved-selected-source.mkv");
    let original_bytes = std::fs::read(original).unwrap();
    let mut ids = vec![ready.as_str().unwrap().to_owned()];
    for (path, revision, position, key) in [
        (&absent, "7", "2", "source-missing-fixture"),
        (&changed, "8", "4", "source-changed-fixture"),
    ] {
        std::fs::write(path, &original_bytes).unwrap();
        let (placed, exit) = cli
            .human(&[
                "assets",
                "import-and-place",
                "--project",
                project,
                "--expected-revision",
                revision,
                "--path",
                path.to_str().unwrap(),
                "--sequence",
                sequence,
                "--track",
                track,
                "--stream-index",
                "0",
                "--source-start",
                "0",
                "--source-end",
                "1",
                "--at",
                position,
                "--replay-scope",
                scope,
                "--idempotency-key",
                key,
            ])
            .await;
        assert_eq!(exit, 0, "{placed}");
        ids.push(
            placed["result"]["created"]["source_id"]
                .as_str()
                .unwrap()
                .into(),
        );
    }
    std::fs::rename(&absent, &hold).unwrap();
    let mut different = original_bytes.clone();
    different[0] ^= 1;
    std::fs::write(&changed, &different).unwrap();
    let mut args = [
        "assets",
        "scan-availability",
        "--project",
        project,
        "--revision",
        "9",
        "--source",
        &ids[0],
        "--source",
        &ids[1],
        "--source",
        &ids[2],
    ];
    let (observed, exit) = cli.human(&args).await;
    assert_eq!(exit, 0, "{observed}");
    assert!(observed["receipt_id"].is_null());
    let result = &observed["result"];
    assert_eq!(
        result["selection"],
        json!({"revision":"9","source_ids":ids})
    );
    assert_eq!(
        result["items"],
        json!([
            {"source_binding_id":ids[0],"status":"available"},
            {"source_binding_id":ids[1],"status":"missing"},
            {"source_binding_id":ids[2],"status":"changed"},
        ])
    );
    assert!(!observed.to_string().contains("selected-source.mkv"));
    let profile = cli.mutation(scope, "availability-project-only", "access.profiles.put", json!({
        "name":"availability-project-only","expected_revision":null,"enabled":true,"mode":"operate",
        "owned_object_access":false,"allowed_command_ids":["assets.availability.scan"],
        "object_grants":[{"kind":"project","id":project,"actions":["read"]}],"read_roots":[],"write_roots":[]
    })).await;
    assert_eq!(profile["ok"], true, "{profile}");
    let restricted_args = ["--access-profile", "availability-project-only"]
        .into_iter()
        .chain(args)
        .collect::<Vec<_>>();
    let (restricted, exit) = cli.human(&restricted_args).await;
    assert_eq!(exit, 0, "{restricted}");
    assert_eq!(
        restricted["result"]["items"],
        json!([
            {"source_binding_id":ids[0],"status":"unavailable"},
            {"source_binding_id":ids[1],"status":"unavailable"},
            {"source_binding_id":ids[2],"status":"unavailable"},
        ])
    );
    args[5] = "8";
    let (stale, exit) = cli.human(&args).await;
    assert_ne!(exit, 0, "{stale}");
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    std::fs::rename(hold, absent).unwrap();
    std::fs::write(changed, original_bytes).unwrap();
}
