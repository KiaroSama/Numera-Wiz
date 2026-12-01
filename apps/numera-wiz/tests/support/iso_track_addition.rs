//! Exercise original-family MP4 track addition with the bundled CPU components.

use crate::{Cli, accepted, fixture, packets, succeeded};
use nw_domain::commands::Request;
use serde_json::json;
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

async fn generate(components: &Path, destination: &Path, args: &[&str]) {
    let args = ["-hide_banner", "-nostdin", "-v", "error"]
        .into_iter()
        .chain(args.iter().copied())
        .chain([destination.to_str().unwrap()])
        .map(str::to_owned)
        .collect::<Vec<_>>();
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &args,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
}

pub(super) async fn verify(parent: &Path, subtitle: &Path) {
    let components = std::path::PathBuf::from(
        std::env::var_os("NW_CAPTION_COMPONENTS")
            .expect("Hosted MP4 track addition needs the authenticated AAC-capable component"),
    );
    let root = parent.join("iso-track-addition");
    std::fs::create_dir(&root).unwrap();
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let scope = scope["replay_scope"].as_str().unwrap();
    let picture = root.join("append-original-picture.mp4");
    let audio = root.join("append-original-sound.m4a");
    generate(
        &cli.components,
        &picture,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=96x64:rate=8:duration=1",
            "-an",
            "-c:v",
            "mpeg4",
            "-q:v",
            "4",
            "-threads:v",
            "1",
            "-metadata",
            "title=Original picture",
            "-metadata:s:v:0",
            "language=und",
            "-disposition:v:0",
            "default",
        ],
    )
    .await;
    generate(
        &cli.components,
        &audio,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=700:sample_rate=48000:duration=1",
            "-vn",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-ac",
            "2",
            "-threads:a",
            "1",
            "-use_editlist",
            "0",
            "-metadata:s:a:0",
            "language=eng",
            "-disposition:a:0",
            "default",
            "-f",
            "mp4",
        ],
    )
    .await;
    let primary = accepted(
        &cli,
        scope,
        "f05-mp4-picture",
        "assets.register",
        json!({"path":picture}),
    )
    .await;
    let external = accepted(
        &cli,
        scope,
        "f05-aac-source",
        "assets.register",
        json!({"path":audio}),
    )
    .await;
    let captions = accepted(
        &cli,
        scope,
        "f05-srt-source",
        "assets.register",
        json!({"path":subtitle}),
    )
    .await;
    let refused_path = root.join("append-refused-srt.mp4");
    let (refused, _) = cli
        .raw_with_exit(&Request::query(
            "streams.add",
            json!({"target":primary["id"],"output":refused_path,"conversion":"forbid",
               "additions":[{"asset_id":captions["id"],"selector":{"kind":"all"}}]}),
        ))
        .await;
    assert_eq!(
        refused["error"]["code"], "INCOMPATIBLE_PRESERVATION",
        "{refused}"
    );
    assert!(!refused_path.exists());

    let output = root.join("append-verified-copy.mp4");
    let request = json!({"target":primary["id"],"output":output,"conversion":"forbid",
    "additions":[{"asset_id":external["id"],"selector":{"kind":"explicit","tracks":[
        {"stream_index":0,"language":"fas","title":"گفتار فارسی","disposition":["default"]}
    ]}}]});
    let review = cli.query("streams.add", request).await;
    assert_eq!(
        review["added_tracks"][0]["first_output_index"], 1,
        "{review}"
    );
    assert!(!output.exists());
    let job = accepted(
        &cli,
        scope,
        "f05-append-aac",
        "jobs.submit",
        json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
    )
    .await;
    succeeded(&cli, &job).await;
    let observed = fixture::probe(&cli.components, &output).await;
    let streams = observed["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 2);
    assert_eq!(streams[0]["codec_name"], "mpeg4");
    assert_eq!(streams[1]["codec_name"], "aac");
    assert_eq!(streams[1]["tags"]["language"], "fas");
    assert_eq!(streams[1]["disposition"]["default"], 1);
    let tags = &streams[1]["tags"];
    assert_eq!(
        tags["title"].as_str().or_else(|| tags["name"].as_str()),
        Some("گفتار فارسی")
    );

    let verified = packets(&cli.components, &output).await;
    for (index, input) in [(0, picture), (1, audio)] {
        let mut original = packets(&cli.components, &input).await.remove(&0).unwrap();
        assert!(!original.is_empty());
        for packet in &mut original {
            packet["stream_index"] = json!(index);
        }
        assert_eq!(verified[&index], original);
    }
}
