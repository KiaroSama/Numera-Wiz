//! Verify physical Matroska track and attachment order against the pinned components.

use super::{Cli, accepted, packets, succeeded};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

async fn run(components: &Path, tool: &str, args: &[&str], bound: usize) -> Vec<u8> {
    nw_platform::process::run(
        &components.join(tool),
        &args.iter().copied().map(str::to_owned).collect::<Vec<_>>(),
        Duration::from_secs(30),
        bound,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

async fn probe(components: &Path, path: &Path) -> Value {
    let bytes = run(
        components,
        "ffprobe",
        &[
            "-v",
            "error",
            "-show_streams",
            "-show_chapters",
            "-show_format",
            "-show_data_hash",
            "sha256",
            "-of",
            "json",
            path.to_str().unwrap(),
        ],
        64 * 1024,
    )
    .await;
    serde_json::from_slice(&bytes).unwrap()
}

pub(super) async fn verify(parent: &Path, picture: &Path, audio: &Path, captions: &Path) -> Value {
    let components = PathBuf::from(std::env::var_os("NW_CAPTION_COMPONENTS").unwrap());
    let root = parent.join("font-track-addition");
    std::fs::create_dir(&root).unwrap();
    let font = components.parent().unwrap().join("fonts/DejaVuSans.ttf");
    let font_bytes = std::fs::read(&font).unwrap();
    let chapters = root.join("chapters.ffmetadata");
    std::fs::write(
        &chapters,
        concat!(
            ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=550\ntitle=آغاز\n",
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART=550\nEND=1000\ntitle=Chapter 2\n",
        ),
    )
    .unwrap();
    let source = root.join("with-font.mkv");
    run(
        &components,
        "ffmpeg",
        &[
            "-v",
            "error",
            "-nostdin",
            "-copyts",
            "-i",
            picture.to_str().unwrap(),
            "-f",
            "ffmetadata",
            "-i",
            chapters.to_str().unwrap(),
            "-map",
            "0",
            "-map_metadata",
            "0",
            "-map_chapters",
            "1",
            "-c",
            "copy",
            "-attach",
            font.to_str().unwrap(),
            "-metadata:s:3",
            "filename=آزمایش.ttf",
            "-metadata:s:3",
            "mimetype=application/x-truetype-font",
            "-metadata:s:3",
            "title=Original subtitle font",
            source.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let scope = scope["replay_scope"].as_str().unwrap();
    let source_asset = accepted(
        &cli,
        scope,
        "font-primary",
        "assets.register",
        json!({"path":source}),
    )
    .await;
    let audio_asset = accepted(
        &cli,
        scope,
        "font-audio",
        "assets.register",
        json!({"path":audio}),
    )
    .await;
    let caption_asset = accepted(
        &cli,
        scope,
        "font-caption",
        "assets.register",
        json!({"path":captions}),
    )
    .await;
    let output = root.join("appended.mkv");
    let params = json!({"target":source_asset["id"],"output":output,"conversion":"forbid","additions":[
        {"asset_id":audio_asset["id"],"selector":{"kind":"explicit","tracks":[{"stream_index":2,"title":"Appended sound"}]}},
        {"asset_id":caption_asset["id"],"selector":{"kind":"all"}}
    ]});
    let plan = cli.query("streams.add", params.clone()).await;
    let document = root.join("font-append.json");
    std::fs::write(&document, serde_json::to_vec(&params).unwrap()).unwrap();
    let (typed, code) = cli
        .human(&["streams", "add", "--file", document.to_str().unwrap()])
        .await;
    assert_eq!(code, 0, "{typed}");
    assert_eq!(typed["result"]["hash"], plan["hash"]);
    assert_eq!(plan["added_tracks"][0]["first_output_index"], 3);
    assert_eq!(plan["added_tracks"][1]["first_output_index"], 4);
    assert_eq!(plan["resolution"]["outcomes"][3]["source_index"], 3);
    assert_eq!(plan["resolution"]["outcomes"][3]["output_index"], 5);

    let job = accepted(
        &cli,
        scope,
        "run-font-append",
        "jobs.submit",
        json!({
            "plan_id":plan["id"],"plan_hash":plan["hash"],
        }),
    )
    .await;
    succeeded(&cli, &job).await;
    let before = probe(&cli.components, &source).await;
    let after = probe(&cli.components, &output).await;
    assert_eq!(after["streams"].as_array().unwrap().len(), 6);
    assert_eq!(after["streams"][3]["tags"]["title"], "Appended sound");
    assert_eq!(after["streams"][4]["codec_name"], "subrip");
    assert_eq!(before["chapters"].as_array().unwrap().len(), 2);
    assert_eq!(before["chapters"][0]["tags"]["title"], "آغاز");
    assert_eq!(before["chapters"], after["chapters"]);
    assert_eq!(before["format"]["tags"], after["format"]["tags"]);
    let mut font_stream = before["streams"][3].clone();
    assert_eq!(font_stream["codec_name"], "ttf");
    let font_hash = format!("SHA256:{}", hex::encode(Sha256::digest(&font_bytes)));
    assert_eq!(font_stream["extradata_hash"], font_hash);
    font_stream["index"] = json!(5);
    assert_eq!(font_stream, after["streams"][5]);
    let dumped = run(
        &cli.components,
        "ffmpeg",
        &[
            "-v",
            "error",
            "-nostdin",
            "-dump_attachment:5",
            "pipe:1",
            "-i",
            output.to_str().unwrap(),
            "-map",
            "0:0",
            "-c",
            "copy",
            "-frames:v",
            "0",
            "-f",
            "null",
            "pipe:2",
        ],
        font_bytes.len() + 1,
    )
    .await;
    assert_eq!(dumped, font_bytes);

    let originals = packets(&cli.components, &source).await;
    let additions = packets(&cli.components, audio).await;
    let subtitles = packets(&cli.components, captions).await;
    let rendered = packets(&cli.components, &output).await;
    for (index, expected) in [
        &originals[&0],
        &originals[&1],
        &originals[&2],
        &additions[&2],
        &subtitles[&0],
    ]
    .into_iter()
    .enumerate()
    {
        let expected = expected
            .iter()
            .cloned()
            .map(|mut packet| {
                packet["stream_index"] = json!(index);
                packet
            })
            .collect::<Vec<_>>();
        assert_eq!(rendered[&(index as u64)], expected);
    }
    assert!(!rendered.contains_key(&5));
    json!({"job":job["job_id"],"font_output_index":5,"font_sha256":font_hash,
        "chapter_times_and_unicode_titles_verified":true,"timed_packets_verified":true})
}
