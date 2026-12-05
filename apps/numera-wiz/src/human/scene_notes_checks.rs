//! Typed scene and note commands keep the same owner envelope and replay identity.
use super::*;
use clap::Parser;

#[derive(Parser)]
struct ProjectCli {
    #[command(subcommand)]
    command: Projects,
}

#[derive(Parser)]
struct TimelineCli {
    #[command(subcommand)]
    command: Timeline,
}

pub(super) fn verify() {
    let id = "11111111-1111-4111-8111-111111111111";
    let folder = tempfile::tempdir().unwrap();
    let note = folder.path().join("project-note.txt");
    let body = "Keep timing \u{2014} \u{0646}\u{0645}\u{0648}\u{0646}\u{0647}\r\n";
    std::fs::write(&note, body.as_bytes()).unwrap();
    let args = [
        "test",
        "update-notes",
        "--project",
        id,
        "--expected-revision",
        "7",
        "--file",
        note.to_str().unwrap(),
        "--replay-scope",
        "existing-scope",
        "--idempotency-key",
        "retain-key",
    ];
    let cli = || {
        prepare(Command::Projects(
            ProjectCli::try_parse_from(args).unwrap().command,
        ))
        .unwrap()
    };
    let update = cli();
    assert_eq!(update.command.id, "projects.notes.update");
    assert_eq!(update.params["body"], body);
    assert_eq!(update.replay_scope.as_deref(), Some("existing-scope"));
    assert_eq!(
        update
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("7")
    );
    assert_eq!(update.structural_digest(), cli().structural_digest());

    let time = |num| json!({"num":num,"den":"1"});
    let selection = json!({"asset_id":id,"stream_index":0,"range":{"start":time("0"),"end":time("2")},"threshold_milli_percent":10000});
    let report = folder.path().join("scene-report.json");
    let expected = json!({"selection":selection,"source_sha256":"11".repeat(32),"ffmpeg_sha256":"22".repeat(32),
        "time_base":{"num":"1","den":"1000"},"scanned_frames":8,"ffmpeg_arguments":[],
        "candidates":[{"timestamp":time("1"),"source_tick":"1000","score_milli_percent":85000}]});
    std::fs::write(
        &report,
        serde_json::to_vec(&json!({"result":expected})).unwrap(),
    )
    .unwrap();
    let apply = |tick| {
        let cli = TimelineCli::try_parse_from([
            "test",
            "apply-scenes",
            "--project",
            id,
            "--expected-revision",
            "8",
            "--clip",
            id,
            "--mode",
            "subclips",
            "--report",
            report.to_str().unwrap(),
            "--tick",
            tick,
            "--replay-scope",
            "existing-scope",
            "--idempotency-key",
            "retained-scene-edit",
        ])
        .unwrap();
        prepare(Command::Timeline(cli.command))
    };
    let scene = apply("1000").unwrap();
    assert_eq!(scene.command.id, "scenes.apply");
    assert_eq!(scene.params["selection"], selection);
    assert_eq!(scene.params["ticks"], json!(["1000"]));
    assert_eq!(
        scene.structural_digest(),
        apply("1000").unwrap().structural_digest()
    );
    assert_eq!(
        apply("999")
            .unwrap_err()
            .downcast_ref::<DomainError>()
            .unwrap()
            .code,
        "INVALID_SCENE_SELECTION"
    );
}
