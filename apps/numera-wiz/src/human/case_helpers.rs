//! CLI compatibility fixtures used by the original contract entrypoint.
use super::*;

pub(super) fn verify_asset_query_cli() {
    use clap::{Parser, error::ErrorKind};
    let project_id = "11111111-1111-4111-8111-111111111111";
    let bin = "11111111-1111-4111-8111-111111111112";
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("filter.json");
    let filter = json!({
        "conditions":[{"field":"name","operator":"contains","text":"Assembly"}],
        "match_all":true,"case_sensitive":false
    });
    std::fs::write(&file, serde_json::to_vec(&filter).unwrap()).unwrap();
    let base = [
        "numera-wiz",
        "assets",
        "query",
        "--project",
        project_id,
        "--revision",
        "4",
        "--bin",
        bin,
        "--filter",
        file.to_str().unwrap(),
        "--limit",
        "1",
    ];
    let parse =
        |tail: &[&str]| crate::Args::try_parse_from(base.into_iter().chain(tail.iter().copied()));
    let request = |args: crate::Args| {
        let Some(crate::Mode::Assets { command }) = args.command else {
            panic!("Expected typed asset query");
        };
        prepare(Command::Assets(command)).unwrap()
    };
    let fresh = request(parse(&["--replace-snapshot", "old-ticket"]).unwrap());
    assert_eq!(fresh.command.id, nw_domain::projects::asset_query::COMMAND);
    assert_eq!(
        fresh.params,
        json!({"revision":"4","bin_id":bin,"filter":filter,
            "limit":1,"cursor":null,"replace_snapshot":"old-ticket"})
    );
    assert_eq!(fresh.project.as_ref().unwrap().id, project_id);
    assert!(fresh.project.unwrap().expected_revision.is_none());
    assert!(fresh.replay_scope.is_none() && fresh.idempotency_key.is_none());
    let descending = request(parse(&["--descending", "--cursor", "opaque-cursor"]).unwrap());
    assert_eq!(descending.params["sort"], "name_desc");
    assert_eq!(descending.params["cursor"], "opaque-cursor");
    let sort_only = request(
        crate::Args::try_parse_from([
            "numera-wiz",
            "assets",
            "query",
            "--project",
            project_id,
            "--bin",
            bin,
            "--descending",
        ])
        .unwrap(),
    );
    assert_eq!(sort_only.params["sort"], "name_desc");
    assert!(sort_only.params["filter"].is_null());
    assert_eq!(
        crate::Args::try_parse_from([
            "numera-wiz",
            "assets",
            "query",
            "--project",
            project_id,
            "--descending"
        ])
        .err()
        .map(|error| error.kind()),
        Some(ErrorKind::MissingRequiredArgument)
    );
    let preset_id = "11111111-1111-4111-8111-111111111113";
    let restored = request(
        crate::Args::try_parse_from([
            "numera-wiz",
            "assets",
            "query",
            "--project",
            project_id,
            "--bin",
            bin,
            "--preset",
            preset_id,
            "--revision",
            "4",
        ])
        .unwrap(),
    );
    assert_eq!(restored.params["preset_id"], preset_id);
    assert_eq!(restored.params["revision"], "4");
    assert_eq!(
        parse(&["--preset", preset_id])
            .err()
            .map(|error| error.kind()),
        Some(ErrorKind::ArgumentConflict)
    );
    let options_file = root.path().join("options.json");
    std::fs::write(
        &options_file,
        serde_json::to_vec(&json!({"filter":filter,"sort":"name_desc"})).unwrap(),
    )
    .unwrap();
    let save = request(
        crate::Args::try_parse_from([
            "numera-wiz",
            "assets",
            "view-presets",
            "save",
            "--name",
            "Assemblies",
            "--expected-revision",
            "0",
            "--options",
            options_file.to_str().unwrap(),
            "--replay-scope",
            "scope",
            "--idempotency-key",
            "assemblies",
        ])
        .unwrap(),
    );
    assert_eq!(save.command.id, nw_domain::projects::asset_presets::SAVE);
    assert_eq!(save.params["options"]["sort"], "name_desc");
    assert_eq!(save.idempotency_key.as_deref(), Some("assemblies"));
    assert!(save.project.is_none());
    for (verb, name, revision, expected) in [
        (
            "rename",
            &["--name", "Cut review"][..],
            "1",
            nw_domain::projects::asset_presets::RENAME,
        ),
        (
            "remove",
            &[][..],
            "2",
            nw_domain::projects::asset_presets::REMOVE,
        ),
    ] {
        let edited = request(
            crate::Args::try_parse_from(
                [
                    "numera-wiz",
                    "assets",
                    "view-presets",
                    verb,
                    "--preset",
                    preset_id,
                    "--expected-revision",
                    revision,
                    "--replay-scope",
                    "scope",
                    "--idempotency-key",
                    verb,
                ]
                .into_iter()
                .chain(name.iter().copied()),
            )
            .unwrap(),
        );
        assert_eq!(edited.command.id, expected);
        assert_eq!(edited.params["preset_id"], preset_id);
        assert_eq!(edited.params["expected_revision"], revision);
        assert_eq!(edited.idempotency_key.as_deref(), Some(verb));
        assert!(edited.project.is_none());
    }
    let next = request(parse(&["--cursor", "opaque-cursor"]).unwrap());
    assert_eq!(
        next.params,
        json!({"revision":"4","bin_id":bin,"filter":filter,
            "limit":1,"cursor":"opaque-cursor"})
    );
    assert_eq!(
        parse(&[
            "--cursor",
            "opaque-cursor",
            "--replace-snapshot",
            "old-ticket"
        ])
        .err()
        .map(|error| error.kind()),
        Some(ErrorKind::ArgumentConflict)
    );
}

pub(super) fn verify_relink_cli() {
    use clap::Parser;
    #[derive(Parser)]
    struct AssetCli {
        #[command(subcommand)]
        command: Assets,
    }
    use nw_domain::projects::relink as model;
    let project = "11111111-1111-4111-8111-111111111111";
    let source = "11111111-1111-4111-8111-111111111112";
    let original = "11111111-1111-4111-8111-111111111113";
    let candidate = "11111111-1111-4111-8111-111111111114";
    let review_request = AssetCli::try_parse_from([
        "numera-wiz",
        "relink-review",
        "--project",
        project,
        "--revision",
        "4",
        "--source",
        source,
        "--candidate-asset",
        candidate,
    ])
    .unwrap();
    let review_request = prepare(Command::Assets(review_request.command)).unwrap();
    assert_eq!(review_request.command.id, model::REVIEW);
    assert_eq!(
        review_request.params,
        json!({"source_id":source,"candidate_asset_id":candidate,"revision":"4"})
    );
    assert!(
        review_request
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .is_none()
    );
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("relink-review.json");
    let proof = "cd".repeat(32);
    let report = json!({"schema_version":1,"project_id":project,"revision":"4","source_id":source,
        "original_asset_id":original,"candidate_asset_id":candidate,"stream_index":7,"media_kind":"video",
        "content_sha256":"ab".repeat(32),"probe_sha256":"ef".repeat(32),"affected_clip_ids":[],"review_sha256":proof});
    std::fs::write(
        &file,
        serde_json::to_vec(&Response::success(&review_request.request_id, report)).unwrap(),
    )
    .unwrap();
    let request = |revision| {
        AssetCli::try_parse_from([
            "numera-wiz",
            "relink",
            "--project",
            project,
            "--expected-revision",
            revision,
            "--review",
            file.to_str().unwrap(),
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "relink-once",
        ])
        .unwrap()
    };
    assert!(prepare(Command::Assets(request("5").command)).is_err());
    let accepted = prepare(Command::Assets(request("4").command)).unwrap();
    assert_eq!(accepted.command.id, model::APPLY);
    assert_eq!(
        accepted.params,
        json!({"source_id":source,"candidate_asset_id":candidate,"review_sha256":proof})
    );
    assert_eq!(
        accepted.project.unwrap().expected_revision.as_deref(),
        Some("4")
    );
}

pub(super) fn verify_inline_destinations(id: &str) {
    use clap::Parser;
    let parse = |arguments: Vec<&str>| match crate::Args::try_parse_from(arguments).unwrap().command
    {
        Some(crate::Mode::Previews { command }) => Command::Previews(command),
        Some(crate::Mode::Chapters { command }) => Command::Chapters(command),
        Some(crate::Mode::Interchange { command }) => Command::Interchange(command),
        _ => panic!("Expected an inline document command"),
    };
    let cases: &[(&[&str], &str, &str)] = &[
        (
            &[
                "test", "previews", "observe", "--asset", id, "--stream", "0",
            ],
            nw_domain::preview::OBSERVE_COMMAND,
            "source.png",
        ),
        (
            &[
                "test",
                "previews",
                "observe-timeline",
                "--project",
                id,
                "--sequence",
                id,
                "--revision",
                "4",
                "--at",
                "1/4",
            ],
            nw_domain::preview::OBSERVE_COMMAND,
            "timeline.png",
        ),
        (
            &[
                "test",
                "previews",
                "observe-audio",
                "--asset",
                id,
                "--stream",
                "1",
                "--start-sample",
                "0",
                "--end-sample",
                "20",
                "--sample-rate",
                "48000",
                "--channel-layout",
                "mono",
            ],
            nw_domain::preview::OBSERVE_COMMAND,
            "audio.wav",
        ),
        (
            &["test", "chapters", "export", "--asset", id],
            "chapters.export",
            "chapters.ffmetadata",
        ),
        (
            &["test", "interchange", "export-ale", "--asset", id],
            "interchange.ale.export",
            "interchange.ale",
        ),
    ];
    for &(arguments, id, filename) in cases {
        let ordinary = parse(arguments.to_vec());
        let destination = parse([arguments, &["--out", filename]].concat());
        assert!(inline_destination(&ordinary).is_none());
        assert_eq!(inline_destination(&destination), Some(Path::new(filename)));
        let ordinary = prepare(ordinary).unwrap();
        let destination = prepare(destination).unwrap();
        assert_eq!(destination.command.id, id);
        assert_eq!(
            destination.structural_digest(),
            ordinary.structural_digest()
        );
    }
}

pub(super) fn verify_scene_and_cut_cli(id: &str) {
    use clap::Parser;

    let parse = |arguments: &[&str]| match crate::Args::try_parse_from(arguments).unwrap().command {
        Some(crate::Mode::Media { command }) => prepare(Command::Media(command)),
        _ => panic!("Expected a media command"),
    };
    for (start, end, start_num, end_num) in [("-3/2", "-1/2", "-3", "-1"), ("1/2", "3/2", "1", "3")]
    {
        let scene = parse(&[
            "test",
            "media",
            "analyze-scenes",
            "--asset",
            id,
            "--stream",
            "0",
            "--start",
            start,
            "--end",
            end,
        ])
        .unwrap();
        assert_eq!(scene.command.id, nw_domain::scene_analysis::COMMAND);
        assert_eq!(
            scene.params["range"],
            json!({"start":{"num":start_num,"den":"2"},"end":{"num":end_num,"den":"2"}})
        );
    }

    let cut = |extra: &[&str]| {
        let base = [
            "test",
            "media",
            "cut",
            "--asset",
            id,
            "--start",
            "0",
            "--end",
            "1",
            "--out",
            "reviewed-output.mkv",
        ];
        parse(&[base.as_slice(), extra].concat())
    };
    for (flags, expected) in [
        (&[][..], "--drop-chapters"),
        (
            &["--drop-chapters", "--strategy", "copy", "--drop-audio"][..],
            "require --strategy accurate",
        ),
        (
            &[
                "--drop-chapters",
                "--strategy",
                "accurate",
                "--video-stream",
                "0",
            ][..],
            "requires both",
        ),
        (
            &["--drop-chapters", "--strategy", "accurate", "--drop-audio"][..],
            "requires both",
        ),
    ] {
        let error = cut(flags).unwrap_err();
        let error = error
            .downcast_ref::<DomainError>()
            .expect("Typed cut validation");
        assert_eq!(error.code, "VALIDATION_ERROR");
        assert!(error.message.contains(expected));
    }
    for (flags, strategy) in [
        (&["--drop-chapters"][..], None),
        (
            &[
                "--drop-chapters",
                "--strategy",
                "accurate",
                "--video-stream",
                "0",
                "--drop-audio",
            ][..],
            Some(json!("accurate")),
        ),
    ] {
        let request = cut(flags).unwrap();
        assert_eq!(request.command.id, "media.cut");
        assert_eq!(request.params.get("strategy"), strategy.as_ref());
    }
}
