//! Exercise registered timeline monitors, source cadence and preview delivery.
use super::{
    Cli, FiniteTimeline, Request, edit, json, markers::sequence_markers,
    mixed::accepted_mixed_timeline, motion::verify_slipped_registered_picture, native_preview,
};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

#[path = "monitor/long_still.rs"]
mod long_still;

const TOOL_DEADLINE: Duration = Duration::from_secs(10);
const TOOL_STDERR_BYTES: usize = 4096;
const FIXTURE_RGBA_BYTES: usize = 64 * 48 * 4;

pub async fn registered_timeline_frame(
    cli: &Cli,
    scope: &str,
    media: &super::fixture::Media,
    finite: &FiniteTimeline,
    wave_asset: &str,
) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};

    let source = media
        .directory
        .path()
        .join("timeline-nonmatching-origins.mkv");
    let mut args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=64x48:rate=4:duration=1",
        "-f",
        "lavfi",
        "-i",
        "sine=440:r=48000:d=2",
        "-map",
        "0:v",
        "-map",
        "1:a",
        "-vf",
        "setpts=PTS+1/TB",
        "-c:v",
        "ffv1",
        "-c:a",
        "pcm_s16le",
    ]
    .map(String::from)
    .to_vec();
    args.push(source.to_str().unwrap().into());
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &args,
        std::time::Duration::from_secs(10),
        4096,
        tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    let asset = cli
        .mutation(
            scope,
            "timeline-preview-register",
            "assets.register",
            json!({"path":source}),
        )
        .await;
    assert_eq!(asset["ok"], true, "{asset}");
    let asset_id = asset["result"]["id"].as_str().unwrap();
    let asset = cli.query("assets.inspect", json!({"id":asset_id})).await;
    assert_eq!(asset["probe"]["stream_details"]["0"]["start_pts"], 1000);
    assert_eq!(asset["probe"]["stream_details"]["1"]["start_pts"], 0);
    let project = cli
        .mutation(
            scope,
            "timeline-preview-project",
            "projects.create",
            json!({"name":"Original clocks preview"}),
        )
        .await;
    assert_eq!(project["ok"], true, "{project}");
    let project_id = project["result"]["project_id"].as_str().unwrap();
    let sequence = edit(cli, scope, project_id, "0", "timeline-preview-sequence", "sequences.create", json!({
        "name":"Three tracks", "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"Background"},{"kind":"audio","name":"Audio"},{"kind":"video","name":"Picture"}]
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let t = |num: u64, den: u64| json!({"num":num.to_string(),"den":den.to_string()});
    let zero = t(0, 1);
    for (index, (source, start, end, place)) in [
        (
            json!({"kind":"solid_color","rgba":[0.2,0.4,0.8,1],"duration":t(4,1)}),
            zero.clone(),
            t(4, 1),
            zero.clone(),
        ),
        (
            json!({"kind":"registered","asset_id":asset_id,"stream_index":1}),
            zero.clone(),
            t(2, 1),
            zero.clone(),
        ),
        (
            json!({"kind":"registered","asset_id":asset_id,"stream_index":0}),
            t(1, 1),
            t(2, 1),
            t(1, 2),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        edit(cli, scope, project_id, &(index+1).to_string(), &format!("timeline-preview-clip-{index}"), "clips.place", json!({
            "sequence_id":sequence_id,"track_id":sequence["created"]["tracks"][index]["id"],"source":source,
            "source_range":{"start":start,"end":end},"sequence_start":place,"collision":"reject"
        })).await;
    }
    native_preview::exercise(cli, project_id, sequence_id).await;
    let native = cli
        .human(&[
            "timeline",
            "preview-frame",
            "--project",
            project_id,
            "--revision",
            "4",
            "--sequence",
            sequence_id,
            "--at",
            "1",
        ])
        .await;
    assert_eq!(native.1, 0, "{}", native.0);
    let frame = &native.0["result"];
    let independent = cli
        .query(
            "media.preview_frame",
            json!({"asset_id":asset_id,"stream_index":0,"frame":2}),
        )
        .await;
    assert_eq!(frame["rgba_base64"], independent["rgba_base64"]);
    assert_eq!(frame["origin"]["asset_id"], asset_id);
    assert_eq!(frame["origin"]["stream_index"], 0);
    let (observed, code) = cli
        .human(&[
            "previews",
            "observe-timeline",
            "--project",
            project_id,
            "--revision",
            "4",
            "--sequence",
            sequence_id,
            "--at",
            "1",
        ])
        .await;
    assert_eq!(code, 0, "{observed}");
    let observed = &observed["result"];
    let metadata = &observed["metadata"];
    assert_eq!(metadata["timeline"]["origin"], frame["origin"]);
    assert_eq!(
        metadata["timeline"]["interval"],
        json!({"start":t(1,1),"end":t(5,4)})
    );
    assert_eq!(metadata["timeline"]["original_source_pts"], t(3, 2));
    assert_eq!(metadata["source_sha256"], frame["origin"]["source_sha256"]);
    assert_eq!(metadata["timing"]["pts"], t(1, 1));
    let png = STANDARD
        .decode(observed["png_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(metadata["encoded_sha256"], nw_domain::projects::hash(&png));
    let sample = media.directory.path().join("timeline-observed-frame.png");
    std::fs::write(&sample, png).unwrap();
    let pixels = decoded_picture(
        &media.bin.join("ffmpeg"),
        &sample,
        Some("png_pipe"),
        nw_domain::preview::RGBA_BYTES,
    )
    .await;
    assert_eq!(STANDARD.encode(pixels), frame["rgba_base64"]);
    let exported_path = media.directory.path().join("sequence-poster.png");
    let (exported, status) = cli
        .human(&[
            "timeline",
            "export-frame",
            "--project",
            project_id,
            "--revision",
            "4",
            "--sequence",
            sequence_id,
            "--at",
            "1",
            "--out",
            exported_path.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{exported}");
    let export = &exported["result"];
    let proof = &export["metadata"];
    assert_eq!(proof["width"], 64);
    assert_eq!(proof["height"], 48);
    assert_eq!(proof["display_profile"], "timeline_export_rgba8");
    assert!(proof["timeline"]["original_source_pts"].is_null());
    assert_eq!(proof["timeline"]["mapped_source_pts"], t(3, 2));
    assert_eq!(proof["source_sha256"], metadata["source_sha256"]);
    assert_ne!(proof["graph_sha256"], metadata["graph_sha256"]);
    let bytes = std::fs::read(&exported_path).unwrap();
    assert_eq!(proof["encoded_sha256"], nw_domain::projects::hash(&bytes));
    assert_eq!(STANDARD.encode(&bytes), export["png_base64"]);
    for (at, kind, rgba) in [
        ("1/4", "solid_color", [51, 102, 204, 255]),
        ("4", "gap", [0, 0, 0, 255]),
    ] {
        let (response, exit) = cli
            .human(&[
                "timeline",
                "preview-frame",
                "--project",
                project_id,
                "--revision",
                "4",
                "--sequence",
                sequence_id,
                "--at",
                at,
            ])
            .await;
        assert_eq!(exit, 0, "{response}");
        let pixels = STANDARD
            .decode(response["result"]["rgba_base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(pixels.len(), nw_domain::preview::RGBA_BYTES);
        assert!(pixels.as_chunks::<4>().0.iter().all(|pixel| pixel == &rgba));
        assert_eq!(response["result"]["origin"]["kind"], kind);
    }
    let mut bridge = cli.command();
    bridge.args(["bridge", "--native-owner"]);
    let sdk = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let response = sdk.call_tool(CallToolRequestParams::new("timeline.preview_frame").with_arguments(
        rmcp::object!({"params":{"sequence_id":sequence_id,"revision":"4","at":t(1,1)},"context":{"project":{"id":project_id}}}),
    )).await.unwrap();
    let response = serde_json::to_value(response).unwrap();
    assert_eq!(response["structuredContent"]["ok"], true, "{response}");
    assert_eq!(&response["structuredContent"]["result"], frame);
    let poster = sdk
        .call_tool(
            CallToolRequestParams::new(nw_domain::preview::FRAME_EXPORT_COMMAND).with_arguments(
                rmcp::object!({
                    "params":{"sequence_id":sequence_id,"revision":"4","at":t(1,1)},
                    "context":{"project":{"id":project_id}},
                }),
            ),
        )
        .await
        .unwrap();
    let poster = serde_json::to_value(poster).unwrap();
    assert_eq!(poster["structuredContent"]["ok"], true, "{poster}");
    assert_eq!(poster["content"][0]["mimeType"], "image/png");
    assert_eq!(poster["content"][0]["data"], export["png_base64"]);
    assert_eq!(
        poster["structuredContent"]["result"]["graph_sha256"],
        proof["graph_sha256"]
    );
    let params = |revision, at| {
        json!({
            "kind":"still","target":{"kind":"timeline_frame","project_id":project_id,
                "sequence_id":sequence_id,"revision":revision,"at":at},
            "frame_selection":"exact_sequence_grid","source_policy":"original_required",
            "display_profile":"timeline_monitor_rgba8","fit":"contain",
            "encoding":{"format":"png"},"delivery":"inline"
        })
    };
    let response = sdk
        .call_tool(
            CallToolRequestParams::new("previews.observe")
                .with_arguments(rmcp::object!({"params":params("4",t(1,1))})),
        )
        .await
        .unwrap();
    let response = serde_json::to_value(response).unwrap();
    assert_eq!(response["structuredContent"]["ok"], true, "{response}");
    assert_eq!(response["content"][0]["type"], "image");
    assert_eq!(response["content"][0]["mimeType"], "image/png");
    assert_eq!(response["content"][0]["data"], observed["png_base64"]);
    for field in [
        "target",
        "timing",
        "timeline",
        "source_sha256",
        "graph_sha256",
        "encoded_sha256",
    ] {
        assert_eq!(
            response["structuredContent"]["result"][field],
            metadata[field]
        );
    }
    let stale = cli
        .raw(&Request::query("previews.observe", params("3", t(1, 1))))
        .await;
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let gap = cli.query("previews.observe", params("4", t(4, 1))).await;
    assert_eq!(gap["metadata"]["timeline"]["origin"]["kind"], "gap");
    assert!(gap["metadata"]["source_sha256"].is_null());
    sdk.cancel().await.unwrap();
    verify_cadence_resampled_frame(cli, scope, media, asset_id, &source).await;
    verify_quantized_legacy_frame(cli, scope, media).await;
    long_still::verify(cli, scope, media).await;
    verify_slipped_registered_picture(cli, scope, media, wave_asset).await;
    accepted_mixed_timeline(cli, project_id, sequence_id, finite).await;
    sequence_markers(cli, project_id, sequence_id).await;
    let placed = edit(
        cli,
        scope,
        project_id,
        "8",
        "wave-cue-occurrence",
        "clips.place",
        json!({
            "sequence_id":sequence_id, "track_id":sequence["created"]["tracks"][1]["id"],
            "source":{"kind":"registered","asset_id":wave_asset,"stream_index":0},
            "source_range":{"start":t(1,4),"end":t(3,4)},
            "sequence_start":t(3,1),"collision":"reject"
        }),
    )
    .await;
    let clip = placed["created"]["clip_ids"][0].as_str().unwrap();
    assert_eq!(placed["revision"], "9");
    let (response, code) = cli
        .human(&[
            "markers",
            "wave-projection",
            "--project",
            project_id,
            "--clip",
            clip,
            "--revision",
            "9",
        ])
        .await;
    assert_eq!(code, 0, "{}", response["error"]);
    assert_eq!(response["result"]["asset_id"], wave_asset);
    assert_eq!(response["result"]["clip_id"], clip);
    assert_eq!(
        response["result"]["cues"],
        json!([{
            "original":{"id":7,"sample_offset":24000,"sample_count":12000,"label":"نشانهٔ موسیقی"},
            "source_start":t(1,2), "source_end":t(3,4),
            "sequence_start":t(13,4), "sequence_end":t(7,2),
        }])
    );
    let (stale, code) = cli
        .human(&[
            "markers",
            "wave-projection",
            "--project",
            project_id,
            "--clip",
            clip,
            "--revision",
            "8",
        ])
        .await;
    assert_ne!(code, 0);
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let mut bridge = cli.command();
    bridge.args(["bridge", "--native-owner"]);
    let sdk = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let projected = sdk.call_tool(CallToolRequestParams::new("markers.wave_projection").with_arguments(
        rmcp::object!({"params":{"clip_id":clip,"revision":"9"},"context":{"project":{"id":project_id}}}),
    )).await.unwrap();
    let projected = serde_json::to_value(projected).unwrap();
    assert_eq!(projected["structuredContent"]["ok"], true, "{projected}");
    assert_eq!(projected["structuredContent"]["result"], response["result"]);
    sdk.cancel().await.unwrap();
}

async fn verify_cadence_resampled_frame(
    cli: &Cli,
    scope: &str,
    media: &super::fixture::Media,
    asset: &str,
    original: &std::path::Path,
) {
    let response = cli
        .mutation(
            scope,
            "still-cadence-project",
            "projects.create",
            json!({"name":"Still cadence fixture"}),
        )
        .await;
    assert_eq!(response["ok"], true, "{response}");
    let project = response["result"]["project_id"].as_str().unwrap();
    let sequence = edit(cli, scope, project, "0", "still-cadence-sequence", "sequences.create", json!({
        "name":"8 fps sequence", "settings":{"width":64,"height":48,"frame_rate":{"num":"8","den":"1"},
            "sample_rate":48000,"audio_layout":"mono"}, "tracks":[{"kind":"video","name":"Picture"}],
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    edit(
        cli,
        scope,
        project,
        "1",
        "still-cadence-source",
        "clips.place",
        json!({
            "sequence_id":sequence_id,"track_id":sequence["created"]["tracks"][0]["id"],
            "source":{"kind":"registered","asset_id":asset,"stream_index":0},
            "source_range":{"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}},
            "sequence_start":{"num":"0","den":"1"},"collision":"reject",
        }),
    )
    .await;

    // The pinned original runs at 4 fps: its first two picture timestamps
    // are 1 and 5/4. The requested 8 fps output at 1/8 duplicates the first
    // picture, even though no original picture exists at the mapped 9/8.
    let mut observed = Vec::new();
    for at in ["0", "1/8"] {
        let (preview, code) = cli
            .human(&[
                "timeline",
                "preview-frame",
                "--project",
                project,
                "--sequence",
                sequence_id,
                "--revision",
                "2",
                "--at",
                at,
            ])
            .await;
        assert_eq!(code, 0, "{preview}");
        assert_eq!(preview["result"]["origin"]["asset_id"], asset);
        assert!(
            preview["result"]["rgba_base64"]
                .as_str()
                .is_some_and(|value| { value.len() > nw_domain::preview::RGBA_BYTES })
        );
        observed.push(preview["result"].clone());
    }
    assert_eq!(observed[0]["origin"], observed[1]["origin"]);
    assert_eq!(observed[0]["rgba_base64"], observed[1]["rgba_base64"]);
    let poster = media
        .directory
        .path()
        .join("sequence-cadence-duplicate.png");
    let (result, code) = cli
        .human(&[
            "timeline",
            "export-frame",
            "--project",
            project,
            "--sequence",
            sequence_id,
            "--revision",
            "2",
            "--at",
            "1/8",
            "--out",
            poster.to_str().unwrap(),
        ])
        .await;
    assert_eq!(code, 0, "{result}");
    assert_eq!(
        result["result"]["metadata"]["timeline"]["mapped_source_pts"],
        json!({"num":"9","den":"8"})
    );
    assert!(result["result"]["metadata"]["timeline"]["original_source_pts"].is_null());
    let tool = media.bin.join("ffmpeg");
    let actual = decoded_picture(&tool, &poster, None, FIXTURE_RGBA_BYTES).await;
    assert_eq!(
        actual,
        decoded_picture(&tool, original, None, FIXTURE_RGBA_BYTES).await
    );
}

async fn verify_quantized_legacy_frame(cli: &Cli, scope: &str, media: &super::fixture::Media) {
    let raw = media.directory.path().join("cadence-quantized.bgra");
    let original = media.directory.path().join("cadence-quantized.mkv");
    let authored: Vec<_> = (0_u8..24)
        .flat_map(|frame| [0x22, 0x55, 0x99 + frame, 255].repeat(64 * 48))
        .collect();
    std::fs::write(&raw, authored).unwrap();
    let ffmpeg = media.bin.join("ffmpeg");
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-f",
        "rawvideo",
        "-pixel_format",
        "bgra",
        "-video_size",
        "64x48",
        "-framerate",
        "24",
        "-i",
        raw.to_str().unwrap(),
        "-c:v",
        "ffv1",
        "-pix_fmt",
        "bgra",
        "-threads:v",
        "1",
        "-f",
        "matroska",
        original.to_str().unwrap(),
    ]
    .map(String::from);
    nw_platform::process::run_with_output_limits(
        &ffmpeg,
        &args,
        TOOL_DEADLINE,
        0,
        TOOL_STDERR_BYTES,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let args = [
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_frames",
        "-show_entries",
        "frame=pts",
        "-of",
        "csv=p=0",
        original.to_str().unwrap(),
    ]
    .map(String::from);
    let timing = nw_platform::process::run_with_output_limits(
        &media.bin.join("ffprobe"),
        &args,
        TOOL_DEADLINE,
        1024,
        TOOL_STDERR_BYTES,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let pts: Vec<i64> = std::str::from_utf8(&timing.stdout)
        .unwrap()
        .lines()
        .map(|tick| tick.parse().unwrap())
        .collect();
    assert_eq!(pts.len(), 24);
    assert_eq!(&pts[..5], &[0, 42, 83, 125, 167]);
    let asset = cli
        .mutation(
            scope,
            "quantized-clock-source",
            "assets.register",
            json!({"path":original}),
        )
        .await;
    assert_eq!(asset["ok"], true, "{asset}");
    let asset = asset["result"]["id"].as_str().unwrap();
    let asset_details = cli.query("assets.inspect", json!({"id":asset})).await;
    assert_eq!(
        asset_details["probe"]["stream_details"]["0"]["time_base"],
        "1/1000"
    );
    assert_eq!(
        asset_details["probe"]["stream_details"]["0"]["r_frame_rate"],
        "24/1"
    );
    let created = cli
        .mutation(
            scope,
            "quantized-clock-project",
            "projects.create",
            json!({"name":"Quantized source"}),
        )
        .await;
    assert_eq!(created["ok"], true, "{created}");
    let project = created["result"]["project_id"].as_str().unwrap();
    let sequence = edit(cli, scope, project, "0", "quantized-clock-sequence", "sequences.create", json!({
        "name":"25 fps sequence", "settings":{"width":64,"height":48,"frame_rate":{"num":"25","den":"1"},
            "sample_rate":48000,"audio_layout":"mono"}, "tracks":[{"kind":"video","name":"Picture"}],
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let zero = json!({"num":"0","den":"1"});
    edit(
        cli,
        scope,
        project,
        "1",
        "quantized-clock-place",
        "clips.place",
        json!({
            "sequence_id":sequence_id,"track_id":sequence["created"]["tracks"][0]["id"],
            "source":{"kind":"registered","asset_id":asset,"stream_index":0},
            "source_range":{"start":zero,"end":{"num":"1","den":"1"}},
            "sequence_start":zero,"collision":"reject",
        }),
    )
    .await;
    // This source cannot establish an exact constant duration in Matroska.
    // Its prior integral trim at [0, 40 ms) must still export the first picture.
    let poster = media.directory.path().join("cadence-quantized-picture.png");
    let (result, code) = cli
        .human(&[
            "timeline",
            "export-frame",
            "--project",
            project,
            "--revision",
            "2",
            "--sequence",
            sequence_id,
            "--at",
            "0",
            "--out",
            poster.to_str().unwrap(),
        ])
        .await;
    assert_eq!(code, 0, "{result}");
    assert_eq!(
        result["result"]["metadata"]["timeline"]["mapped_source_pts"],
        zero
    );
    let pixels = decoded_picture(&ffmpeg, &poster, None, FIXTURE_RGBA_BYTES).await;
    assert_eq!(pixels, [0x99, 0x55, 0x22, 255].repeat(64 * 48));
}

async fn decoded_picture(
    ffmpeg: &Path,
    input: &Path,
    input_format: Option<&str>,
    expected_bytes: usize,
) -> Vec<u8> {
    let mut args = ["-hide_banner", "-nostdin", "-v", "error"]
        .map(String::from)
        .to_vec();
    if let Some(format) = input_format {
        args.extend(["-f", format].map(String::from));
    }
    args.extend(
        [
            "-i",
            input.to_str().unwrap(),
            "-map",
            "0:v:0",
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
        .map(String::from),
    );
    let output = nw_platform::process::run_with_output_limits(
        ffmpeg,
        &args,
        TOOL_DEADLINE,
        expected_bytes,
        TOOL_STDERR_BYTES,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(output.stdout.len(), expected_bytes);
    output.stdout
}
