use super::super::{Cli, accepted};
use super::{ffmpeg, independent_average, source_pixels};
use nw_domain::projects;
use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

pub(super) async fn prove(components: &Path, scratch: &Path) -> (Vec<Value>, Vec<Value>) {
    let input = source_pixels(64, 48, false);
    let raw = scratch.join("blur-step.rgba");
    std::fs::write(&raw, input.repeat(3)).unwrap();
    let original = scratch.join("blur-source.mkv");
    ffmpeg(
        components,
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
            "64x48",
            "-framerate",
            "4",
            "-i",
            raw.to_str().unwrap(),
            "-c:v",
            "ffv1",
            "-threads",
            "1",
            "-pix_fmt",
            "bgra",
            original.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let cli = Cli {
        data: scratch.join("owner"),
        components: components.into(),
        request_timeout: Duration::from_secs(60),
    };
    let issued = cli.query("access.replay_scope.create", json!({})).await;
    let scope = issued["replay_scope"].as_str().unwrap();
    let project = accepted(
        &cli,
        scope,
        "blur-project",
        "projects.create",
        json!({"name":"Blur edge"}),
    )
    .await;
    let project = project["project_id"].as_str().unwrap();
    let sequence = human(
        &cli,
        &[
            "sequences",
            "create",
            "--project",
            project,
            "--expected-revision",
            "0",
            "--name",
            "Blur edge",
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4",
            "--video-track",
            "Picture",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "blur-sequence",
        ],
    )
    .await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let track = sequence["created"]["tracks"][0]["id"].as_str().unwrap();
    let placed = human(
        &cli,
        &[
            "assets",
            "import-and-place",
            "--project",
            project,
            "--expected-revision",
            "1",
            "--path",
            original.to_str().unwrap(),
            "--sequence",
            sequence_id,
            "--track",
            track,
            "--stream-index",
            "0",
            "--source-start",
            "0",
            "--source-end",
            "3/4",
            "--at",
            "0",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "blur-place",
        ],
    )
    .await;
    let clip = placed["created"]["clip_ids"][0].as_str().unwrap();
    let before = enable_key(1, "0", "1", false);
    let on = enable_key(2, "1", "4", true);
    let after = enable_key(3, "1", "2", false);
    let effect = human(
        &cli,
        &[
            "clips",
            "add-box-blur",
            "--project",
            project,
            "--expected-revision",
            "2",
            "--clip",
            clip,
            "--strength",
            "medium",
            "--enable-key",
            &before,
            "--enable-key",
            &on,
            "--enable-key",
            &after,
            "--replay-scope",
            scope,
            "--idempotency-key",
            "blur-effect",
        ],
    )
    .await;
    assert_eq!(effect["revision"], "3");
    assert!(effect["created"]["effect_id"].is_string());
    let mut evidence = Vec::new();
    for (index, time) in ["0", "1/4", "1/2"].into_iter().enumerate() {
        let still = scratch.join(format!("blur-{index}.png"));
        let (saved, frame) = decoded_still(
            &cli,
            components,
            &still,
            [project, sequence_id, "3", time],
            input.len(),
        )
        .await;
        if index == 1 {
            independent_average(&input, &frame, 64, 5);
        } else {
            assert!(
                frame == input,
                "The disabled source-clock hold changed the frame"
            );
        }
        evidence.push(json!({"at":time,"enabled":index==1,
            "encoded_sha256":saved["metadata"]["encoded_sha256"],
            "decoded_sha256":projects::hash(&frame)}));
    }
    let arithmetic = human(
        &cli,
        &[
            "clips",
            "add-channel-arithmetic",
            "--project",
            project,
            "--expected-revision",
            "3",
            "--clip",
            clip,
            "--operation",
            "xor",
            "--operands-rgb",
            "128,15,255",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "arithmetic-add",
        ],
    )
    .await;
    assert_eq!(arithmetic["revision"], "4");
    let arithmetic_id = arithmetic["created"]["effect_id"].as_str().unwrap();
    let (xor_receipt, xor) = decoded_still(
        &cli,
        components,
        &scratch.join("arithmetic-xor.png"),
        [project, sequence_id, "4", "0"],
        input.len(),
    )
    .await;
    let expected_xor = input
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [r ^ 128, g ^ 15, b ^ 255, a])
        .collect::<Vec<_>>();
    assert_eq!(xor, expected_xor);

    let mut bridge = cli.command();
    bridge.args(["bridge", "--native-owner"]);
    let sdk = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let changed = sdk!(
        sdk,
        "effects.update",
        json!({"clip_id":clip, "effect_id":arithmetic_id, "effect":{
            "capability_id":"nw.video.channels.arithmetic", "signal_domain":"rgb8",
            "operation":"block_below", "operands_rgb":[11,24,90], "overflow":"clip", "bypass":false
        }}),
        json!({"request_id":"arithmetic-update", "replay_scope":scope,
            "idempotency_key":"arithmetic-update", "project":{"id":project,"expected_revision":"4"}})
    );
    sdk.cancel().await.unwrap();
    assert_eq!(changed["ok"], true, "{changed}");
    assert_eq!(changed["request_id"], "arithmetic-update");
    assert_eq!(changed["result"]["revision"], "5");
    assert_eq!(changed["result"]["created"]["effect_id"], arithmetic_id);
    let mcp_receipt = changed["receipt_id"].as_str().unwrap();
    assert!(!mcp_receipt.is_empty());
    let (block_receipt, block) = decoded_still(
        &cli,
        components,
        &scratch.join("arithmetic-block-below.png"),
        [project, sequence_id, "5", "0"],
        input.len(),
    )
    .await;
    let expected_block = input
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| {
            [
                r * u8::from(r >= 11),
                g * u8::from(g >= 24),
                b * u8::from(b >= 90),
                a,
            ]
        })
        .collect::<Vec<_>>();
    assert_eq!(block, expected_block);
    (
        evidence,
        vec![
            json!({"operation":"xor","surface":"cli","revision":"4",
                "encoded_sha256":xor_receipt["metadata"]["encoded_sha256"],
                "decoded_sha256":projects::hash(&xor)}),
            json!({"operation":"block_below","surface":"stdio_mcp","revision":"5",
                "receipt_id":mcp_receipt,
                "encoded_sha256":block_receipt["metadata"]["encoded_sha256"],
                "decoded_sha256":projects::hash(&block)}),
        ],
    )
}

async fn decoded_still(
    cli: &Cli,
    components: &Path,
    still: &Path,
    [project, sequence, revision, time]: [&str; 4],
    max: usize,
) -> (Value, Vec<u8>) {
    let saved = human(
        cli,
        &[
            "timeline",
            "export-frame",
            "--project",
            project,
            "--sequence",
            sequence,
            "--revision",
            revision,
            "--at",
            time,
            "--out",
            still.to_str().unwrap(),
        ],
    )
    .await;
    assert_eq!(saved["metadata"]["width"], 64);
    assert_eq!(saved["metadata"]["height"], 48);
    let frame = ffmpeg(
        components,
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-i",
            still.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        max,
    )
    .await;
    (saved, frame)
}

async fn human(cli: &Cli, arguments: &[&str]) -> Value {
    let (response, exit) = cli.human(arguments).await;
    assert_eq!(exit, 0, "{response}");
    assert_eq!(response["ok"], true, "{response}");
    response["result"].clone()
}

fn enable_key(suffix: u8, numerator: &str, denominator: &str, enabled: bool) -> String {
    json!({
        "id": format!("00000000-0000-4000-8000-0000000000{suffix:02}"),
        "source_time":{"num":numerator,"den":denominator}, "enabled":enabled,
    })
    .to_string()
}
