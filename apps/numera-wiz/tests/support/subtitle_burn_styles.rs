use super::{Cli, accepted};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) async fn rejects_styled_cues(
    components: &Path,
    directory: &Path,
    cli: &Cli,
    scope: &str,
    picture: &Path,
    picture_asset: &Value,
) -> Vec<Value> {
    let mut cases = Vec::new();
    for (kind, body) in [
        ("external", "<FoNT face=\"DejaVu Serif\">سلام دنیا</FoNT>"),
        ("embedded", "{note\n \\fnDejaVu Serif}سلام دنیا"),
    ] {
        let srt = directory.join(format!("styled-{kind}.srt"));
        std::fs::write(
            &srt,
            format!("1\n00:00:00,000 --> 00:00:00,950\n{body}\n\n"),
        )
        .unwrap();
        let (asset, subtitle) = if kind == "embedded" {
            let input = directory.join("styled-embedded.mkv");
            let arguments = [
                "-v",
                "error",
                "-i",
                picture.to_str().unwrap(),
                "-i",
                srt.to_str().unwrap(),
                "-map",
                "0:v:0",
                "-map",
                "1:s:0",
                "-c",
                "copy",
                input.to_str().unwrap(),
            ]
            .map(str::to_owned);
            nw_platform::process::run(
                &components.join("ffmpeg"),
                &arguments,
                Duration::from_secs(30),
                4096,
                CancellationToken::new(),
            )
            .await
            .unwrap();
            let asset = accepted(
                cli,
                scope,
                "register-styled-embedded",
                "assets.register",
                json!({"path":input}),
            )
            .await;
            (asset, json!({"kind":"embedded","stream_index":1}))
        } else {
            let captions = accepted(
                cli,
                scope,
                "register-styled-external",
                "assets.register",
                json!({"path":srt}),
            )
            .await;
            (
                picture_asset.clone(),
                json!({"kind":"external","asset_id":captions["id"]}),
            )
        };
        let output = directory.join(format!("refused-styled-{kind}.mkv"));
        let plan = cli.query("subtitles.burn", json!({
            "asset_id":asset["id"],"video_stream":0,"output":output,"subtitle":subtitle,
            "audio":{"kind":"none"},"color":{"kind":"preserve_sdr"},"quality":"lossless_ffv1"
        })).await;
        let job = accepted(
            cli,
            scope,
            &format!("reject-styled-{kind}"),
            "jobs.submit",
            json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        )
        .await;
        let result = cli.completed(job["job_id"].as_str().unwrap()).await;
        assert_eq!(result["state"], "failed", "{result}");
        assert_eq!(
            result["error"]["code"], "SUBTITLE_STYLE_UNSUPPORTED",
            "{result}"
        );
        assert!(!output.exists() && result["artifact"].is_null(), "{result}");
        cases.push(json!({"subtitle_source":kind,"inline_font_override_refused":true}));
    }
    cases
}
