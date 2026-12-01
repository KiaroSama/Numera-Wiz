//! Verify lossless MP4 cover addition at the typed CLI, scoped plan and container boundaries.
use super::{
    COMMAND, Cli, Request, ServiceExt, TokioChildProcess, accepted, hash, packets, probe, run,
    succeeded,
};
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

async fn original(components: &Path, path: &Path, audio: bool, timescale: &str) {
    let mut args = vec![
        "-v",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=128x72:rate=30000/1001:duration=1",
    ];
    if audio {
        args.extend([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=340:sample_rate=48000:duration=1",
        ]);
    }
    args.extend([
        "-map",
        "0:v:0",
        "-c:v",
        "libx264",
        "-preset",
        "medium",
        "-profile:v",
        "high",
        "-g",
        "15",
        "-bf",
        "2",
        "-threads:v",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_range",
        "tv",
        "-metadata:s:v:0",
        "language=eng",
        "-metadata:s:v:0",
        "handler_name=Picture Original",
        "-disposition:0",
        "default",
        "-metadata",
        "title=آزمون Cover",
        "-metadata",
        "artist=Fixture artist",
        "-metadata",
        "comment=Retain these exact container tags",
        "-metadata",
        "date=2024",
        "-metadata",
        "creation_time=2024-01-02T03:04:05Z",
        "-video_track_timescale",
        timescale,
    ]);
    if audio {
        args.extend([
            "-map",
            "1:a:0",
            "-c:a",
            "aac",
            "-b:a",
            "96k",
            "-ac",
            "2",
            "-metadata:s:a:0",
            "language=fas",
            "-metadata:s:a:0",
            "handler_name=Sound Original",
            "-disposition:1",
            "default",
        ]);
    }
    args.extend(["-f", "mp4", path.to_str().unwrap()]);
    run(components, "ffmpeg", &args, 4096).await;
}

pub(crate) async fn journey(parent: &Path) -> Value {
    let components = PathBuf::from(std::env::var_os("NW_CAPTION_COMPONENTS").unwrap());
    let root = parent.join("mp4-cover-add");
    std::fs::create_dir(&root).unwrap();
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let owner_scope = scope["replay_scope"].as_str().unwrap();
    accepted(&cli, owner_scope, "mp4-cover-profile", "access.profiles.put", json!({
        "name":"mp4-cover-editor","expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,
        "allowed_command_ids":["access.replay_scope.create","assets.register",COMMAND],
        "object_grants":[],"read_roots":[root],"write_roots":[root]
    })).await;
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", "mp4-cover-editor"]);
    let mcp = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let scope = call!(mcp, "access.replay_scope.create", json!({}), json!({}));
    let mut cases = Vec::new();
    for (codec, extension, audio, clock) in [
        ("png", "png", true, "1000"),
        ("mjpeg", "jpg", false, "30000"),
    ] {
        let source = root.join(format!("آغاز-{extension}.mp4"));
        original(&cli.components, &source, audio, clock).await;
        let original_bytes = std::fs::read(&source).unwrap();
        let original_probe = probe(&cli.components, &source).await;
        let original_packets = packets(&cli.components, &source).await;
        assert_eq!(
            original_probe["streams"][0]["time_base"],
            format!("1/{clock}")
        );
        assert!(
            original_packets[&0]
                .iter()
                .any(|row| row["dts"].as_i64().is_some_and(|ticks| ticks < 0))
        );
        assert!(
            original_packets[&0]
                .windows(2)
                .any(|pair| pair[0]["pts"].as_i64().unwrap() > pair[1]["pts"].as_i64().unwrap())
        );
        if audio {
            assert!(original_packets[&1].iter().any(|row| {
                row["side_data_list"].as_array().is_some_and(|values| {
                    values
                        .iter()
                        .any(|item| item["side_data_type"] == "Skip Samples")
                })
            }));
        }
        let image = root.join(format!("جلد.{extension}"));
        let bytes = run(
            &cli.components,
            "ffmpeg",
            &[
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=32x32:rate=1",
                "-frames:v",
                "1",
                "-threads:v",
                "1",
                "-c:v",
                codec,
                "-f",
                "image2pipe",
                "pipe:1",
            ],
            64 * 1024,
        )
        .await;
        std::fs::write(&image, &bytes).unwrap();
        let digest = hash(&bytes);
        let primary = call!(
            mcp,
            "assets.register",
            json!({"path":source}),
            json!({
                "replay_scope":scope["replay_scope"],"idempotency_key":format!("mp4-cover-source-{extension}")
            })
        );
        let registered = call!(
            mcp,
            "assets.register",
            json!({"path":image}),
            json!({
                "replay_scope":scope["replay_scope"],"idempotency_key":format!("mp4-cover-image-{extension}")
            })
        );
        let id = primary["id"].as_str().unwrap();
        let image_id = registered["id"].as_str().unwrap();
        let dest = root.join(format!("attached-{extension}.mp4"));
        let params = json!({"asset_id":id,"image_asset_id":image_id,"output":dest});
        let sdk = call!(mcp, COMMAND, params, json!({}));
        let (typed, code) = cli
            .human(&[
                "media",
                "add-cover",
                "--asset",
                id,
                "--image",
                image_id,
                "--out",
                dest.to_str().unwrap(),
            ])
            .await;
        assert_eq!(code, 0, "{typed}");
        let review = &typed["result"];
        assert_eq!(review["hash"], sdk["hash"]);
        assert_eq!(review["cover_add"], sdk["cover_add"]);
        let index = 1 + usize::from(audio);
        assert_eq!(
            review["cover_add"]["output_index"].as_u64(),
            Some(index as u64)
        );
        assert_eq!(review["cover_add"]["image_sha256"], digest);
        assert!(review["cover_add"].get("filename").is_none());
        assert!(review["cover_add"].get("mime_type").is_none());
        assert!(!dest.exists());
        let job = accepted(
            &cli,
            owner_scope,
            &format!("mp4-attach-{extension}"),
            "jobs.submit",
            json!({
                "plan_id":review["id"],"plan_hash":review["hash"]
            }),
        )
        .await;
        succeeded(&cli, &job).await;
        let result = probe(&cli.components, &dest).await;
        let rows = result["streams"].as_array().unwrap();
        assert_eq!(rows.len(), index + 1);
        assert_eq!(
            &rows[..index],
            original_probe["streams"].as_array().unwrap().as_slice()
        );
        assert_eq!(result["format"]["tags"], original_probe["format"]["tags"]);
        assert_eq!(result["chapters"], original_probe["chapters"]);
        assert_eq!(rows[index]["codec_name"], codec);
        assert_eq!(rows[index]["disposition"]["attached_pic"], 1);
        assert!(
            rows[index]["tags"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        );
        let mut written = packets(&cli.components, &dest).await;
        let picture = written.remove(&(index as u64)).unwrap();
        assert_eq!(written, original_packets);
        assert_eq!(picture.len(), 1);
        assert_eq!(picture[0]["data_hash"], format!("SHA256:{digest}"));
        let map = format!("0:{index}");
        let extracted = run(
            &cli.components,
            "ffmpeg",
            &[
                "-v",
                "error",
                "-nostdin",
                "-i",
                dest.to_str().unwrap(),
                "-map",
                &map,
                "-c",
                "copy",
                "-f",
                "image2pipe",
                "pipe:1",
            ],
            64 * 1024,
        )
        .await;
        assert_eq!(extracted, bytes);
        assert_eq!(std::fs::read(&source).unwrap(), original_bytes);
        assert_eq!(std::fs::read(&image).unwrap(), bytes);
        let with_cover = accepted(
            &cli,
            owner_scope,
            &format!("mp4-result-{extension}"),
            "assets.register",
            json!({"path":dest}),
        )
        .await;
        let second = root.join(format!("duplicate-{extension}.mp4"));
        let rejected = cli
            .raw(&Request::query(
                COMMAND,
                json!({"asset_id":with_cover["id"],"image_asset_id":image_id,"output":second}),
            ))
            .await;
        assert_eq!(rejected["error"]["code"], "COVER_UNSUPPORTED", "{rejected}");
        for (command, image) in [("cover.remove", false), ("cover.replace", true)] {
            let mut input =
                json!({"asset_id":with_cover["id"],"stream_index":index,"output":second});
            if image {
                input["image_asset_id"] = json!(image_id);
            }
            let rejected = cli.raw(&Request::query(command, input)).await;
            assert_eq!(rejected["error"]["code"], "COVER_UNSUPPORTED", "{rejected}");
        }
        assert!(!second.exists());
        cases.push(json!({"cover":extension,"output_stream":index,"image_sha256":digest,"video_timescale":clock,
            "original_packet_records_exact":true,"original_stream_records_exact":true,"tags_exact":true,"job":job["job_id"]}));
    }
    mcp.cancel().await.unwrap();
    json!({"cases":cases,"duplicate_refused":true,"mp4_cover_edits_refused":true,"scoped_mcp_and_cli_match":true})
}
