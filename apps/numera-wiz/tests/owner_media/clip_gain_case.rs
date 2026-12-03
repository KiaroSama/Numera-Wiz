//! Verify one audio occurrence through the CLI and both official MCP transports.
use super::*;
use nw_domain::projects::clip_gain::COMMAND;
use rmcp::{RoleClient, service::RunningService};

pub(super) async fn sdk(
    peer: &RunningService<RoleClient, ()>,
    scope: &str,
    project: &str,
    sequence: &str,
    track: &str,
    asset: &str,
    tag: &str,
) -> Value {
    let placed = call!(
        peer,
        "clips.place",
        json!({
            "sequence_id":sequence,"track_id":track,
            "source":{"kind":"registered","asset_id":asset,"stream_index":1},
            "source_range":{"start":{"num":"1","den":"4"},"end":{"num":"3","den":"4"}},
            "sequence_start":{"num":"0","den":"1"},"collision":"reject"
        }),
        json!({"project":{"id":project,"expected_revision":"3"},"replay_scope":scope,
            "idempotency_key":format!("gain-place-{tag}")})
    );
    assert_eq!(placed["revision"], "4");
    let clip = &placed["created"]["clip_ids"][0];
    let set = call!(
        peer,
        COMMAND,
        json!({"clip_ids":[clip],"mode":"set","value_centidb":-2000}),
        json!({"project":{"id":project,"expected_revision":"4"},"replay_scope":scope,
            "idempotency_key":format!("gain-set-{tag}")})
    );
    assert_eq!(set["revision"], "5");
    assert_eq!(set["changed_ids"], json!([clip]));

    let arguments = rmcp::object!({
        "params":{"clip_ids":[clip],"mode":"adjust","value_centidb":300},
        "context":{"project":{"id":project,"expected_revision":"5"},"replay_scope":scope,
            "idempotency_key":format!("gain-adjust-{tag}")}
    });
    let mut receipts = Vec::new();
    for _ in 0..2 {
        let request = CallToolRequestParams::new(COMMAND).with_arguments(arguments.clone());
        let response = tokio::time::timeout(Duration::from_secs(15), peer.call_tool(request))
            .await
            .unwrap()
            .unwrap();
        let body = serde_json::to_value(response).unwrap();
        let response = &body["structuredContent"];
        assert_eq!(response["ok"], true, "{body}");
        assert_eq!(response["result"]["revision"], "6");
        assert_eq!(response["result"]["changed_ids"], json!([clip]));
        assert!(response["receipt_id"].is_string());
        receipts.push(response["receipt_id"].clone());
    }
    assert_eq!(receipts[0], receipts[1]);
    let inspected = call!(
        peer,
        "projects.inspect",
        json!({"projection":"entity","entity_id":clip,"revision":"6"}),
        json!({"project":{"id":project}})
    );
    readback(&inspected["entity"], track, &placed["created"]["source_id"])
}

pub(super) async fn cli(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    track: &str,
    asset: &str,
) -> Value {
    let (placed, status) = cli
        .human(&[
            "clips",
            "place",
            "--project",
            project,
            "--expected-revision",
            "3",
            "--sequence",
            sequence,
            "--track",
            track,
            "--asset",
            asset,
            "--stream-index",
            "1",
            "--source-start",
            "1/4",
            "--source-end",
            "3/4",
            "--sequence-start",
            "0",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "gain-place-cli",
        ])
        .await;
    assert_eq!(status, 0, "{placed}");
    assert_eq!(placed["result"]["revision"], "4");
    let clip = placed["result"]["created"]["clip_ids"][0].as_str().unwrap();
    for (expected, mode, value, key, revision) in [
        ("4", "set", "-2000", "gain-set-cli", "5"),
        ("5", "adjust", "300", "gain-adjust-cli", "6"),
    ] {
        let (edited, status) = cli
            .human(&[
                "clips",
                "gain",
                "--project",
                project,
                "--expected-revision",
                expected,
                "--clip",
                clip,
                "--mode",
                mode,
                "--centidb",
                value,
                "--replay-scope",
                scope,
                "--idempotency-key",
                key,
            ])
            .await;
        assert_eq!(status, 0, "{edited}");
        assert_eq!(edited["result"]["revision"], revision);
        assert_eq!(edited["result"]["changed_ids"], json!([clip]));
        assert!(edited["receipt_id"].is_string());
    }
    let (inspected, status) = cli
        .human(&[
            "projects",
            "inspect",
            "--project",
            project,
            "--projection",
            "entity",
            "--entity",
            clip,
            "--revision",
            "6",
        ])
        .await;
    assert_eq!(status, 0, "{inspected}");
    readback(
        &inspected["result"]["entity"],
        track,
        &placed["result"]["created"]["source_id"],
    )
}

fn readback(entity: &Value, track: &str, source: &Value) -> Value {
    assert_eq!(entity["track_id"], track);
    assert_eq!(&entity["source_id"], source);
    let observed = json!({
        "gain_centidb":entity["gain_centidb"],
        "sequence_start":entity["sequence_start"],
        "source_range":entity["source_range"],
        "duration":entity["duration"]
    });
    assert_eq!(
        observed,
        json!({
            "gain_centidb":-1700,"sequence_start":{"num":"0","den":"1"},
            "source_range":{"start":{"num":"1","den":"4"},"end":{"num":"3","den":"4"}},
            "duration":{"num":"1","den":"2"}
        })
    );
    observed
}
