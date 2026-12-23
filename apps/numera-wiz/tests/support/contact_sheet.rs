//! Exercise exact source contact sheet sampling on the hosted owner fixture.
use super::{Cli, accepted};
use nw_domain::{
    commands::Request,
    contact_sheet::{COMMAND, Export, HEIGHT, THUMB_HEIGHT, THUMB_WIDTH, WIDTH},
    projects::hash,
    time::Rational,
};
use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

async fn component(bin: &Path, tool: &str, args: &[&str], bound: usize) -> Vec<u8> {
    nw_platform::process::run(
        &bin.join(tool),
        &args.iter().copied().map(str::to_owned).collect::<Vec<_>>(),
        Duration::from_secs(30),
        bound,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

async fn source(bin: &Path, root: &Path, irregular: bool) -> PathBuf {
    let path = root.join(if irregular {
        "irregular.mp4"
    } else {
        "regular.mp4"
    });
    let args = [
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=black:size=128x72:rate=10",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=128x72:rate=10",
        "-map",
        "0:v:0",
        "-map",
        "1:v:0",
        "-frames:v:0",
        "23",
        "-frames:v:1",
        "23",
        "-c:v",
        "mpeg4",
        "-threads",
        "1",
    ];
    let mut args = args.to_vec();
    if irregular {
        args.extend(["-filter:v:1", "setpts='PTS+gte(N,8)'"]);
    }
    args.extend([
        "-fps_mode",
        "passthrough",
        "-f",
        "mp4",
        path.to_str().unwrap(),
    ]);
    component(bin, "ffmpeg", &args, 4096).await;
    path
}

async fn independent_frames(bin: &Path, path: &Path) -> Vec<u8> {
    component(
        bin,
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            path.to_str().unwrap(),
            "-map",
            "0:1",
            "-filter_threads",
            "1",
            "-vf",
            "scale=96:54,format=rgba",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        23 * THUMB_WIDTH * THUMB_HEIGHT * 4,
    )
    .await
}

pub(super) async fn journey(parent: &Path) -> Value {
    let components = PathBuf::from(std::env::var_os("NW_CAPTION_COMPONENTS").unwrap());
    let root = parent.join("contact-sheet");
    std::fs::create_dir(&root).unwrap();
    let regular = source(&components, &root, false).await;
    let irregular = source(&components, &root, true).await;
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let replay = scope["replay_scope"].as_str().unwrap();
    accepted(
        &cli,
        replay,
        "sheet-profile",
        "access.profiles.put",
        json!({"name":"sheet-operator","expected_revision":null,"enabled":true,
            "mode":"operate","owned_object_access":true,
            "allowed_command_ids":["access.replay_scope.create","assets.register",COMMAND],
            "object_grants":[],"read_roots":[root],"write_roots":[]}),
    )
    .await;
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", "sheet-operator"]);
    let mcp = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let scope = call!(mcp, "access.replay_scope.create", json!({}), json!({}));
    let asset = call!(
        mcp,
        "assets.register",
        json!({"path":regular}),
        json!({"replay_scope":scope["replay_scope"],"idempotency_key":"sheet-regular"})
    );
    let asset = asset["id"].as_str().unwrap();
    let destination = root.join("contact-sheet.png");
    let (reply, status) = cli
        .human(&[
            "media",
            "contact-sheet",
            "--asset",
            asset,
            "--stream-index",
            "1",
            "--out",
            destination.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{reply}");
    let result = &reply["result"];
    assert_eq!(
        call!(
            mcp,
            COMMAND,
            json!({"asset_id":asset,"stream_index":1}),
            json!({})
        ),
        *result
    );
    mcp.cancel().await.unwrap();

    let sheet: Export = serde_json::from_value(result.clone()).unwrap();
    assert_eq!(sheet.selection.stream_index, 1);
    assert_eq!(sheet.clock.frame_count, 23);
    assert_eq!(sheet.clock.duration, Rational::new(23, 10).unwrap());
    let indices = [2, 5, 11, 17, 20];
    assert_eq!(
        sheet
            .samples
            .iter()
            .map(|sample| sample.frame_index)
            .collect::<Vec<_>>(),
        indices
    );
    assert_eq!(
        sheet.samples[0].percentage_at,
        Rational::new(23, 100).unwrap()
    );
    assert_eq!(sheet.samples[0].observed_pts, Rational::new(1, 5).unwrap());
    assert_eq!(
        sheet.encoded_sha256,
        hash(&std::fs::read(&destination).unwrap())
    );
    assert_eq!(sheet.bytes().unwrap(), std::fs::read(&destination).unwrap());

    let frames = independent_frames(&cli.components, &regular).await;
    assert_eq!(frames.len(), 23 * THUMB_WIDTH * THUMB_HEIGHT * 4);
    let png = component(
        &cli.components,
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            destination.to_str().unwrap(),
            "-frames:v",
            "1",
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        WIDTH * HEIGHT * 4,
    )
    .await;
    assert_eq!(png.len(), WIDTH * HEIGHT * 4);
    for (tile, frame) in indices.into_iter().enumerate() {
        for row in 0..THUMB_HEIGHT {
            let from = (frame as usize * THUMB_HEIGHT + row) * THUMB_WIDTH * 4;
            let to = ((tile / 3 * THUMB_HEIGHT + row) * WIDTH + tile % 3 * THUMB_WIDTH) * 4;
            assert_eq!(
                &png[to..to + THUMB_WIDTH * 4],
                &frames[from..from + THUMB_WIDTH * 4]
            );
        }
    }

    let irregular = accepted(
        &cli,
        replay,
        "sheet-irregular",
        "assets.register",
        json!({"path":irregular}),
    )
    .await;
    let rejected = cli
        .raw(&Request::query(
            COMMAND,
            json!({"asset_id":irregular["id"],"stream_index":1}),
        ))
        .await;
    assert_eq!(rejected["ok"], false, "{rejected}");
    assert_eq!(
        rejected["error"]["code"], "CONTACT_SHEET_TIMING",
        "{rejected}"
    );

    json!({"samples":sheet.samples,"png_sha256":sheet.encoded_sha256,"frame_count":23,
        "selected_nonzero_physical_index":true,"independent_tile_pixels_matched":true,
        "irregular_cadence_rejected":true,"cli_and_mcp_identical":true})
}
