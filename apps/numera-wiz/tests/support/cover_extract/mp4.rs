//! Check MP4 cover bytes, original stream roles, and the same CLI and MCP delivery.
use super::{Cli, Peer, assert_rejected, check_images, ffmpeg};
use crate::fixture;
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use std::path::Path;

pub(super) async fn exercise(
    cli: &Cli,
    mcp: &Peer,
    replay_scope: &str,
    parent: &Path,
    [png, jpeg, large]: [&Path; 3],
    originals: &[Vec<u8>],
) -> Value {
    let root = parent.join("mp4");
    std::fs::create_dir(&root).unwrap();
    let source = root.join("cover-فهرست.mp4");
    ffmpeg(
        &cli.components,
        &[
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=48x32:rate=2:duration=1",
            "-i",
            png.to_str().unwrap(),
            "-i",
            jpeg.to_str().unwrap(),
            "-i",
            large.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-map",
            "1:v:0",
            "-map",
            "2:v:0",
            "-map",
            "3:v:0",
            "-c:v:0",
            "mjpeg",
            "-threads:v:0",
            "1",
            "-c:v:1",
            "copy",
            "-c:v:2",
            "copy",
            "-c:v:3",
            "copy",
            "-disposition:v:1",
            "attached_pic",
            "-disposition:v:2",
            "attached_pic",
            "-disposition:v:3",
            "attached_pic",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
            source.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let original = std::fs::read(&source).unwrap();
    let observed = fixture::probe(&cli.components, &source).await;
    assert_eq!(observed["format"]["format_name"], "mov,mp4,m4a,3gp,3g2,mj2");
    assert_eq!(observed["streams"].as_array().unwrap().len(), 4);
    for (index, codec, attached) in [
        (0, "mjpeg", 0),
        (1, "png", 1),
        (2, "mjpeg", 1),
        (3, "png", 1),
    ] {
        let stream = &observed["streams"][index];
        assert_eq!(stream["index"], index);
        assert_eq!(stream["codec_name"], codec);
        assert_eq!(stream["disposition"]["attached_pic"], attached);
    }
    let asset = call!(
        mcp,
        "assets.register",
        json!({"path":source}),
        json!({
            "replay_scope":replay_scope,"idempotency_key":"register-mp4-attachment-fixture"
        })
    );
    let id = asset["id"].as_str().unwrap();
    let images = check_images(cli, mcp, id, &source, &root, originals).await;
    assert_rejected(cli, id, 0, "COVER_UNSUPPORTED").await;
    assert_rejected(cli, id, 3, "RESOURCE_LIMIT").await;
    assert_eq!(std::fs::read(&source).unwrap(), original);
    json!({"images":images,"timed_mjpeg_rejected":true,"oversized_image_rejected":true,
        "original_bytes_unchanged":true,"cli_and_mcp_identical":true})
}
