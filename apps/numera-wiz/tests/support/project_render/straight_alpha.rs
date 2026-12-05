//! Real project authoring and frame delivery for the bounded source-over policy.
use super::{Cli, edit, fixture, json};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};

pub async fn verify(cli: &Cli, media: &fixture::Media, scope: &str) {
    let project = cli
        .mutation(
            scope,
            "straight-alpha-project",
            "projects.create",
            json!({"name":"Straight-alpha solids"}),
        )
        .await;
    assert_eq!(project["ok"], true, "{project}");
    let project_id = project["result"]["project_id"].as_str().unwrap();
    let (sequence, status) = cli
        .human(&[
            "sequences",
            "create",
            "--project",
            project_id,
            "--expected-revision",
            "0",
            "--name",
            "Ordered solids",
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4/1",
            "--audio-layout",
            "mono",
            "--straight-alpha",
            "--video-track",
            "Background",
            "--video-track",
            "Foreground",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "straight-alpha-sequence",
        ])
        .await;
    assert_eq!(status, 0, "{sequence}");
    assert!(sequence["receipt_id"].is_string());
    let created = &sequence["result"]["created"];
    let sequence_id = created["sequence_id"].as_str().unwrap();
    let t = |num: u64, den: u64| json!({"num":num.to_string(),"den":den.to_string()});
    let mut clips = Vec::new();
    for (index, (start, rgba)) in [
        (t(0, 1), [0.0, 0.0, 1.0, 1.0]),
        (t(1, 4), [1.0, 0.0, 0.0, 128.0 / 255.0]),
    ]
    .into_iter()
    .enumerate()
    {
        let placed = edit(
            cli,
            scope,
            project_id,
            &(index + 1).to_string(),
            &format!("straight-alpha-solid-{index}"),
            "clips.place",
            json!({"sequence_id":sequence_id,"track_id":created["tracks"][index]["id"],
                "source":{"kind":"solid_color","rgba":rgba,"duration":t(3,4)},
                "source_range":{"start":t(0,1),"end":t(3,4)},
                "sequence_start":start,"collision":"reject"}),
        )
        .await;
        clips.push(placed["created"]["clip_ids"][0].clone());
    }
    let read_args = [
        "--project",
        project_id,
        "--revision",
        "3",
        "--sequence",
        sequence_id,
        "--at",
        "1/4",
    ];
    let (frame, status) = cli
        .human(&[&["timeline", "preview-frame"][..], &read_args].concat())
        .await;
    assert_eq!(status, 0, "{}", frame["error"]);
    let frame = &frame["result"];
    let origin = json!({"kind":"solid_source_over",
        "foreground_clip_id":clips[1],"background_clip_id":clips[0]});
    assert_eq!(frame["origin"], origin);
    let expected = [128, 0, 127, 255];
    assert_eq!(
        STANDARD
            .decode(frame["rgba_base64"].as_str().unwrap())
            .unwrap(),
        expected.repeat(nw_domain::preview::WIDTH * nw_domain::preview::HEIGHT),
    );

    let path = media.directory.path().join("straight-alpha-owner.png");
    let (still, status) = cli
        .human(
            &[
                &["timeline", "export-frame"][..],
                &read_args,
                &["--out", path.to_str().unwrap()],
            ]
            .concat(),
        )
        .await;
    assert_eq!(status, 0, "{}", still["error"]);
    let still = &still["result"];
    assert_eq!(still["metadata"]["timeline"]["origin"], origin);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(
        nw_domain::projects::hash(&bytes),
        still["metadata"]["encoded_sha256"]
    );
    assert_eq!(STANDARD.encode(bytes), still["png_base64"]);
    let png = nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-filter_threads",
            "1",
            "-threads",
            "1",
            "-f",
            "png_pipe",
            "-i",
            path.to_str().unwrap(),
            "-frames:v",
            "1",
            "-c:v",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(str::to_owned),
        std::time::Duration::from_secs(10),
        64 * 48 * 4,
        tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(png.stdout, expected.repeat(64 * 48));
    std::fs::remove_file(path).unwrap();

    let mut bridge = cli.command();
    bridge.args(["bridge", "--native-owner"]);
    let sdk = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let response = sdk
        .call_tool(
            CallToolRequestParams::new("timeline.preview_frame").with_arguments(
                rmcp::object!({"params":{"sequence_id":sequence_id,"revision":"3","at":t(1,4)},
            "context":{"project":{"id":project_id}}}),
            ),
        )
        .await
        .unwrap();
    let response = serde_json::to_value(response).unwrap();
    assert_eq!(response["structuredContent"]["ok"], true, "{response}");
    assert_eq!(&response["structuredContent"]["result"], frame);
    let (curve, status) = cli
        .human(&[
            "clips",
            "add-curves",
            "--project",
            project_id,
            "--expected-revision",
            "3",
            "--clip",
            clips[1].as_str().unwrap(),
            "--red",
            "0:0,255:200",
            "--alpha",
            "0:255,128:64,255:0",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "straight-alpha-curve",
        ])
        .await;
    assert_eq!(status, 0, "{}", curve["error"]);
    assert!(curve["result"]["created"]["effect_id"].is_string());
    let (curved, status) = cli
        .human(&[
            "timeline",
            "preview-frame",
            "--project",
            project_id,
            "--sequence",
            sequence_id,
            "--revision",
            "4",
            "--at",
            "1/4",
        ])
        .await;
    assert_eq!(status, 0, "{}", curved["error"]);
    let curved = &curved["result"];
    assert_eq!(curved["origin"], origin);
    assert_eq!(
        STANDARD
            .decode(curved["rgba_base64"].as_str().unwrap())
            .unwrap(),
        [50, 0, 191, 255].repeat(nw_domain::preview::WIDTH * nw_domain::preview::HEIGHT),
    );
    let response = sdk
        .call_tool(
            CallToolRequestParams::new("timeline.preview_frame").with_arguments(
                rmcp::object!({"params":{"sequence_id":sequence_id,"revision":"4","at":t(1,4)},
                    "context":{"project":{"id":project_id}}}),
            ),
        )
        .await
        .unwrap();
    let response = serde_json::to_value(response).unwrap();
    assert_eq!(response["structuredContent"]["ok"], true, "{response}");
    assert_eq!(&response["structuredContent"]["result"], curved);
    sdk.cancel().await.unwrap();
}
