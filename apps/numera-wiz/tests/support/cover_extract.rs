//! Exercise original cover extraction through the human CLI and canonical MCP query.

#[path = "cover_extract/mp4.rs"]
mod mp4;

use super::{Cli, Peer, accepted, packets};
use nw_domain::{commands::Request, cover_extract::COMMAND, projects::hash};
use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

async fn ffmpeg(bin: &Path, args: &[&str], bound: usize) -> Vec<u8> {
    nw_platform::process::run(
        &bin.join("ffmpeg"),
        &args.iter().copied().map(str::to_owned).collect::<Vec<_>>(),
        Duration::from_secs(30),
        bound,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

pub(super) async fn journey(parent: &Path) -> Value {
    let components = PathBuf::from(std::env::var_os("NW_CAPTION_COMPONENTS").unwrap());
    let root = parent.join("cover-extract");
    std::fs::create_dir(&root).unwrap();
    let png = root.join("cover-آغاز.png");
    let jpeg = root.join("cover.jpg");
    let large = root.join("large.png");
    let note = root.join("note.txt");
    let media = root.join("attached-covers.mkv");
    let mut originals = Vec::new();
    for (path, codec, pattern, extra) in [
        (&png, "png", "testsrc2=size=32x32:rate=1", &[][..]),
        (&jpeg, "mjpeg", "testsrc2=size=32x32:rate=1", &[][..]),
        (
            &large,
            "png",
            "testsrc2=size=224x224:rate=1",
            &["-compression_level", "0"][..],
        ),
    ] {
        let mut args = vec![
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            pattern,
            "-frames:v",
            "1",
            "-c:v",
            codec,
            "-threads:v",
            "1",
        ];
        args.extend_from_slice(extra);
        args.extend(["-f", "image2pipe", "pipe:1"]);
        let bytes = ffmpeg(&components, &args, 256 * 1024).await;
        std::fs::write(path, &bytes).unwrap();
        originals.push(bytes);
    }
    assert!(originals[2].len() > nw_domain::cover_extract::MAX_INLINE_BYTES);
    std::fs::write(&note, b"Ordinary attachment outside the cover route.\n").unwrap();
    ffmpeg(
        &components,
        &[
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=48x32:rate=2",
            "-frames:v",
            "2",
            "-c:v",
            "ffv1",
            "-threads:v",
            "1",
            "-attach",
            png.to_str().unwrap(),
            "-metadata:s:1",
            "mimetype=image/png",
            "-attach",
            jpeg.to_str().unwrap(),
            "-metadata:s:2",
            "mimetype=image/jpeg",
            "-attach",
            large.to_str().unwrap(),
            "-metadata:s:3",
            "mimetype=image/png",
            "-attach",
            note.to_str().unwrap(),
            "-metadata:s:4",
            "mimetype=text/plain",
            "-f",
            "matroska",
            media.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let original_source = std::fs::read(&media).unwrap();
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    accepted(
        &cli,
        scope["replay_scope"].as_str().unwrap(),
        "cover-profile",
        "access.profiles.put",
        json!({"name":"cover-operator","expected_revision":null,"enabled":true,
            "mode":"operate","owned_object_access":true,
            "allowed_command_ids":["access.replay_scope.create","assets.register",COMMAND],
            "object_grants":[],"read_roots":[root],"write_roots":[]}),
    )
    .await;
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", "cover-operator"]);
    let mcp = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let scope = call!(mcp, "access.replay_scope.create", json!({}), json!({}));
    let asset = call!(
        mcp,
        "assets.register",
        json!({"path":media}),
        json!({"replay_scope":scope["replay_scope"],"idempotency_key":"register-attachment-fixture"})
    );
    let id = asset["id"].as_str().unwrap();
    let images = check_images(&cli, &mcp, id, &media, &root, &originals).await;
    let mp4_facts = mp4::exercise(
        &cli,
        &mcp,
        scope["replay_scope"].as_str().unwrap(),
        &root,
        [&png, &jpeg, &large],
        &originals,
    )
    .await;
    mcp.cancel().await.unwrap();

    for (index, code) in [
        (0, "COVER_UNSUPPORTED"),
        (4, "COVER_UNSUPPORTED"),
        (3, "RESOURCE_LIMIT"),
    ] {
        assert_rejected(&cli, id, index, code).await;
    }
    assert_eq!(std::fs::read(&media).unwrap(), original_source);
    let mut changed_source = original_source;
    changed_source.push(0);
    std::fs::write(&media, changed_source).unwrap();
    let rejected = cli
        .raw(&Request::query(
            COMMAND,
            json!({"asset_id":id,"stream_index":1}),
        ))
        .await;
    assert_eq!(rejected["ok"], false, "{rejected}");
    assert_eq!(rejected["error"]["code"], "SOURCE_CHANGED", "{rejected}");

    json!({"images":images,"expected_absolute_indices":[1,2],"timed_video_rejected":true,
        "oversized_image_rejected":true,"ordinary_attachment_rejected":true,
        "original_bytes_unchanged":true,"changed_original_rejected":true,"cli_and_mcp_identical":true,
        "mp4":mp4_facts})
}

async fn check_images(
    cli: &Cli,
    mcp: &Peer,
    id: &str,
    source: &Path,
    root: &Path,
    originals: &[Vec<u8>],
) -> Vec<Value> {
    let physical = packets(&cli.components, source).await;
    let source_digest = hash(&std::fs::read(source).unwrap());
    let mut images = Vec::new();
    for (index, extension, expected) in [(1, "png", &originals[0]), (2, "jpg", &originals[1])] {
        let output = root.join(format!("original.{extension}"));
        let index_text = index.to_string();
        let (reply, status) = cli
            .human(&[
                "media",
                "extract-cover",
                "--asset",
                id,
                "--stream-index",
                &index_text,
                "--out",
                output.to_str().unwrap(),
            ])
            .await;
        assert_eq!(status, 0, "{reply}");
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(&std::fs::read(output).unwrap(), expected);
        let digest = hash(expected);
        assert_eq!(physical[&index].len(), 1);
        assert_eq!(physical[&index][0]["data_hash"], format!("SHA256:{digest}"));
        let selection = json!({"asset_id":id,"stream_index":index});
        let sdk = call!(mcp, COMMAND, selection, json!({}));
        let image = &reply["result"];
        assert_eq!(&sdk, image);
        assert_eq!(image["selection"], selection);
        assert_eq!(image["encoded_sha256"], digest);
        assert_eq!(image["source_sha256"], source_digest);
        assert_eq!(
            image["component_sha256"],
            hash(&std::fs::read(cli.components.join("ffmpeg")).unwrap())
        );
        images.push(json!({"index":index,"bytes":expected.len(),"sha256":digest}));
    }
    images
}

async fn assert_rejected(cli: &Cli, asset_id: &str, stream_index: u32, code: &str) {
    let params = json!({"asset_id":asset_id,"stream_index":stream_index});
    let rejected = cli.raw(&Request::query(COMMAND, params)).await;
    assert_eq!(rejected["ok"], false, "{rejected}");
    assert_eq!(rejected["error"]["code"], code, "{rejected}");
}
