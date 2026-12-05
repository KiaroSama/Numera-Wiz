//! Observe the same exact subsequence through the executable and both MCP transports.
use super::*;
use nw_domain::projects::subsequence::COMMAND;
use rmcp::{RoleClient, service::RunningService};

pub(super) async fn sdk(
    peer: &RunningService<RoleClient, ()>,
    scope: &str,
    project: &str,
    sequence: &str,
    track: &str,
    tag: &str,
) -> Value {
    let project_ref = json!({"project":{"id":project}});
    let summary = call!(
        peer,
        "projects.inspect",
        json!({"projection":"summary"}),
        project_ref.clone()
    );
    let base = summary["project_revision"].as_str().unwrap();
    let result = call!(
        peer,
        COMMAND,
        json!({"sequence_id":sequence,"track_ids":[track],
        "range":{"start":{"num":"1","den":"8"},"end":{"num":"3","den":"8"}},
        "name":"Audio copy","source_removal":false}),
        json!({"project":{"id":project,"expected_revision":base},
            "replay_scope":scope,"idempotency_key":format!("subsequence-{tag}")})
    );
    let created = &result["created"];
    let next = result["revision"].as_str().unwrap();
    let slice = call!(
        peer,
        "sequences.inspect",
        json!({"projection":"viewport","revision":next,"replace_snapshot":summary["snapshot_id"],
        "sequence_id":created["sequence_id"],"track_ids":[created["tracks"][0]["id"]],
        "range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"4"}},"limit":8}),
        project_ref.clone()
    );
    let clip = &slice["items"][0]["id"];
    let entity = call!(
        peer,
        "projects.inspect",
        json!({"projection":"entity","revision":next,"entity_id":clip,
            "replace_snapshot":slice["snapshot_id"]}),
        project_ref
    );
    assert_eq!(slice["project_revision"], next);
    assert_eq!(entity["project_revision"], next);
    assert_eq!(&entity["entity"]["id"], clip);
    assert_ne!(entity["snapshot_id"], slice["snapshot_id"]);
    let evidence = verify(&result, base, track, &entity["entity"]);
    let catalog = call!(
        peer,
        "projects.list",
        json!({"limit":64,"replace_snapshot":entity["snapshot_id"]}),
        json!({})
    );
    assert!(catalog["next_cursor"].is_null());
    evidence
}

pub(super) async fn cli(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    track: &str,
) -> Value {
    let (summary, status) = cli
        .human(&[
            "projects",
            "inspect",
            "--project",
            project,
            "--projection",
            "summary",
        ])
        .await;
    assert_eq!(status, 0, "{summary}");
    let base = summary["result"]["project_revision"].as_str().unwrap();
    let (created, status) = cli
        .human(&[
            "sequences",
            "extract-subsequence",
            "--project",
            project,
            "--expected-revision",
            base,
            "--sequence",
            sequence,
            "--track",
            track,
            "--start",
            "1/8",
            "--end",
            "3/8",
            "--name",
            "Audio copy",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "subsequence-cli",
        ])
        .await;
    assert_eq!(status, 0, "{created}");
    assert!(created["receipt_id"].is_string());
    let result = &created["result"];
    let next = result["revision"].as_str().unwrap();
    let sequence = result["created"]["sequence_id"].as_str().unwrap();
    let new_track = result["created"]["tracks"][0]["id"].as_str().unwrap();
    let (slice, status) = cli
        .human(&[
            "sequences",
            "inspect",
            "--project",
            project,
            "--revision",
            next,
            "--replace-snapshot",
            summary["result"]["snapshot_id"].as_str().unwrap(),
            "--projection",
            "viewport",
            "--sequence",
            sequence,
            "--track",
            new_track,
            "--start",
            "0",
            "--end",
            "1/4",
        ])
        .await;
    assert_eq!(status, 0, "{slice}");
    let viewport = &slice["result"];
    let clip = viewport["items"][0]["id"].as_str().unwrap();
    let (entity, status) = cli
        .human(&[
            "projects",
            "inspect",
            "--project",
            project,
            "--revision",
            next,
            "--replace-snapshot",
            viewport["snapshot_id"].as_str().unwrap(),
            "--projection",
            "entity",
            "--entity",
            clip,
        ])
        .await;
    assert_eq!(status, 0, "{entity}");
    let entity = &entity["result"];
    assert_eq!(viewport["project_revision"], next);
    assert_eq!(entity["project_revision"], next);
    assert_eq!(entity["entity"]["id"], clip);
    assert_ne!(entity["snapshot_id"], viewport["snapshot_id"]);
    let evidence = verify(result, base, track, &entity["entity"]);
    retire_project_snapshot(cli, entity["snapshot_id"].as_str().unwrap()).await;
    evidence
}

fn verify(result: &Value, base: &str, original_track: &str, entity: &Value) -> Value {
    let expected_revision = base.parse::<u64>().unwrap() + 1;
    assert_eq!(result["revision"], expected_revision.to_string());
    assert_eq!(result["base_revision"], base);
    let created = &result["created"];
    assert_eq!(created["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(created["tracks"][0]["kind"], "audio");
    assert_eq!(entity["track_id"], created["tracks"][0]["id"]);
    assert_ne!(entity["track_id"], original_track);
    assert_eq!(entity["sequence_id"], created["sequence_id"]);
    assert_eq!(result["changed_ids"].as_array().unwrap().len(), 4);
    let observed = json!({"gain_centidb":entity["gain_centidb"],"sequence_start":entity["sequence_start"],
        "source_range":entity["source_range"],"duration":entity["duration"]});
    assert_eq!(
        observed,
        json!({"gain_centidb":-1700,"sequence_start":{"num":"0","den":"1"},
        "source_range":{"start":{"num":"3","den":"8"},"end":{"num":"5","den":"8"}},"duration":{"num":"1","den":"4"}})
    );
    observed
}
