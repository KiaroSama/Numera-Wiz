use super::super::{Cli, accepted};
use super::{ffmpeg, independent_average, source_pixels};
use nw_domain::projects;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

pub(super) async fn prove(components: &Path, scratch: &Path) -> Vec<Value> {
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
        let saved = human(
            &cli,
            &[
                "timeline",
                "export-frame",
                "--project",
                project,
                "--sequence",
                sequence_id,
                "--revision",
                "3",
                "--at",
                time,
                "--out",
                still.to_str().unwrap(),
            ],
        )
        .await;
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
        assert_eq!(saved["metadata"]["width"], 64);
        assert_eq!(saved["metadata"]["height"], 48);
        evidence.push(json!({"at":time,"enabled":index==1,
            "encoded_sha256":saved["metadata"]["encoded_sha256"],
            "decoded_sha256":projects::hash(&frame)}));
    }
    evidence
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
