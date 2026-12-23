use super::{
    CropMargins, DirectoryStamp, Engine, HEIGHT, PictureEffect, WIDTH, compare_pixels_and_clock,
    ffmpeg, fixture, render_picture,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const YELLOW: [u8; 3] = [255, 255, 0];

fn assert_spatial_witness(pixels: &[u8]) {
    // The source is red/green above blue/yellow. Its CCW display
    // orientation gives green/yellow above red/blue. The two
    // authored crop edges and the square-pixel padding are all black.
    for ((x, y), [r, g, b]) in [
        ((21, 17), BLACK),
        ((25, 9), BLACK),
        ((27, 17), GREEN),
        ((37, 17), YELLOW),
        ((27, 37), RED),
        ((37, 37), BLUE),
        ((49, 20), BLACK),
    ] {
        let offset = 4 * (y * WIDTH + x);
        let point = &pixels[offset..offset + 4];
        assert!(
            point[0].abs_diff(r) <= 4
                && point[1].abs_diff(g) <= 4
                && point[2].abs_diff(b) <= 4
                && point[3] == 255,
            "Unexpected pixel at ({x}, {y}): {point:?}",
        );
    }
}

fn display_matrix(row: &Value) -> Option<i64> {
    row["side_data_list"]
        .as_array()?
        .iter()
        .find(|entry| entry["side_data_type"] == "Display Matrix")?["rotation"]
        .as_i64()
}

pub(crate) async fn exercise(
    engine: &Engine,
    media: &fixture::Media,
    cancel: &CancellationToken,
) -> Value {
    let path =
        nw_platform::security::private_directory(&media.directory.path().join("matrix-crop"))
            .unwrap();
    let workspace = DirectoryStamp::capture_resolved(&path).unwrap();
    let raw = path.join("quadrants.bgra");
    let coded = path.join("encoded.mp4");
    let oriented = path.join("display-matrix.mp4");
    let frame = (0..HEIGHT)
        .flat_map(|y| {
            (0..WIDTH).flat_map(move |x| {
                let [r, g, b] =
                    [RED, GREEN, BLUE, YELLOW][2 * (y >= 24) as usize + (x >= 32) as usize];
                [b, g, r, 255]
            })
        })
        .collect::<Vec<_>>();
    std::fs::write(&raw, frame.repeat(5)).unwrap();
    ffmpeg(
        engine,
        &[
            "-f",
            "rawvideo",
            "-pixel_format",
            "bgra",
            "-video_size",
            "64x48",
            "-framerate",
            "4",
            "-i",
            raw.to_str().unwrap(),
            "-vf",
            "setsar=3/2",
            "-c:v",
            "mpeg4",
            "-q:v",
            "1",
            "-bf",
            "0",
            "-video_track_timescale",
            "30000",
            "-pix_fmt",
            "yuv420p",
            coded.to_str().unwrap(),
        ],
        cancel,
    )
    .await;
    ffmpeg(
        engine,
        &[
            "-display_rotation:v:0",
            "90",
            "-i",
            coded.to_str().unwrap(),
            "-map",
            "0:v",
            "-c",
            "copy",
            "-video_track_timescale",
            "30000",
            oriented.to_str().unwrap(),
        ],
        cancel,
    )
    .await;

    let crop = PictureEffect::CropMask {
        margins: CropMargins {
            left_basis_points: 3750,
            top_basis_points: 2500,
            right_basis_points: 0,
            bottom_basis_points: 0,
        },
        bypass: false,
        enable_keys: Vec::new(),
    };
    let rendered = render_picture(engine, media, &workspace, &oriented, [crop], cancel).await;
    assert_eq!(rendered.source_stream["sample_aspect_ratio"], "3:2");
    assert_eq!(display_matrix(&rendered.source_stream), Some(90));
    assert_eq!(rendered.normalized["width"], 48);
    assert_eq!(rendered.normalized["height"], 64);
    assert_eq!(rendered.normalized["sample_aspect_ratio"], "2:3");
    assert_eq!(display_matrix(&rendered.normalized), None);

    let parity = compare_pixels_and_clock(
        engine,
        &rendered.output,
        &path.join("poster.png"),
        &rendered.png,
        assert_spatial_witness,
        cancel,
    )
    .await;
    json!({
        "source_rotation_degrees":90, "source_sar":"3:2",
        "normalized_width":48, "normalized_height":64, "normalized_sar":"2:3",
        "normalized_display_matrix_removed":true,
        "decoded_poster_and_export":parity,
    })
}
