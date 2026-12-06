//! Verify CLI project placement, inspection, and source authorization.
use super::*;

pub(super) async fn run(cli: &Cli, media: &fixture::Media, scope: &str, asset: &Value) -> Value {
    let (project_created, exit) = cli
        .human(&[
            "projects",
            "create",
            "--name",
            "CLI project",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "project-create-cli",
        ])
        .await;
    assert_eq!(exit, 0, "{project_created}");
    let cli_project = project_created["result"]["project_id"].as_str().unwrap();
    let (catalog, exit) = cli.human(&["projects", "list", "--limit", "64"]).await;
    assert_eq!(exit, 0, "{catalog}");
    assert!(catalog["receipt_id"].is_null());
    assert_eq!(catalog["result"]["projection"], "projects.summary.v1");
    let row = catalog["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == cli_project)
        .unwrap();
    assert_eq!(
        legacy_catalog_fields(row),
        json!({"id":cli_project,"name":"CLI project","revision":"0","schema_major":1,"envelope_version":1,"compatibility":"supported"})
    );
    let (project_sequence, exit) = cli
        .human(&[
            "sequences",
            "create",
            "--project",
            cli_project,
            "--expected-revision",
            "0",
            "--name",
            "Sequence",
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4/1",
            "--video-track",
            "Video",
            "--audio-track",
            "Audio",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "project-sequence-cli",
        ])
        .await;
    assert_eq!(exit, 0, "{project_sequence}");
    let sequence_id = project_sequence["result"]["created"]["sequence_id"]
        .as_str()
        .unwrap();
    let track_id = project_sequence["result"]["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap();
    let place_args = [
        "clips",
        "place",
        "--project",
        cli_project,
        "--expected-revision",
        "1",
        "--sequence",
        sequence_id,
        "--track",
        track_id,
        "--asset",
        asset["id"].as_str().unwrap(),
        "--stream-index",
        "0",
        "--source-start",
        "0",
        "--source-end",
        "1",
        "--sequence-start",
        "0",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "project-place-cli",
    ];
    let (project_placed, exit) = cli.human(&place_args).await;
    assert_eq!(exit, 0, "{project_placed}");
    let (through_edits, exit) = cli
        .human(&[
            "timeline",
            "list-through-edits",
            "--project",
            cli_project,
            "--revision",
            "2",
            "--sequence",
            sequence_id,
            "--track",
            track_id,
            "--end",
            "4",
        ])
        .await;
    assert_eq!(exit, 0, "{through_edits}");
    assert_eq!(through_edits["result"]["selection"]["track_id"], track_id);
    assert_eq!(through_edits["result"]["selection"]["revision"], "2");
    assert_eq!(through_edits["result"]["candidates"], json!([]));
    let (collected, exit) = cli
        .human(&[
            "projects",
            "package-plan",
            "--project",
            cli_project,
            "--sequence",
            sequence_id,
            "--revision",
            "2",
            "--verify-content",
        ])
        .await;
    assert_eq!(exit, 0, "{collected}");
    assert!(collected["receipt_id"].is_null());
    let collected = &collected["result"];
    assert_eq!(collected["sources"].as_array().unwrap().len(), 1);
    assert_eq!(
        collected["sources"][0]["registered_sha256"],
        asset["identity"]["sha256"]
    );
    assert_eq!(
        collected["content_review"]["checked_bytes"],
        asset["identity"]["bytes"]
    );
    assert_eq!(collected["content_review"]["issues"], json!([]));
    let (project_retried, exit) = cli.human(&place_args).await;
    assert_eq!(exit, 0, "{project_retried}");
    assert_eq!(project_placed["receipt_id"], project_retried["receipt_id"]);
    let clip_id = project_placed["result"]["created"]["clip_ids"][0]
        .as_str()
        .unwrap();
    let binding_id = project_placed["result"]["created"]["source_id"]
        .as_str()
        .unwrap();
    let (clip, exit) = cli
        .human(&[
            "projects",
            "inspect",
            "--project",
            cli_project,
            "--projection",
            "entity",
            "--entity",
            clip_id,
            "--revision",
            "2",
        ])
        .await;
    assert_eq!(exit, 0, "{clip}");
    let (binding, exit) = cli
        .human(&[
            "projects",
            "inspect",
            "--project",
            cli_project,
            "--projection",
            "entity",
            "--entity",
            binding_id,
            "--revision",
            "2",
        ])
        .await;
    assert_eq!(exit, 0, "{binding}");
    assert_eq!(binding["result"]["entity"]["asset_id"], asset["id"]);
    reverse_match::verify(cli, scope, asset).await;
    source_timecode::verify_missing(cli, cli_project, clip_id, asset).await;
    source_timecode::verify(cli, scope, media).await;
    let mut cli_project_semantics = json!({"start":clip["result"]["entity"]["sequence_start"],"duration":clip["result"]["entity"]["duration"],"source_range":clip["result"]["entity"]["source_range"],"content_sha256":binding["result"]["entity"]["content_sha256"],"stream_index":binding["result"]["entity"]["stream_index"],"media_kind":binding["result"]["entity"]["media_kind"]});
    let reader = json!({"name":"project-only-reader","expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":false,"allowed_command_ids":["projects.inspect","assets.inspect","media.probe",nw_domain::projects::source_timecode::COMMAND],"object_grants":[{"kind":"project","id":cli_project,"actions":["read"]}],"read_roots":[],"write_roots":[]});
    assert_eq!(
        cli.mutation(
            scope,
            "project-reader-profile",
            "access.profiles.put",
            reader
        )
        .await["ok"],
        true
    );
    let (project_visible, exit) = cli
        .human(&[
            "--access-profile",
            "project-only-reader",
            "projects",
            "inspect",
            "--project",
            cli_project,
            "--projection",
            "entity",
            "--entity",
            binding_id,
        ])
        .await;
    assert_eq!(exit, 0, "{project_visible}");
    assert_eq!(project_visible["result"]["entity"]["asset_id"], asset["id"]);
    assert!(
        !project_visible
            .to_string()
            .contains(media.source.to_str().unwrap())
    );
    let (source_denied, exit) = cli
        .human(&[
            "--access-profile",
            "project-only-reader",
            "assets",
            "inspect",
            asset["id"].as_str().unwrap(),
        ])
        .await;
    assert_ne!(exit, 0);
    assert_eq!(source_denied["error"]["code"], "OBJECT_NOT_FOUND");
    let (timecode_denied, exit) = cli
        .human(&[
            "--access-profile",
            "project-only-reader",
            "assets",
            "timecode",
            "--project",
            cli_project,
            "--revision",
            "2",
            "--clip",
            clip_id,
        ])
        .await;
    assert_ne!(exit, 0, "{timecode_denied}");
    assert_eq!(timecode_denied["error"]["code"], "OBJECT_NOT_FOUND");
    assert!(timecode_denied["result"].is_null() && timecode_denied["receipt_id"].is_null());
    let (path_denied, exit) = cli
        .human(&[
            "--access-profile",
            "project-only-reader",
            "media",
            "probe",
            media.source.to_str().unwrap(),
        ])
        .await;
    assert_ne!(exit, 0);
    assert_eq!(path_denied["error"]["code"], "PATH_DENIED");
    let (tail, exit) = cli
        .human(&[
            "clips",
            "place",
            "--project",
            cli_project,
            "--expected-revision",
            "2",
            "--sequence",
            sequence_id,
            "--track",
            track_id,
            "--rgba",
            "0,0,0,1",
            "--source-duration",
            "1",
            "--source-start",
            "0",
            "--source-end",
            "1",
            "--sequence-start",
            "2",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "gap-tail-cli",
        ])
        .await;
    assert_eq!(exit, 0, "{tail}");
    let (gap, exit) = cli
        .human(&[
            "timeline",
            "navigate-gap",
            "--project",
            cli_project,
            "--revision",
            "3",
            "--sequence",
            sequence_id,
            "--track",
            track_id,
            "--at",
            "0",
            "--direction",
            "next",
        ])
        .await;
    assert_eq!(exit, 0, "{gap}");
    assert!(gap["receipt_id"].is_null());
    assert_eq!(
        gap["result"],
        json!({
            "project_id":cli_project,
            "selection":{
                "sequence_id":sequence_id,"track_id":track_id,"revision":"3",
                "direction":"next","at":{"num":"0","den":"1"}
            },
            "gap":{"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}}
        })
    );
    let audio_track = project_sequence["result"]["created"]["tracks"][1]["id"]
        .as_str()
        .unwrap();
    cli_project_semantics["audio_gain"] = clip_gain_case::cli(
        cli,
        scope,
        cli_project,
        sequence_id,
        audio_track,
        asset["id"].as_str().unwrap(),
    )
    .await;
    cli_project_semantics["subsequence"] =
        subsequence_case::cli(cli, scope, cli_project, sequence_id, audio_track).await;
    cli_project_semantics
}
