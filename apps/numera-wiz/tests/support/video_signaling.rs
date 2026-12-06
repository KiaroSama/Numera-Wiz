#[path = "video_signaling/sar.rs"]
mod sar;

use super::{Cli, accepted, fixture, packets, succeeded};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const DECODED_BYTES: usize = 64 * 48 * 3 / 2 * 5;

async fn component(bin: &Path, executable: &str, args: &[&str], limit: usize) -> Vec<u8> {
    nw_platform::process::run(
        &bin.join(executable),
        &args.iter().copied().map(str::to_owned).collect::<Vec<_>>(),
        Duration::from_secs(30),
        limit,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

async fn decoded(bin: &Path, file: &Path) -> Vec<u8> {
    let output = component(
        bin,
        "ffmpeg",
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-noautorotate",
            "-i",
            file.to_str().unwrap(),
            "-map",
            "0:1",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "+",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        DECODED_BYTES,
    )
    .await;
    assert_eq!(output.len(), DECODED_BYTES);
    output
}

async fn coded_signaling(bin: &Path, file: &Path, raw: &Path) -> Value {
    read_coded(
        bin,
        file,
        raw,
        "stream=color_range,color_space,color_transfer,color_primaries",
    )
    .await
}

async fn read_coded(bin: &Path, file: &Path, raw: &Path, entries: &str) -> Value {
    component(
        bin,
        "ffmpeg",
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-i",
            file.to_str().unwrap(),
            "-map",
            "0:1",
            "-c",
            "copy",
            "-bsf:v",
            "h264_mp4toannexb",
            "-f",
            "h264",
            raw.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let data = component(
        bin,
        "ffprobe",
        &[
            "-v",
            "error",
            "-f",
            "h264",
            "-i",
            raw.to_str().unwrap(),
            "-show_entries",
            entries,
            "-of",
            "json",
        ],
        4096,
    )
    .await;
    serde_json::from_slice::<Value>(&data).unwrap()["streams"][0].clone()
}

fn stream_without_generated_duration(probe: &Value, stream: usize) -> Value {
    let mut row = probe["streams"][stream].clone();
    if let Some(tags) = row["tags"].as_object_mut() {
        tags.remove("DURATION");
    }
    row
}

pub(super) async fn journey(directory: &Path) -> Value {
    let components = PathBuf::from(
        std::env::var_os("NW_CAPTION_COMPONENTS").expect("Hosted standard CPU media components"),
    );
    let cli = Cli {
        data: directory.join("signaling-state"),
        components: components.clone(),
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    let input = directory.join("original.mkv");
    let raw = directory.join("selected.h264");
    component(
        &components,
        "ffmpeg",
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "smptebars=size=64x48:rate=5:duration=1",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:rate=5:duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=499:sample_rate=48000:duration=1",
            "-map",
            "0:v",
            "-map",
            "1:v",
            "-map",
            "2:a",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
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
            "-x264-params",
            "colorprim=bt709:transfer=bt709:colormatrix=bt709",
            "-c:a",
            "pcm_s16le",
            "-metadata:s:v:1",
            "language=fas",
            "-metadata:s:v:0",
            "language=eng",
            "-metadata",
            "title=Range fixture",
            input.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let original_packets = packets(&components, &input).await;
    let original_pixels = decoded(&components, &input).await;
    let coded_original = coded_signaling(&components, &input, &raw).await;
    assert_eq!(
        coded_original,
        json!({
            "color_range":"tv","color_space":"bt709","color_transfer":"bt709","color_primaries":"bt709"
        })
    );
    let original_probe = fixture::probe(&components, &input).await;
    let original_picture = &original_probe["streams"][1];
    assert_eq!(original_picture["width"], 64);
    assert_eq!(original_picture["height"], 48);
    assert_eq!(original_picture["pix_fmt"], "yuv420p");

    let mut previous = input;
    let mut previous_pixel_format = original_picture["pix_fmt"].clone();
    let mut facts = Vec::new();
    // FFmpeg uses separate names for limited and full range in its 8-bit 4:2:0 decoder.
    for (before, target, flag, pixel_format) in [
        ("limited", "full", "pc", "yuvj420p"),
        ("full", "limited", "tv", "yuv420p"),
    ] {
        let asset = accepted(
            &cli,
            &scope,
            &format!("register-{before}"),
            "assets.register",
            json!({"path":previous}),
        )
        .await;
        let (declared, status) = cli
            .human(&[
                "video-signaling",
                "inspect",
                "--asset",
                asset["id"].as_str().unwrap(),
                "--stream",
                "1",
            ])
            .await;
        assert_eq!(status, 0, "{declared}");
        assert!(declared["receipt_id"].is_null());
        let declared = &declared["result"];
        assert_eq!(declared["origin"], "registered_probe");
        assert_eq!(declared["stream_index"], 1);
        assert_eq!(declared["source_sha256"], asset["identity"]["sha256"]);
        assert_eq!(declared["codec"], "h264");
        assert_eq!(declared["pixel_format"], previous_pixel_format);
        assert_eq!(declared["color_range"], before);
        for (field, probe_field) in [
            ("color_primaries", "color_primaries"),
            ("color_transfer", "color_transfer"),
            ("color_matrix", "color_space"),
        ] {
            let captured = original_probe["streams"][1][probe_field]
                .as_str()
                .filter(|value| *value != "unknown");
            assert_eq!(declared[field].as_str(), captured, "{field}");
        }
        assert!(declared.get("path").is_none());
        let output = directory.join(format!("{target}.mkv"));
        let (response, code) = cli
            .human(&[
                "video-signaling",
                "patch",
                "--asset",
                asset["id"].as_str().unwrap(),
                "--stream",
                "1",
                "--range",
                target,
                "--out",
                output.to_str().unwrap(),
            ])
            .await;
        assert_eq!(code, 0, "{response}");
        let review = &response["result"];
        assert_eq!(
            review["video_signaling"],
            json!({
                "source_range": before,
                "patch": {"mode": "signal_only", "stream_index": 1, "range": target},
            })
        );
        let job = accepted(
            &cli,
            &scope,
            &format!("apply-{target}"),
            "jobs.submit",
            json!({"plan_id":review["id"], "plan_hash":review["hash"]}),
        )
        .await;
        succeeded(&cli, &job).await;
        let probe = fixture::probe(&components, &output).await;
        for untouched in [0, 2] {
            assert_eq!(
                stream_without_generated_duration(&probe, untouched),
                stream_without_generated_duration(&original_probe, untouched),
            );
        }
        let picture = &probe["streams"][1];
        assert_eq!(picture["color_range"], flag);
        assert_eq!(picture["pix_fmt"], pixel_format);
        for field in [
            "width",
            "height",
            "sample_aspect_ratio",
            "display_aspect_ratio",
            "color_space",
            "color_transfer",
            "color_primaries",
        ] {
            assert_eq!(picture[field], original_picture[field], "{field}");
        }
        assert_eq!(picture["tags"]["language"], "fas");
        assert_eq!(probe["format"]["tags"]["title"], "Range fixture");
        let mut coded_expected = coded_original.clone();
        coded_expected["color_range"] = json!(flag);
        assert_eq!(
            coded_signaling(&components, &output, &raw).await,
            coded_expected
        );
        assert_eq!(packets(&components, &output).await, original_packets);
        assert_eq!(decoded(&components, &output).await, original_pixels);
        facts.push(json!({"range":target,"native_pixel_format":pixel_format,"job":job["job_id"],"matched_native_decoded_bytes":DECODED_BYTES}));
        previous_pixel_format = picture["pix_fmt"].clone();
        previous = output;
    }
    let asset = accepted(
        &cli,
        &scope,
        "register-restored",
        "assets.register",
        json!({"path":previous}),
    )
    .await;
    let output = directory.join("rejected.mkv");
    for (stream, range, rejection) in [
        (2, "full", "VIDEO_SIGNALING_UNSUPPORTED"),
        (1, "limited", "VIDEO_SIGNALING_UNCHANGED"),
    ] {
        let response = cli
            .raw(&nw_domain::commands::Request::query(
                nw_domain::video_signaling::COMMAND,
                json!({
                    "asset_id":asset["id"], "output":output,
                    "patch":{"mode":"signal_only","stream_index":stream,"range":range},
                }),
            ))
            .await;
        assert_eq!(response["error"]["code"], rejection, "{response}");
        assert!(!output.exists());
    }
    sar::journey(directory, &components, &cli, &scope).await;
    json!({"selected_stream": 1, "packet_clock_and_payloads_exact": true, "cases":facts})
}
