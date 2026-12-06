//! Compare the actual Matroska cover bytes and original streams after a reviewed write.
#[path = "cover_add/mp4.rs"]
pub(super) mod mp4;

use super::{Cli, accepted, packets, succeeded};
use nw_domain::{commands::Request, cover_add::COMMAND, projects::hash};
use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub(super) async fn run(components: &Path, tool: &str, args: &[&str], bound: usize) -> Vec<u8> {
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

pub(super) async fn probe(components: &Path, path: &Path) -> Value {
    serde_json::from_slice(
        &run(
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
        .await,
    )
    .unwrap()
}

pub(super) async fn journey(parent: &Path) -> Value {
    let components = PathBuf::from(std::env::var_os("NW_CAPTION_COMPONENTS").unwrap());
    let root = parent.join("cover-add");
    std::fs::create_dir(&root).unwrap();
    let source = root.join("source-with-font.mkv");
    let chapters = root.join("chapters.ffmetadata");
    std::fs::write(
        &chapters,
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=آغاز\n",
    )
    .unwrap();
    let font = components.parent().unwrap().join("fonts/DejaVuSans.ttf");
    run(
        &components,
        "ffmpeg",
        &[
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:rate=8:duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=660:sample_rate=48000:duration=1",
            "-f",
            "ffmetadata",
            "-i",
            chapters.to_str().unwrap(),
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map_chapters",
            "2",
            "-c:v",
            "ffv1",
            "-c:a",
            "pcm_s16le",
            "-metadata",
            "title=Preserve original",
            "-attach",
            font.to_str().unwrap(),
            "-metadata:s:2",
            "mimetype=application/x-truetype-font",
            "-metadata:s:2",
            "title=Original font",
            "-f",
            "matroska",
            source.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let original_bytes = std::fs::read(&source).unwrap();
    let original = probe(&components, &source).await;
    let original_packets = packets(&components, &source).await;
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let scope = scope["replay_scope"].as_str().unwrap();
    let profile = "matroska-cover-adder";
    accepted(
        &cli,
        scope,
        "matroska-cover-add-profile",
        "access.profiles.put",
        json!({
            "name":profile,"expected_revision":null,"enabled":true,"mode":"operate",
            "owned_object_access":true,"object_grants":[],
            "allowed_command_ids":["access.replay_scope.create","assets.register",COMMAND],
            "read_roots":[root],"write_roots":[root]
        }),
    )
    .await;
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", profile]);
    let mcp = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let mcp_scope = call!(mcp, "access.replay_scope.create", json!({}), json!({}));
    let primary = call!(
        mcp,
        "assets.register",
        json!({"path":source}),
        json!({"replay_scope":mcp_scope["replay_scope"],"idempotency_key":"cover-add-primary"})
    );
    let id = primary["id"].as_str().unwrap();
    let mut cases = Vec::new();
    for (codec, extension, mime) in [("png", "png", "image/png"), ("mjpeg", "jpg", "image/jpeg")] {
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
        let artifact = root.join(format!("with-cover-{extension}.mkv"));
        let registered = call!(
            mcp,
            "assets.register",
            json!({"path":image}),
            json!({
                "replay_scope":mcp_scope["replay_scope"],
                "idempotency_key":format!("register-cover-{extension}")
            })
        );
        let registered = registered["id"].as_str().unwrap();
        let params = json!({"asset_id":id,"image_asset_id":registered,"output":artifact});
        let sdk = call!(mcp, COMMAND, params, json!({}));
        let (typed, code) = cli
            .human(&[
                "media",
                "add-cover",
                "--asset",
                id,
                "--image",
                registered,
                "--out",
                artifact.to_str().unwrap(),
            ])
            .await;
        assert_eq!(code, 0, "{typed}");
        let plan = &typed["result"];
        assert_eq!(plan["hash"], sdk["hash"]);
        assert_eq!(plan["cover_add"], sdk["cover_add"]);
        assert_eq!(plan["cover_add"]["output_index"], 3);
        assert_eq!(plan["cover_add"]["image_sha256"], digest);
        assert!(!artifact.exists());
        let job = accepted(
            &cli,
            scope,
            &format!("attach-cover-{extension}"),
            "jobs.submit",
            json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        )
        .await;
        succeeded(&cli, &job).await;
        let result = probe(&cli.components, &artifact).await;
        assert_eq!(result["streams"].as_array().unwrap().len(), 4);
        assert_eq!(result["streams"][2], original["streams"][2]);
        assert_eq!(result["chapters"], original["chapters"]);
        assert_eq!(result["chapters"][0]["tags"]["title"], "آغاز");
        assert_eq!(result["format"]["tags"], original["format"]["tags"]);
        assert_eq!(result["streams"][3]["disposition"]["attached_pic"], 1);
        assert_eq!(result["streams"][3]["codec_name"], codec);
        assert_eq!(
            result["streams"][3]["tags"]["filename"],
            format!("cover.{extension}")
        );
        assert_eq!(result["streams"][3]["tags"]["mimetype"], mime);
        let mut written = packets(&cli.components, &artifact).await;
        let cover = written.remove(&3).unwrap();
        assert_eq!(written, original_packets);
        assert_eq!(cover.len(), 1);
        assert_eq!(cover[0]["data_hash"], format!("SHA256:{digest}"));
        let extracted = run(
            &cli.components,
            "ffmpeg",
            &[
                "-v",
                "error",
                "-nostdin",
                "-i",
                artifact.to_str().unwrap(),
                "-map",
                "0:3",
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
        assert_eq!(std::fs::read(&image).unwrap(), bytes);
        assert_eq!(std::fs::read(&source).unwrap(), original_bytes);
        let already_covered = accepted(
            &cli,
            scope,
            &format!("existing-cover-{extension}"),
            "assets.register",
            json!({"path":artifact}),
        )
        .await;
        let duplicate = root.join(format!("disallowed-{extension}.mkv"));
        let rejected = cli.raw(&Request::query(COMMAND, json!({"asset_id":already_covered["id"],"image_asset_id":registered,"output":duplicate}))).await;
        assert_eq!(rejected["error"]["code"], "COVER_UNSUPPORTED", "{rejected}");
        assert!(!duplicate.exists());
        if extension == "png" {
            let stale_output = root.join("stale-source.mkv");
            let stale = cli
                .query(
                    COMMAND,
                    json!({"asset_id":id,"image_asset_id":registered,"output":stale_output}),
                )
                .await;
            let mut changed = bytes.clone();
            let object = nw_platform::files::source_object(&image).unwrap();
            *changed.last_mut().unwrap() ^= 1;
            std::fs::write(&image, &changed).unwrap();
            assert_eq!(nw_platform::files::source_object(&image).unwrap(), object);
            assert_eq!(std::fs::metadata(&image).unwrap().len(), bytes.len() as u64);
            let rejected = cli
                .raw(&Request::query(
                    COMMAND,
                    json!({"asset_id":id,"image_asset_id":registered,"output":stale_output}),
                ))
                .await;
            assert_eq!(rejected["error"]["code"], "SOURCE_CHANGED", "{rejected}");
            assert!(rejected["result"].is_null(), "{rejected}");
            assert_eq!(std::fs::read(&image).unwrap(), changed);
            assert_eq!(nw_platform::files::source_object(&image).unwrap(), object);
            let rejected = cli
                .mutation(
                    scope,
                    "reject-stale-cover",
                    "jobs.submit",
                    json!({"plan_id":stale["id"],"plan_hash":stale["hash"]}),
                )
                .await;
            assert_eq!(rejected["error"]["code"], "SOURCE_CHANGED", "{rejected}");
            assert!(rejected["receipt_id"].is_null());
            assert!(!stale_output.exists());
        }
        cases.push(json!({"cover":extension,"sha256":digest,"job":job["job_id"],"original_packets_chapters_and_font_preserved":true}));
    }
    mcp.cancel().await.unwrap();
    json!(cases)
}
