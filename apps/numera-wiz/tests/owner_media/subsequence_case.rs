//! Observe the same exact subsequence through the executable and both MCP transports.
#[path = "subsequence_case/annex_c.rs"]
mod annex_c;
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
    let before = sdk_original(
        peer,
        (project, sequence, track),
        Some(base),
        snapshot(&summary),
    )
    .await;
    let request = annex_c::request(scope, project, base, sequence, track, tag);
    let response = annex_c::call(peer, &request).await;
    assert_eq!(response["request_id"], request.request_id);
    assert_eq!(response["ok"], true, "{response}");
    let result = &response["result"];
    let created = &result["created"];
    let next = result["revision"].as_str().unwrap();
    let probes = annex_c::Probes::new(&request, next);
    let retry = annex_c::call(peer, &probes.retry).await;
    let conflict = annex_c::call(peer, &probes.conflict).await;
    let refused = annex_c::call(peer, &probes.refused).await;
    let responses = probes.verify(&response, retry, conflict, refused);
    let slice = call!(
        peer,
        "sequences.inspect",
        json!({"projection":"viewport","revision":next,"replace_snapshot":snapshot(&before.detail),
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
    let evidence = verify(
        result,
        base,
        track,
        &before.detail["entity"],
        &entity["entity"],
    );
    let after = sdk_original(peer, (project, sequence, track), None, snapshot(&entity)).await;
    let original = before.compare(&after, (base, next), (sequence, track));
    annex_c::retain(tag, &request, responses, original, &evidence);
    let catalog = call!(
        peer,
        "projects.list",
        json!({"limit":64,"replace_snapshot":snapshot(&after.detail)}),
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
    let before = cli_original(
        cli,
        (project, sequence, track),
        Some(base),
        snapshot(&summary["result"]),
    )
    .await;
    let request = annex_c::request(scope, project, base, sequence, track, "cli");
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
    let probes = annex_c::Probes::new(&request, next);
    let retry = cli.raw(&probes.retry).await;
    let conflict = cli.raw(&probes.conflict).await;
    let refused = cli.raw(&probes.refused).await;
    let responses = probes.verify(&created, retry, conflict, refused);
    let copy = result["created"]["sequence_id"].as_str().unwrap();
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
            snapshot(&before.detail),
            "--projection",
            "viewport",
            "--sequence",
            copy,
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
    let evidence = verify(
        result,
        base,
        track,
        &before.detail["entity"],
        &entity["entity"],
    );
    let after = cli_original(cli, (project, sequence, track), None, snapshot(entity)).await;
    let original = before.compare(&after, (base, next), (sequence, track));
    annex_c::retain("cli", &request, responses, original, &evidence);
    retire_project_snapshot(cli, snapshot(&after.detail)).await;
    evidence
}

async fn sdk_original(
    peer: &RunningService<RoleClient, ()>,
    (project, sequence, track): (&str, &str, &str),
    revision: Option<&str>,
    replace: &str,
) -> annex_c::Original {
    let reference = json!({"project":{"id":project}});
    let viewport = call!(
        peer,
        "sequences.inspect",
        json!({"sequence_id":sequence,"projection":"viewport","track_ids":[track],
            "range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
            "revision":revision,"replace_snapshot":replace,"limit":8}),
        reference.clone()
    );
    let revision = viewport["project_revision"].as_str().unwrap();
    let item = annex_c::original(&viewport, revision, track);
    let detail = call!(
        peer,
        "projects.inspect",
        json!({"projection":"entity","entity_id":item.id,"revision":revision,
            "replace_snapshot":snapshot(&viewport)}),
        reference
    );
    annex_c::Original { viewport, detail }
}

async fn cli_original(
    cli: &Cli,
    (project, sequence, track): (&str, &str, &str),
    revision: Option<&str>,
    replace: &str,
) -> annex_c::Original {
    let mut args = vec![
        "sequences",
        "inspect",
        "--project",
        project,
        "--sequence",
        sequence,
        "--track",
        track,
        "--projection",
        "viewport",
        "--start",
        "0",
        "--end",
        "1",
        "--limit",
        "8",
        "--replace-snapshot",
        replace,
    ];
    if let Some(revision) = revision {
        args.extend(["--revision", revision]);
    }
    let (view, status) = cli.human(&args).await;
    assert_eq!(status, 0, "{view}");
    let viewport = view["result"].clone();
    let revision = viewport["project_revision"].as_str().unwrap();
    let item = annex_c::original(&viewport, revision, track);
    let (entity, status) = cli
        .human(&[
            "projects",
            "inspect",
            "--project",
            project,
            "--projection",
            "entity",
            "--entity",
            item.id.as_str(),
            "--revision",
            revision,
            "--replace-snapshot",
            snapshot(&viewport),
        ])
        .await;
    assert_eq!(status, 0, "{entity}");
    annex_c::Original {
        viewport,
        detail: entity["result"].clone(),
    }
}

fn snapshot(view: &Value) -> &str {
    view["snapshot_id"].as_str().unwrap()
}

fn verify(
    result: &Value,
    base: &str,
    original_track: &str,
    original: &Value,
    entity: &Value,
) -> Value {
    assert!(original["source_id"].is_string());
    assert_eq!(entity["source_id"], original["source_id"]);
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
