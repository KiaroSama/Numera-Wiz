//! Assertions behind the frozen human CLI contract test.
use super::case_helpers::*;
use super::*;
mod curves;

pub(super) fn durable_cli_retry_keeps_identity_and_never_allocates_a_fresh_scope() {
    viewport::exercise_command_line();
    timeline::verify_gap_cli();
    projects::exercise_markers();
    scene_notes_checks::verify();
    verify_asset_query_cli();
    verify_relink_cli();
    verify_picture_attribute_cli();
    curves::exercise();
    let make = || {
        Command::Jobs(Jobs::Submit {
            plan: "reviewed-plan".into(),
            plan_hash: "ab".repeat(32),
            identity: MutationIdentity {
                replay_scope: "retained-scope".into(),
                idempotency_key: "same-operation".into(),
                request_id: None,
            },
        })
    };
    let first = prepare(make()).unwrap();
    let second = prepare(make()).unwrap();
    assert_eq!(first.request_id, second.request_id);
    assert_eq!(first.replay_scope.as_deref(), Some("retained-scope"));
    assert_eq!(first.idempotency_key.as_deref(), Some("same-operation"));
    assert_eq!(first.replay_scope, second.replay_scope);
    assert_eq!(first.idempotency_key, second.idempotency_key);
    assert_eq!(first.params, second.params);
    let wait = prepare(Command::Jobs(Jobs::Wait {
        id: "accepted-job".into(),
        timeout_seconds: 30,
    }))
    .unwrap();
    assert_eq!(wait.command.id, "jobs.inspect");
    assert_eq!(wait.params, json!({"id":"accepted-job"}));
    assert!(wait.idempotency_key.is_none() && wait.replay_scope.is_none());
    use clap::Parser;
    #[derive(Parser)]
    struct ProjectCli {
        #[command(subcommand)]
        command: Projects,
    }
    let id = "11111111-1111-4111-8111-111111111111";
    let scope = prepare(Command::Previews(Previews::Scope {
        project: id.into(),
        sequence: id.into(),
        revision: "7".into(),
        at: "1/25".into(),
        kind: SignalScope::Vectorscope,
        generation: 3,
        out: None,
    }))
    .unwrap();
    assert_eq!(scope.command.id, nw_domain::scopes::COMMAND);
    let levels = prepare(Command::Previews(Previews::SignalStatistics {
        project: id.into(),
        sequence: id.into(),
        revision: "7".into(),
        at: "1/25".into(),
        generation: 4,
    }))
    .unwrap();
    assert_eq!(levels.command.id, nw_domain::scopes::STATISTICS_COMMAND);
    assert_eq!(levels.project.unwrap().id, id);
    assert_eq!(
        levels.params,
        json!({
            "sequence_id":id,"revision":"7","at":{"num":"1","den":"25"},"generation":4,
        })
    );
    assert_eq!(scope.project.unwrap().id, id);
    assert_eq!(
        scope.params,
        json!({
            "sequence_id":id,"revision":"7","at":{"num":"1","den":"25"},
            "kind":"chroma_vectorscope","generation":3,
        })
    );
    bin_rename_tests::exercise(id);
    let inspected = ProjectCli::try_parse_from(["test", "inspect", "--project", id]).unwrap();
    let inspected = prepare(Command::Projects(inspected.command)).unwrap();
    assert_eq!(inspected.command.id, "projects.inspect");
    assert_eq!(inspected.project.as_ref().unwrap().id, id);
    assert!(
        serde_json::to_value(&inspected).unwrap()["project"]
            .get("expected_revision")
            .is_none()
    );
    let filtered = ProjectCli::try_parse_from([
        "test",
        "inspect",
        "--project",
        id,
        "--projection",
        "bin_page",
        "--bin",
        id,
        "--query",
        "ÉDiT",
    ])
    .unwrap();
    let filtered = prepare(Command::Projects(filtered.command)).unwrap();
    assert_eq!(filtered.command.id, "projects.inspect");
    assert_eq!(filtered.params["query"], "ÉDiT");
    assert_eq!(filtered.params["bin_id"], id);
    #[derive(Parser)]
    struct AssetsCli {
        #[command(subcommand)]
        command: Assets,
    }
    let directory = tempfile::tempdir().unwrap();
    let filter_path = directory.path().join("filter.json");
    let criteria = json!({
        "conditions":[{"field":"name","operator":"equals","text":"نمای اصلی"}],
        "match_all":true,"case_sensitive":true,
    });
    std::fs::write(&filter_path, serde_json::to_vec(&criteria).unwrap()).unwrap();
    let advanced = AssetsCli::try_parse_from([
        "test",
        "query",
        "--project",
        id,
        "--revision",
        "3",
        "--bin",
        id,
        "--filter",
        filter_path.to_str().unwrap(),
    ])
    .unwrap();
    let advanced = prepare(Command::Assets(advanced.command)).unwrap();
    assert_eq!(
        advanced.command.id,
        nw_domain::projects::asset_query::COMMAND
    );
    assert_eq!(advanced.project.as_ref().unwrap().id, id);
    assert_eq!(advanced.params["bin_id"], id);
    assert_eq!(advanced.params["revision"], "3");
    assert_eq!(advanced.params["filter"], criteria);
    assert!(advanced.params.get("project_id").is_none());
    #[derive(Parser)]
    struct ClipCli {
        #[command(subcommand)]
        command: Clips,
    }
    let crop = ClipCli::try_parse_from([
        "test",
        "add-crop",
        "--project",
        id,
        "--expected-revision",
        "4",
        "--clip",
        id,
        "--left-basis-points",
        "2500",
        "--top-basis-points",
        "1250",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "crop-1",
    ])
    .unwrap();
    let crop = prepare(Command::Clips(crop.command)).unwrap();
    assert_eq!(crop.command.id, "effects.add");
    assert_eq!(
        crop.params,
        json!({
            "clip_id":id, "effect":{"capability_id":"nw.video.mask.crop","bypass":false,
                "margins":{"left_basis_points":2500,"top_basis_points":1250,"right_basis_points":0,"bottom_basis_points":0}},
        })
    );
    let transform = ClipCli::try_parse_from([
        "test",
        "add-transform",
        "--project",
        id,
        "--expected-revision",
        "4",
        "--clip",
        id,
        "--rotation",
        "clockwise-90",
        "--vertical-basis-points",
        "-1250",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "transform-1",
    ])
    .unwrap();
    let transform = prepare(Command::Clips(transform.command)).unwrap();
    assert_eq!(transform.command.id, "effects.add");
    assert_eq!(
        transform.params,
        json!({
            "clip_id":id, "effect":{"capability_id":"nw.video.geometry.transform","bypass":false,
                "placement":{"rotation":"clockwise_90","horizontal_basis_points":0,"vertical_basis_points":-1250}},
        })
    );
    let monochrome = ClipCli::try_parse_from([
        "test",
        "add-monochrome",
        "--project",
        id,
        "--expected-revision",
        "4",
        "--clip",
        id,
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "monochrome-1",
    ])
    .unwrap();
    let monochrome = prepare(Command::Clips(monochrome.command)).unwrap();
    assert_eq!(monochrome.command.id, "effects.add");
    assert_eq!(
        monochrome.params,
        json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.monochrome",
            "method":"luminance_matrix","signal_domain":"srgb8","bypass":false}})
    );
    let extract = |high| {
        ClipCli::try_parse_from([
            "test",
            "add-luma-range",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--low-luma",
            "90",
            "--high-luma",
            high,
            "--softness-basis-points",
            "5000",
            "--invert",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "extract-1",
        ])
        .unwrap()
        .command
    };
    assert!(prepare(Command::Clips(extract("90"))).is_err());
    let extract = prepare(Command::Clips(extract("160"))).unwrap();
    assert_eq!(extract.command.id, "effects.add");
    assert_eq!(
        extract.params,
        json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.luma_range_visualizer",
            "signal_domain":"srgb8","bypass":false,
            "settings":{"low_luma":90,"high_luma":160,"softness_basis_points":5000,"invert":true}}})
    );
    let posterize = |levels| {
        ClipCli::try_parse_from([
            "test",
            "add-posterize",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--levels",
            levels,
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "posterize-1",
        ])
    };
    assert!(posterize("1").is_err());
    assert!(posterize("256").is_err());
    let posterize = prepare(Command::Clips(posterize("7").unwrap().command)).unwrap();
    assert_eq!(posterize.command.id, "effects.add");
    assert_eq!(
        posterize.params,
        json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.posterize",
            "signal_domain":"rgb8","levels":7,"bypass":false}})
    );
    let gamma = |exponent| {
        ClipCli::try_parse_from([
            "test",
            "add-gamma",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--exponent-tenths",
            exponent,
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "gamma-1",
        ])
    };
    assert!(gamma("0").is_err());
    assert!(gamma("29").is_err());
    let gamma = prepare(Command::Clips(gamma("20").unwrap().command)).unwrap();
    assert_eq!(gamma.command.id, "effects.add");
    assert_eq!(
        gamma.params,
        json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.gamma",
            "signal_domain":"rgb8","exponent_tenths":20,"bypass":false}})
    );
    let levels = |midpoint| {
        ClipCli::try_parse_from([
            "test",
            "add-levels",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--input-black",
            "20",
            "--input-white",
            "200",
            "--output-black",
            "12",
            "--output-white",
            "230",
            "--gamma-hundredths",
            midpoint,
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "levels-1",
        ])
    };
    assert!(levels("9").is_err());
    assert!(levels("1001").is_err());
    let levels = prepare(Command::Clips(levels("200").unwrap().command)).unwrap();
    assert_eq!(levels.command.id, "effects.add");
    assert_eq!(
        levels.params,
        json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.levels",
            "signal_domain":"rgb8","bypass":false,
            "settings":{"input_black":20,"input_white":200,"output_black":12,
                "output_white":230,"gamma_hundredths":200}}})
    );
    let tint = |black_rgb| {
        ClipCli::try_parse_from([
            "test",
            "add-tint",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--black-rgb",
            black_rgb,
            "--white-rgb",
            "E0C0A0",
            "--amount-basis-points",
            "2500",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "tint-1",
        ])
    };
    assert!(tint("1020").is_err());
    assert!(tint("GG2040").is_err());
    let tint = prepare(Command::Clips(tint("102040").unwrap().command)).unwrap();
    assert_eq!(tint.command.id, "effects.add");
    assert_eq!(
        tint.params,
        json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.two_color_tint",
            "bypass":false,"settings":{"black_rgb":[16,32,64],"white_rgb":[224,192,160],
                "amount_basis_points":2500}}})
    );
    let matrix = |red| {
        ClipCli::try_parse_from([
            "test",
            "add-channel-mix",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--red",
            red,
            "--green=-10000,10000,0,-500",
            "--blue",
            "0,0,20000,-2500",
            "--monochrome",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "channel-mix-1",
        ])
    };
    assert!(matrix("5000,3500,1500").is_err());
    assert!(prepare(Command::Clips(matrix("20001,0,0,0").unwrap().command)).is_err());
    let matrix = prepare(Command::Clips(
        matrix("5000,3500,1500,1250").unwrap().command,
    ))
    .unwrap();
    assert_eq!(matrix.command.id, "effects.add");
    assert_eq!(
        matrix.params,
        json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.channel_matrix",
            "signal_domain":"rgb8","bypass":false,
            "settings":{"red":[5000,3500,1500,1250],"green":[-10000,10000,0,-500],
                "blue":[0,0,20000,-2500],"monochrome":true}}})
    );
    let arithmetic = |verb: &str, operation: &str, operands: &str, extra: &[&str]| {
        ClipCli::try_parse_from(
            [
                "test",
                verb,
                "--project",
                id,
                "--expected-revision",
                "4",
                "--clip",
                id,
                "--operation",
                operation,
                "--operands-rgb",
                operands,
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "arithmetic-1",
            ]
            .into_iter()
            .chain(extra.iter().copied()),
        )
    };
    let add_verb = "add-channel-arithmetic";
    let update_verb = "update-channel-arithmetic";
    for (flag, wire) in [
        ("and", "and"),
        ("or", "or"),
        ("xor", "xor"),
        ("add", "add"),
        ("subtract", "subtract"),
        ("difference", "difference"),
        ("min", "min"),
        ("max", "max"),
        ("block-above", "block_above"),
        ("block-below", "block_below"),
        ("slice", "slice"),
        ("multiply", "multiply"),
        ("screen", "screen"),
    ] {
        let parsed = arithmetic(add_verb, flag, "0,128,255", &[]).unwrap();
        let added = prepare(Command::Clips(parsed.command)).unwrap();
        assert_eq!(added.command.id, "effects.add");
        assert_eq!(
            added.params,
            json!({"clip_id":id,"effect":{
                "capability_id":"nw.video.channels.arithmetic","signal_domain":"rgb8",
                "operation":wire,"operands_rgb":[0,128,255],"overflow":"clip","bypass":false
            }})
        );
    }
    assert!(arithmetic(add_verb, "wrap", "0,128,255", &[]).is_err());
    for rejected in ["0,1", "0,1,2,3", "0,,2", "0,2,256", "-1,2,3", "0,1,2.5"] {
        assert!(arithmetic(add_verb, "xor", rejected, &[]).is_err());
    }
    assert!(arithmetic(update_verb, "xor", "0,1,2", &[]).is_err());
    let effect_id = "123e4567-e89b-42d3-a456-426614174001";
    let key = json!({"id":id,"source_time":{"num":"1","den":"2"},"enabled":false});
    let key_text = key.to_string();
    let update = arithmetic(
        update_verb,
        "block-below",
        "13,23,199",
        &[
            "--effect",
            effect_id,
            "--index",
            "2",
            "--bypass",
            "--enable-key",
            &key_text,
        ],
    )
    .unwrap();
    let update = prepare(Command::Clips(update.command)).unwrap();
    assert_eq!(update.command.id, "effects.update");
    assert_eq!(update.replay_scope.as_deref(), Some("retained-scope"));
    assert_eq!(update.idempotency_key.as_deref(), Some("arithmetic-1"));
    assert_eq!(
        update
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("4")
    );
    assert_eq!(
        update.params,
        json!({"clip_id":id,"effect_id":effect_id,"index":2,"effect":{
            "capability_id":"nw.video.channels.arithmetic","signal_domain":"rgb8",
            "operation":"block_below","operands_rgb":[13,23,199],"overflow":"clip",
            "bypass":true,"enable_keys":[key]
        }})
    );
    let same_slot = arithmetic(update_verb, "xor", "0,1,2", &["--effect", effect_id]).unwrap();
    assert!(prepare(Command::Clips(same_slot.command)).unwrap().params["index"].is_null());
    let bad_guid = arithmetic(update_verb, "xor", "0,1,2", &["--effect", "effect"]).unwrap();
    assert!(prepare(Command::Clips(bad_guid.command)).is_err());
    let bad_key = arithmetic(add_verb, "xor", "0,1,2", &["--enable-key", "{}"]).unwrap();
    assert!(prepare(Command::Clips(bad_key.command)).is_err());

    let make_move = || {
        ClipCli::try_parse_from([
            "test",
            "move",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--delta",
            "-1/4",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "same-move",
        ])
        .unwrap()
        .command
    };
    let moved = prepare(Command::Clips(make_move())).unwrap();
    let retry = prepare(Command::Clips(make_move())).unwrap();
    assert_eq!(moved.structural_digest(), retry.structural_digest());
    assert_eq!(moved.request_id, retry.request_id);
    assert_eq!(
        moved.project.as_ref().unwrap().expected_revision.as_deref(),
        Some("4")
    );
    assert_eq!(moved.params["delta"], json!({"num":"-1","den":"4"}));
    projects::verify_move_destination();
    let listed = ProjectCli::try_parse_from([
        "test",
        "list",
        "--limit",
        "64",
        "--replace-snapshot",
        "old-ticket",
    ])
    .unwrap();
    let listed = prepare(Command::Projects(listed.command)).unwrap();
    assert_eq!(listed.command.id, "projects.list");
    assert_eq!(
        listed.params,
        json!({"limit":64,"cursor":null,"replace_snapshot":"old-ticket"})
    );
    assert!(listed.project.is_none());
    assert!(listed.replay_scope.is_none() && listed.idempotency_key.is_none());
    let continued = ProjectCli::try_parse_from([
        "test",
        "list",
        "--limit",
        "1",
        "--cursor",
        "retained-cursor",
    ])
    .unwrap();
    assert_eq!(
        prepare(Command::Projects(continued.command))
            .unwrap()
            .params,
        json!({"limit":1,"cursor":"retained-cursor","replace_snapshot":null})
    );
    assert!(
        ProjectCli::try_parse_from([
            "test",
            "list",
            "--cursor",
            "retained-cursor",
            "--replace-snapshot",
            "old-ticket",
        ])
        .is_err()
    );
    assert!(ProjectCli::try_parse_from(["test", "list", "--project", id]).is_err());
    let partner = "22222222-2222-4222-8222-222222222222";
    let make_link = || {
        ClipCli::try_parse_from([
            "test",
            "link",
            "--project",
            id,
            "--expected-revision",
            "5",
            "--clip",
            id,
            "--clip",
            partner,
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "same-link",
            "--request-id",
            "supplied-link-request",
        ])
        .unwrap()
        .command
    };
    let linked = prepare(Command::Clips(make_link())).unwrap();
    let retry = prepare(Command::Clips(make_link())).unwrap();
    assert_eq!(linked.command.id, "clips.link");
    assert_eq!(linked.command.version, 1);
    assert_eq!(linked.project.as_ref().unwrap().id, id);
    assert_eq!(
        linked
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("5")
    );
    assert_eq!(
        linked.params,
        json!({"clip_ids":[id,partner],"link_policy":"expand"})
    );
    assert_eq!(linked.request_id, "supplied-link-request");
    assert_eq!(linked.replay_scope.as_deref(), Some("retained-scope"));
    assert_eq!(linked.idempotency_key.as_deref(), Some("same-link"));
    assert_eq!(linked.request_id, retry.request_id);
    assert_eq!(linked.structural_digest(), retry.structural_digest());
    assert!(
        ClipCli::try_parse_from([
            "test",
            "link",
            "--project",
            id,
            "--expected-revision",
            "5",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "no-clip",
        ])
        .is_err()
    );

    let make_unlink = || {
        ClipCli::try_parse_from([
            "test",
            "unlink",
            "--project",
            id,
            "--expected-revision",
            "6",
            "--clip",
            id,
            "--clip",
            partner,
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "same-unlink",
            "--request-id",
            "supplied-unlink-request",
        ])
        .unwrap()
        .command
    };
    let unlinked = prepare(Command::Clips(make_unlink())).unwrap();
    let retry = prepare(Command::Clips(make_unlink())).unwrap();
    assert_eq!(unlinked.command.id, "clips.unlink");
    assert_eq!(unlinked.command.version, 1);
    assert_eq!(unlinked.project.as_ref().unwrap().id, id);
    assert_eq!(
        unlinked
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("6")
    );
    assert_eq!(
        unlinked.params,
        json!({"clip_ids":[id,partner],"link_policy":"expand"})
    );
    assert_eq!(unlinked.request_id, "supplied-unlink-request");
    assert_eq!(unlinked.replay_scope.as_deref(), Some("retained-scope"));
    assert_eq!(unlinked.idempotency_key.as_deref(), Some("same-unlink"));
    assert_eq!(unlinked.request_id, retry.request_id);
    assert_eq!(unlinked.structural_digest(), retry.structural_digest());
    assert_ne!(unlinked.structural_digest(), linked.structural_digest());
    assert!(
        ClipCli::try_parse_from([
            "test",
            "unlink",
            "--project",
            id,
            "--expected-revision",
            "6",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "no-unlink-clip",
        ])
        .is_err()
    );
    verify_inline_destinations(id);
    verify_scene_and_cut_cli(id);
    super::preview_export::tests::verify_preview_destinations();
}

fn verify_picture_attribute_cli() {
    use clap::Parser;
    #[derive(Parser)]
    struct ClipCli {
        #[command(subcommand)]
        command: Clips,
    }
    let project = "11111111-1111-4111-8111-111111111111";
    let source = "22222222-2222-4222-8222-222222222222";
    let clip = "33333333-3333-4333-8333-333333333333";
    let first = "44444444-4444-4444-8444-444444444444";
    let second = "55555555-5555-4555-8555-555555555555";
    let captured = json!({"schema_version":1,"project_id":project,"sequence_id":project,
        "source_revision":"4","clip_ids":[source],"linked_clip_ids":[source],
        "timeline_span":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
        "clipboard_digest":"ab".repeat(32)});
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("clipboard.json");
    std::fs::write(&path, serde_json::to_vec(&captured).unwrap()).unwrap();
    let prepared = |revision: &str, effect: &str| {
        let command = ClipCli::try_parse_from([
            "test",
            "paste-picture-effects",
            "--project",
            project,
            "--expected-revision",
            revision,
            "--clipboard",
            path.to_str().unwrap(),
            "--clip",
            clip,
            "--effect",
            first,
            "--effect",
            effect,
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "paste-effects",
        ])
        .unwrap()
        .command;
        prepare(Command::Clips(command))
    };
    let request = prepared("4", second).unwrap();
    assert_eq!(request.command.id, "clips.attributes.apply");
    assert_eq!(
        request.project.unwrap().expected_revision.as_deref(),
        Some("4")
    );
    assert_eq!(
        request.params,
        json!({"source":captured,"target_clip_id":clip,"effect_ids":[first,second]})
    );
    assert_eq!(request.idempotency_key.as_deref(), Some("paste-effects"));
    assert!(prepared("4", first).is_err());
    assert!(prepared("5", second).is_err());
    assert!(prepared("4", "bad-effect").is_err());
}
