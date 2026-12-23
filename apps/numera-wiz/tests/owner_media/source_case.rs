//! Validate CLI source registration, access grants and configured copy review.
use super::*;

pub(super) struct RegisteredSource {
    pub(super) response: Value,
    pub(super) asset: Value,
    pub(super) intent_file: PathBuf,
}

pub(super) async fn register(cli: &Cli, media: &fixture::Media, scope: &str) -> RegisteredSource {
    let (schema, exit) = cli.human(&["commands", "schema", "streams.clean"]).await;
    assert_eq!(exit, 0, "{schema}");
    let (probe, exit) = cli
        .human(&[
            "media",
            "probe",
            media.source.to_str().unwrap(),
            "--probe-timeout-seconds",
            "30",
        ])
        .await;
    assert_eq!(exit, 0, "{probe}");
    assert_eq!(probe["result"]["streams"].as_array().unwrap().len(), 3);
    assert_eq!(
        probe["result"]["probe_timeout"],
        json!({"mode":"finite","seconds":30})
    );
    let (unbounded, exit) = cli
        .human(&[
            "media",
            "probe",
            media.source.to_str().unwrap(),
            "--disable-probe-timeout",
        ])
        .await;
    assert_eq!(exit, 0, "{unbounded}");
    assert_eq!(
        unbounded["result"]["probe_timeout"],
        json!({"mode":"disabled"})
    );
    let (invalid_probe, exit) = cli
        .human(&[
            "media",
            "probe",
            media.source.to_str().unwrap(),
            "--probe-timeout-seconds",
            "0",
        ])
        .await;
    assert_eq!(exit, 2, "{invalid_probe}");
    assert_eq!(invalid_probe["error"]["code"], "VALIDATION_ERROR");
    let intent_file = media.directory.path().join("cli-intent.json");
    std::fs::write(&intent_file, serde_json::to_vec(&fixture::rules()).unwrap()).unwrap();
    let (created, status) = cli
        .human(&[
            "access",
            "profiles",
            "create",
            "--name",
            "human-setup",
            "--read-root",
            media.directory.path().to_str().unwrap(),
            "--write-root",
            media.directory.path().to_str().unwrap(),
            "--json",
        ])
        .await;
    assert_eq!(status, 0, "{created}");
    assert_eq!(created["result"]["mode"], "operate");
    assert_eq!(created["result"]["owned_object_access"], true);
    assert!(
        created["result"]["allowed_command_ids"]
            .as_array()
            .unwrap()
            .iter()
            .all(|id| !id.as_str().unwrap().starts_with("access.profiles")
                && !id.as_str().unwrap().starts_with("access.tokens"))
    );
    let (duplicate, status) = cli
        .human(&[
            "access",
            "profiles",
            "create",
            "--name",
            "human-setup",
            "--json",
        ])
        .await;
    assert_eq!(status, 4);
    assert_eq!(duplicate["error"]["code"], "OBJECT_CONFLICT");
    let grants_file = media.directory.path().join("auth/replacement-grants.json");
    let (inspected, status) = cli
        .human(&[
            "access",
            "profiles",
            "inspect",
            "--name",
            "human-setup",
            "--grants-out",
            grants_file.to_str().unwrap(),
            "--json",
        ])
        .await;
    assert_eq!(status, 0);
    assert_eq!(
        inspected["result"]["principal"],
        created["result"]["principal"]
    );
    let (denied, status) = cli
        .human(&[
            "--access-profile",
            "human-setup",
            "access",
            "profiles",
            "inspect",
            "--name",
            "human-setup",
            "--json",
        ])
        .await;
    assert_eq!(status, 5);
    assert_eq!(
        denied["error"]["code"], "PERMISSION_DENIED",
        "Scoped CLI never borrows its native bootstrap's owner authority"
    );
    let mut grants: Value = serde_json::from_slice(
        &nw_platform::security::read_private(&grants_file, 1024 * 1024).unwrap(),
    )
    .unwrap();
    grants["owned_object_access"] = json!(false);
    std::fs::write(&grants_file, serde_json::to_vec(&grants).unwrap()).unwrap();
    let (updated, status) = cli
        .human(&[
            "access",
            "profiles",
            "update",
            "--name",
            "human-setup",
            "--expected-revision",
            "1",
            "--grants-file",
            grants_file.to_str().unwrap(),
            "--json",
        ])
        .await;
    assert_eq!(status, 0, "{updated}");
    assert_eq!(updated["result"]["revision"], 2);
    assert_eq!(updated["result"]["owned_object_access"], false);
    assert_eq!(
        updated["result"]["principal"],
        created["result"]["principal"]
    );
    let (denied_probe, exit) = cli
        .human(&[
            "--access-profile",
            "human-setup",
            "media",
            "probe",
            media.source.to_str().unwrap(),
            "--disable-probe-timeout",
        ])
        .await;
    assert_eq!(exit, 5, "{denied_probe}");
    assert_eq!(denied_probe["error"]["code"], "PERMISSION_DENIED");
    let registration_args = [
        "assets",
        "register",
        media.source.to_str().unwrap(),
        "--probe-timeout-seconds",
        "30",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "register-cli",
    ];
    let (registered, exit) = cli.human(&registration_args).await;
    assert_eq!(exit, 0, "{registered}");
    let (retried, exit) = cli.human(&registration_args).await;
    assert_eq!(exit, 0, "{retried}");
    assert_eq!(registered["request_id"], retried["request_id"]);
    assert_eq!(registered["result"]["id"], retried["result"]["id"]);
    let (invalid, exit) = cli
        .raw_with_exit(&Request::query("media.probe", json!({"path":true})))
        .await;
    assert_eq!(invalid["error"]["code"], "VALIDATION_ERROR");
    assert_eq!(
        exit, 2,
        "A typed CLI validation failure retains parseable JSON and the stable usage exit"
    );
    let mut conflicting = Request::query("assets.register", json!({"path":"different-source.mkv"}));
    conflicting.replay_scope = Some(scope.to_owned());
    conflicting.idempotency_key = Some("register-cli".into());
    let (conflict, exit) = cli.raw_with_exit(&conflicting).await;
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");
    assert_eq!(
        exit, 4,
        "A durable conflict is distinguishable from a media execution failure"
    );
    assert_eq!(registered["ok"], true, "{registered}");
    let asset = registered["result"].clone();
    RegisteredSource {
        response: registered,
        asset,
        intent_file,
    }
}

pub(super) struct ConfiguredPlan {
    pub(super) declarative: Value,
    pub(super) config_plan: Value,
    pub(super) planned_output: PathBuf,
}

pub(super) async fn plan_configured_copy(
    cli: &Cli,
    config_directory: &Path,
    asset: &Value,
) -> ConfiguredPlan {
    let declarative = cli.query(
        "config.import.ffmwiz",
        json!({"source":"input_path=source.mkv\noutput_path=config-copy.mkv\noutput_format=n\nvideo_codec=copy\naudio_codec=copy\naudio_tracks=1,0\nsubtitle_tracks=none\n",
            "base_directory":config_directory,"compatibility_profile":"ffmwiz_v1"}),
    ).await;
    assert_eq!(declarative["input_valid"], true);
    let job_file = config_directory.join("copy-job.json");
    std::fs::write(&job_file, serde_json::to_vec(&declarative).unwrap()).unwrap();
    let (config_plan, exit) = cli
        .human(&[
            "jobs",
            "plan",
            "--asset",
            asset["id"].as_str().unwrap(),
            "--file",
            job_file.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{config_plan}");
    let config_plan = &config_plan["result"];
    let mut equivalent = nw_domain::mux::CleanIntent::preserving_all();
    equivalent.audio_selection.selector =
        nw_domain::mux::Selector::SourceIndices { values: vec![2, 1] };
    equivalent.audio_selection.no_match = nw_domain::mux::NoMatch::Reject;
    equivalent.audio_order = vec![2, 1];
    equivalent.subtitle_selection.selector = nw_domain::mux::Selector::None;
    let planned_output = config_directory.join("config-copy.mkv");
    let ordinary = cli
        .query(
            "streams.clean",
            json!({"asset_id":asset["id"],"intent":equivalent,"output":planned_output}),
        )
        .await;
    assert_eq!(ordinary["hash"], config_plan["hash"]);
    assert_eq!(
        config_plan["resolution"]["streams"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stream| stream["index"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [0_u64, 2, 1]
    );
    let mut incomplete = declarative["job"].clone();
    incomplete["settings"]
        .as_object_mut()
        .unwrap()
        .remove("output_path");
    let (incomplete, _) = cli
        .raw_with_exit(&Request::query(
            "jobs.plan",
            json!({"asset_id":asset["id"],"job_document":incomplete}),
        ))
        .await;
    assert_eq!(incomplete["error"]["code"], "JOB_FIELD_REQUIRED");
    assert_eq!(
        incomplete["error"]["field"],
        "job_document.settings.output_path"
    );
    assert!(!planned_output.exists());
    ConfiguredPlan {
        declarative,
        config_plan: config_plan.clone(),
        planned_output,
    }
}
