use super::{HEIGHT, STILL_FRAME, TEST_DEADLINE, WIDTH, color, ffmpeg};
use nw_engine::Engine;
use nw_platform::process;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use tokio_util::sync::CancellationToken;

fn expected_still() -> Vec<u8> {
    let mut expected = [0, 0, 0, 255].repeat(WIDTH * HEIGHT);
    // SAR 2:1 fits the source into the middle 24 rows. The crop covers
    // columns 0–15 and 56–63. Move surviving pixels forward by a quarter turn.
    for y in 12..36 {
        for x in 16..56 {
            let at = 4 * (55 - y + WIDTH * (x - 8));
            let [r, g, b, a] = color(1, x);
            expected[at..at + 4].copy_from_slice(&[r - 16, g - 16, b - 16, a]);
        }
    }
    expected
}

pub(super) fn verify_original_witness(pixels: &[u8]) {
    assert!(
        pixels == expected_still().as_slice(),
        "Decoded pixels do not match the independent spatial oracle"
    );
}

pub(super) async fn compare_pixels_and_clock(
    engine: &Engine,
    output: &Path,
    poster: &Path,
    png: &[u8],
    check_pixels: impl FnOnce(&[u8]),
    cancel: &CancellationToken,
) -> Value {
    std::fs::write(poster, png).unwrap();
    let probe = process::run(
        Path::new(&engine.ffprobe.path),
        &[
            "-v", "error", "-select_streams", "v:0", "-show_frames", "-show_streams", "-show_entries",
            "stream=width,height,sample_aspect_ratio,display_aspect_ratio,time_base,r_frame_rate:stream_side_data=side_data_type:frame=pts",
            "-of", "json", output.to_str().unwrap(),
        ].map(str::to_owned),
        TEST_DEADLINE,
        16 * 1024,
        cancel.clone(),
    ).await.unwrap();
    let probe: Value = serde_json::from_slice(&probe.stdout).unwrap();
    let declaration = json!({
        "width": WIDTH, "height": HEIGHT, "sample_aspect_ratio": "1:1",
        "display_aspect_ratio": "4:3", "time_base": "1/1000", "r_frame_rate": "30000/1001",
    });
    for (field, expected) in declaration.as_object().unwrap() {
        assert_eq!(
            &probe["streams"][0][field.as_str()],
            expected,
            "Output {field}"
        );
    }
    let timestamps = probe["frames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|frame| frame["pts"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        timestamps,
        (0_u64..30)
            .map(|index| (1001 * index + 15) / 30)
            .collect::<Vec<_>>()
    );

    let selected = format!("select=eq(n\\,{STILL_FRAME})");
    assert!(
        probe["streams"][0]["side_data_list"]
            .as_array()
            .is_none_or(|entries| !entries
                .iter()
                .any(|entry| entry["side_data_type"] == "Display Matrix"))
    );
    let rendered = decode(engine, output, &selected, cancel).await;
    assert_eq!(rendered.len(), WIDTH * HEIGHT * 4);
    let png = decode(engine, poster, "null", cancel).await;
    assert!(rendered == png, "PNG and published FFV1 frame differ");
    check_pixels(&rendered);
    let digest = hex::encode(Sha256::digest(&rendered));
    json!({
        "output_width":WIDTH, "output_height":HEIGHT,
        "output_sar":"1:1", "output_display_aspect":"4:3", "output_rate":"30000/1001",
        "output_time_base":"1/1000", "verified_video_frames":timestamps.len(),
        "poster_frame":STILL_FRAME, "poster_pts_ms":timestamps[STILL_FRAME as usize],
        "identical_rgba_bytes":rendered.len(), "rgba_sha256":digest,
    })
}

async fn decode(engine: &Engine, path: &Path, filter: &str, cancel: &CancellationToken) -> Vec<u8> {
    ffmpeg(
        engine,
        &[
            "-i",
            path.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-vf",
            filter,
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgba",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        cancel,
    )
    .await
}
