//! Measure one independently known stereo mix through CLI and both SDK adapters.
use super::*;
use nw_domain::projects::mix_peak::COMMAND;
use rmcp::{RoleClient, service::RunningService};
use std::path::Path;
use tokio_util::sync::CancellationToken;

const PROFILE: &str = "mix-peak-review";

async fn cli_call(cli: &Cli, args: &[&str]) -> Value {
    let mut scoped = vec!["--access-profile", PROFILE];
    scoped.extend_from_slice(args);
    let (response, status) = cli.human(&scoped).await;
    assert_eq!(status, 0, "{}: {response}", args[0]);
    assert_eq!(response["ok"], true);
    response
}

async fn original(cli: &Cli, path: &Path, label: &str, pair: [i16; 2], scope: &str) -> String {
    let wave = path.join(format!("{label}.wav"));
    let original = path.join(format!("{label}.mkv"));
    project_render::write_constant_stereo(&wave, pair);
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-i",
        wave.to_str().unwrap(),
        "-map",
        "0:a:0",
        "-c:a",
        "copy",
        "-f",
        "matroska",
        original.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &cli.components.join("ffmpeg"),
        &args,
        Duration::from_secs(10),
        1024,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let response = cli_call(
        cli,
        &[
            "assets",
            "register",
            original.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            label,
        ],
    )
    .await;
    response["result"]["id"].as_str().unwrap().to_owned()
}

async fn sdk_call(peer: &RunningService<RoleClient, ()>, project: &str, params: &Value) -> Value {
    let args = rmcp::object!({"params":params,"context":{"project":{"id":project}}});
    let result = peer
        .call_tool(CallToolRequestParams::new(COMMAND).with_arguments(args))
        .await
        .unwrap();
    serde_json::to_value(result).unwrap()["structuredContent"].clone()
}

pub(super) async fn verify(cli: &Cli, root: &Path, owner_scope: &str, port: u16) -> String {
    let sources = root.join("mix peak sources");
    std::fs::create_dir(&sources).unwrap();
    let profile = cli.mutation(owner_scope, "create-mix-peak-profile", "access.profiles.put", json!({
        "name":PROFILE,"expected_revision":null,"enabled":true,"mode":"operate",
        "owned_object_access":true,"object_grants":[],"read_roots":[sources],"write_roots":[],
        "allowed_command_ids":["access.replay_scope.create","assets.register","projects.create",
            "sequences.create","clips.place","mixer.set_track_gain","projects.inspect",COMMAND]
    })).await;
    assert_eq!(profile["ok"], true, "{profile}");
    let scope = cli_call(cli, &["access", "replay-scope", "create", "--json"]).await;
    let scope = scope["result"]["replay_scope"].as_str().unwrap();
    let a = original(cli, &sources, "mix-peak-A", [8192, -4096], scope).await;
    let b = original(cli, &sources, "mix-peak-B", [-4096, 8192], scope).await;
    let project = cli_call(
        cli,
        &[
            "projects",
            "create",
            "--name",
            "Overlapping stereo peak",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "peak-project",
        ],
    )
    .await;
    let project = project["result"]["project_id"].as_str().unwrap();
    let sequence = cli_call(
        cli,
        &[
            "sequences",
            "create",
            "--project",
            project,
            "--expected-revision",
            "0",
            "--name",
            "Stereo mix",
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4",
            "--audio-layout",
            "stereo",
            "--audio-track",
            "First",
            "--audio-track",
            "Second",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "peak-sequence",
        ],
    )
    .await;
    let created = &sequence["result"]["created"];
    let sequence = created["sequence_id"].as_str().unwrap();
    let tracks = [0, 1].map(|index| created["tracks"][index]["id"].as_str().unwrap());
    for (revision, asset, track, key) in [
        ("1", &a, tracks[0], "peak-first"),
        ("2", &b, tracks[1], "peak-second"),
    ] {
        cli_call(
            cli,
            &[
                "clips",
                "place",
                "--project",
                project,
                "--expected-revision",
                revision,
                "--sequence",
                sequence,
                "--track",
                track,
                "--asset",
                asset,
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
                key,
            ],
        )
        .await;
    }
    cli_call(
        cli,
        &[
            "tracks",
            "set-gain",
            tracks[1],
            "--centidb",
            "-602",
            "--project",
            project,
            "--expected-revision",
            "3",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "peak-gain",
        ],
    )
    .await;
    let before = cli_call(
        cli,
        &[
            "projects",
            "inspect",
            "--project",
            project,
            "--projection",
            "summary",
        ],
    )
    .await;
    let observed = cli_call(
        cli,
        &[
            "timeline",
            "mix-peak-review",
            "--project",
            project,
            "--sequence",
            sequence,
            "--revision",
            "4",
            "--start",
            "0",
            "--end",
            "1",
            "--target-centidbfs",
            "-602",
        ],
    )
    .await;
    let params = json!({"sequence_id":sequence,"revision":"4",
        "range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},"target_centidbfs":-602});
    let result = &observed["result"];
    assert!(observed.get("receipt_id").is_none_or(Value::is_null));
    assert_eq!(result["project_id"], project);
    assert_eq!(result["sequence_id"], sequence);
    assert_eq!(result["revision"], "4");
    assert_eq!(result["sample_rate"], 48000);
    assert_eq!(result["samples_per_channel"], 48000);
    assert_eq!(
        result["original_peak"],
        json!({"kind":"finite","micro_db":-14540175})
    );
    assert_eq!(
        result["prediction"],
        json!({"gain_centidb":852,
        "measured_peak":{"kind":"finite","micro_db":-6020070}})
    );

    let local = project_topology::official_stdio(cli, PROFILE).await;
    let response = sdk_call(&local, project, &params).await;
    assert_eq!(response["ok"], true, "{response}");
    assert!(response.get("receipt_id").is_none_or(Value::is_null));
    assert_eq!(&response["result"], result);
    let mut stale = params.clone();
    stale["revision"] = json!("3");
    assert_eq!(
        sdk_call(&local, project, &stale).await["error"]["code"],
        "STALE_REVISION"
    );
    local.cancel().await.unwrap();

    let token_file = root.join("auth/mix-peak-token");
    let port_text = port.to_string();
    let (_, status) = cli
        .human(&[
            "access",
            "tokens",
            "issue",
            "--for-access-profile",
            PROFILE,
            "--port",
            &port_text,
            "--out",
            token_file.to_str().unwrap(),
            "--json",
        ])
        .await;
    assert_eq!(status, 0, "Mix peak credential issue failed");
    let token =
        String::from_utf8(nw_platform::security::read_private(&token_file, 256).unwrap()).unwrap();
    let remote =
        project_topology::official_http(port, &token, rmcp::ClientLifecycleMode::Initialize).await;
    let response = sdk_call(&remote, project, &params).await;
    assert_eq!(response["ok"], true, "{response}");
    assert!(response.get("receipt_id").is_none_or(Value::is_null));
    assert_eq!(&response["result"], result);
    let mut quiet = params;
    quiet["range"] = json!({"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}});
    let response = sdk_call(&remote, project, &quiet).await;
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(
        response["result"]["original_peak"],
        json!({"kind":"silence"})
    );
    assert_eq!(response["result"]["samples_per_channel"], 48000);
    assert!(response["result"]["prediction"].is_null());
    remote.cancel().await.unwrap();
    let after = cli_call(
        cli,
        &[
            "projects",
            "inspect",
            "--project",
            project,
            "--projection",
            "summary",
        ],
    )
    .await;
    for field in ["project_id", "revision", "history"] {
        assert_eq!(before["result"][field], after["result"][field]);
    }
    token
}
