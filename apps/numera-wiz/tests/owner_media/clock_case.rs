//! Verify physical timeline pixels at signed, zero and positive original timestamps.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::preview::{FRAME_EXPORT_COMMAND, RGBA_BYTES};
use rmcp::{RoleClient, service::RunningService};
use tokio_util::sync::CancellationToken;

const PROFILE: &str = "source-clock-proof";
const EXPECTED: [u8; 4] = [0, 255, 0, 255];

fn time(num: i64, den: i64) -> Value {
    let value = nw_domain::time::Rational::new(num, den).unwrap();
    serde_json::to_value(value).unwrap()
}

async fn scoped(cli: &Cli, args: &[&str]) -> Value {
    let mut argv = vec!["--access-profile", PROFILE];
    argv.extend_from_slice(args);
    let (response, code) = cli.human(&argv).await;
    assert_eq!(code, 0, "{}: {response}", args[0]);
    assert_eq!(response["ok"], true);
    response["result"].clone()
}

async fn make_original(root: &Path, bin: &Path, offset: i64) -> PathBuf {
    let input = root.join("frames.bgra");
    if !input.exists() {
        let pixels: Vec<u8> = [
            [0, 0, 255, 255],
            [0, 255, 0, 255],
            [255, 0, 0, 255],
            [0, 0, 0, 255],
        ]
        .into_iter()
        .flat_map(|pixel| pixel.repeat(32 * 18))
        .collect();
        std::fs::write(&input, pixels).unwrap();
    }
    let path = root.join(format!("clock-{offset}.mkv"));
    let filter = format!("settb=1/1000,setpts=PTS{offset:+}");
    component(
        bin,
        &[
            "-f",
            "rawvideo",
            "-pixel_format",
            "bgra",
            "-video_size",
            "32x18",
            "-framerate",
            "4",
            "-copyts",
            "-i",
            input.to_str().unwrap(),
            "-vf",
            &filter,
            "-enc_time_base:v",
            "filter",
            "-fps_mode:v",
            "passthrough",
            "-avoid_negative_ts",
            "disabled",
            "-c:v",
            "ffv1",
            "-pix_fmt",
            "bgra",
            "-threads:v",
            "1",
            "-f",
            "matroska",
            path.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    path
}

async fn component(bin: &Path, args: &[&str], bytes: usize) -> Vec<u8> {
    let argv = ["-hide_banner", "-nostdin", "-v", "error"]
        .into_iter()
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    nw_platform::process::run(
        &bin.join("ffmpeg"),
        &argv,
        Duration::from_secs(10),
        bytes,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

async fn snapshot(
    peer: &RunningService<RoleClient, ()>,
    project: &str,
    sequence: &str,
    at: i64,
) -> Value {
    let args = rmcp::object!({
        "params":{"sequence_id":sequence,"revision":"5","at":time(at,1)},
        "context":{"project":{"id":project}}
    });
    let response = peer
        .call_tool(CallToolRequestParams::new("timeline.preview_frame").with_arguments(args))
        .await
        .unwrap();
    serde_json::to_value(response).unwrap()["structuredContent"].clone()
}

pub(super) async fn verify(
    cli: &Cli,
    media: &fixture::Media,
    owner_scope: &str,
    port: u16,
) -> String {
    let root = media.directory.path().join("physical source clocks");
    std::fs::create_dir(&root).unwrap();
    let profile = cli
        .mutation(
            owner_scope,
            "source-clock-profile",
            "access.profiles.put",
            json!({"name":PROFILE,"expected_revision":null,"enabled":true,"mode":"operate",
                "owned_object_access":true,"object_grants":[],"read_roots":[root],"write_roots":[],
                "allowed_command_ids":["access.replay_scope.create","assets.register","assets.inspect",
                    "projects.create","projects.inspect","sequences.create","clips.place",
                    "timeline.preview_frame", FRAME_EXPORT_COMMAND]}),
        )
        .await;
    assert_eq!(profile["ok"], true, "{profile}");
    let scope = scoped(cli, &["access", "replay-scope", "create", "--json"]).await;
    let scope = scope["replay_scope"].as_str().unwrap();
    let project = scoped(
        cli,
        &[
            "projects",
            "create",
            "--name",
            "Physical source clocks",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "clock-project",
        ],
    )
    .await;
    let project = project["project_id"].as_str().unwrap();
    let created = scoped(
        cli,
        &[
            "sequences",
            "create",
            "--project",
            project,
            "--expected-revision",
            "0",
            "--name",
            "Picture",
            "--width",
            "64",
            "--height",
            "36",
            "--frame-rate",
            "4",
            "--video-track",
            "Picture",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "clock-sequence",
        ],
    )
    .await;
    let sequence = created["created"]["sequence_id"].as_str().unwrap();
    let track = created["created"]["tracks"][0]["id"].as_str().unwrap();

    let mut asset_ids = Vec::new();
    for offset in [-500, 0, 750] {
        let path = make_original(&root, &media.bin, offset).await;
        let proof = fixture::probe(&media.bin, &path).await;
        assert_eq!(proof["streams"][0]["start_pts"], offset);
        assert_eq!(proof["streams"][0]["time_base"], "1/1000");
        let key = format!("clock-source-{offset}");
        let asset = scoped(
            cli,
            &[
                "assets",
                "register",
                path.to_str().unwrap(),
                "--replay-scope",
                scope,
                "--idempotency-key",
                &key,
            ],
        )
        .await;
        asset_ids.push(asset["id"].as_str().unwrap().to_owned());
    }

    let cases = [
        (-250, asset_ids[0].as_str(), "-1/4", "0", false),
        (250, asset_ids[1].as_str(), "1/4", "1/2", false),
        (1000, asset_ids[2].as_str(), "1", "5/4", false),
        (1000, asset_ids[2].as_str(), "1/4", "1/2", true),
    ];
    let mut placements = Vec::new();
    for (index, (_, asset, start, end, relative)) in cases.into_iter().enumerate() {
        let revision = (index + 1).to_string();
        let place = index.to_string();
        let key = format!("clock-place-{index}");
        let mut args = vec![
            "clips",
            "place",
            "--project",
            project,
            "--expected-revision",
            &revision,
            "--sequence",
            sequence,
            "--track",
            track,
            "--asset",
            asset,
            "--stream-index",
            "0",
            "--source-start",
            start,
            "--source-end",
            end,
            "--sequence-start",
            &place,
            "--replay-scope",
            scope,
            "--idempotency-key",
            &key,
        ];
        if relative {
            args.push("--asset-relative");
        }
        let edit = scoped(cli, &args).await;
        assert_eq!(edit["revision"], (index + 2).to_string());
        placements.push(edit["created"]["clip_ids"][0].as_str().unwrap().to_owned());
    }

    let local = project_topology::official_stdio(cli, PROFILE).await;
    let token_file = media.directory.path().join("auth/source-clock-token");
    let port_text = port.to_string();
    let (_, code) = cli
        .human(&[
            "access",
            "tokens",
            "issue",
            "--for-access-profile",
            PROFILE,
            "--port",
            &port_text,
            "--out",
            token_file.to_str().unwrap(),
            "--json",
        ])
        .await;
    assert_eq!(code, 0, "Clock proof credential issue failed");
    let token =
        String::from_utf8(nw_platform::security::read_private(&token_file, 256).unwrap()).unwrap();
    let remote =
        project_topology::official_http(port, &token, ClientLifecycleMode::Initialize).await;
    for (index, ((original_pts, asset, _, _, _), clip)) in
        cases.into_iter().zip(&placements).enumerate()
    {
        let at = index.to_string();
        let cli_frame = scoped(
            cli,
            &[
                "timeline",
                "preview-frame",
                "--project",
                project,
                "--sequence",
                sequence,
                "--revision",
                "5",
                "--at",
                &at,
            ],
        )
        .await;
        assert_eq!(cli_frame["origin"]["asset_id"], asset);
        assert_eq!(cli_frame["origin"]["clip_id"], clip.as_str());
        let preview = STANDARD
            .decode(cli_frame["rgba_base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(preview.len(), RGBA_BYTES);
        assert!(
            preview
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel == &EXPECTED)
        );

        let at_point = i64::try_from(index).unwrap();
        for peer in [&local, &remote] {
            let result = snapshot(peer, project, sequence, at_point).await;
            assert_eq!(result["ok"], true, "{result}");
            assert_eq!(result["result"], cli_frame);
        }
        let exported = scoped(
            cli,
            &[
                "timeline",
                "export-frame",
                "--project",
                project,
                "--sequence",
                sequence,
                "--revision",
                "5",
                "--at",
                &at,
            ],
        )
        .await;
        assert_eq!(
            exported["metadata"]["timeline"]["mapped_source_pts"],
            time(original_pts, 1000)
        );
        let png = root.join(format!("clock-export-{index}.png"));
        let bytes = STANDARD
            .decode(exported["png_base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(
            exported["metadata"]["encoded_sha256"],
            nw_domain::projects::hash(&bytes)
        );
        std::fs::write(&png, bytes).unwrap();
        let decoded = component(
            &media.bin,
            &[
                "-f",
                "png_pipe",
                "-i",
                png.to_str().unwrap(),
                "-frames:v",
                "1",
                "-c:v",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "pipe:1",
            ],
            64 * 36 * 4,
        )
        .await;
        assert_eq!(decoded.len(), 64 * 36 * 4);
        assert!(
            decoded
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel == &EXPECTED)
        );
    }
    local.cancel().await.unwrap();
    remote.cancel().await.unwrap();
    token
}
