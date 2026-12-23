//! Exercise the luma mask, straight alpha and held picture clocks.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::effects::{LumaRangeSettings, MonochromeSignal},
};

fn stack(settings: LumaRangeSettings) -> Vec<ClipEffect> {
    vec![ClipEffect {
        id: id(),
        effect: PictureEffect::LumaRange {
            signal_domain: MonochromeSignal::Srgb8,
            settings,
            bypass: false,
            enable_keys: [(point(0), false), (point(1), true), (point(2), false)]
                .into_iter()
                .map(|(source_time, enabled)| EnableKeyframe {
                    id: id(),
                    source_time,
                    enabled,
                })
                .collect(),
        },
    }]
}

pub(super) async fn exercise<'a>(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    limits: &impl Fn() -> MixedProcessLimits<'a>,
) {
    let token = limits().cancel.clone();
    let scratch = limits().workspace.path().to_owned();
    let pixels = [
        [89, 89, 89, 0],
        [90, 90, 90, 31],
        [91, 91, 91, 67],
        [104, 104, 104, 95],
        [127, 127, 127, 121],
        [151, 151, 151, 149],
        [159, 159, 159, 167],
        [160, 160, 160, 187],
        [161, 161, 161, 207],
        [255, 0, 0, 239],
        [0, 255, 0, 247],
        [0, 0, 255, 255],
    ];
    let repetitions = WIDTH * HEIGHT / pixels.len();
    let source = pixels.concat().repeat(repetitions);
    for (softness, invert, mask) in [
        (0, false, [0, 0, 255, 255, 255, 255, 255, 0, 0, 255, 0, 0]),
        (5000, false, [0, 0, 56, 195, 255, 160, 56, 0, 0, 255, 0, 0]),
        (
            5000,
            true,
            [255, 255, 251, 179, 0, 210, 251, 255, 255, 0, 255, 255],
        ),
    ] {
        let stack = stack(LumaRangeSettings {
            low_luma: 90,
            high_luma: 160,
            softness_basis_points: softness,
            invert,
        });
        let expected: Vec<_> = pixels
            .iter()
            .zip(mask)
            .flat_map(|(pixel, value)| [value, value, value, pixel[3]])
            .collect();
        for (at, shown) in [(point(0), false), (point(1), true), (point(2), false)] {
            let (actual, graph) = engine
                .effect_monitor_rgba(source.clone(), &stack, at, scratch.clone(), token.clone())
                .await
                .unwrap();
            assert_eq!(graph.is_some(), shown);
            if shown {
                assert_eq!(actual, expected.repeat(repetitions));
            } else {
                assert_eq!(actual, source);
            }
        }
    }

    let plan = fixture
        .review_first_picture(
            engine,
            stack(LumaRangeSettings {
                high_luma: 90,
                ..LumaRangeSettings::default()
            }),
            &token,
        )
        .await;
    let rendered = engine
        .verify_mixed_candidate(&plan, fixture.assets, fixture.staged, limits())
        .await
        .unwrap();
    const FRAME_BYTES: usize = 64 * 48 * 4;
    let mut expected = fixture.video.to_vec();
    let frame = &mut expected[FRAME_BYTES..2 * FRAME_BYTES];
    assert!(
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [51, 34, 17, 255])
    );
    frame.fill(255);
    assert_eq!(
        rendered.proof().video_sha256,
        hex::encode(Sha256::digest(&expected))
    );
    assert_eq!(
        rendered.proof().pcm_sha256,
        hex::encode(Sha256::digest(fixture.pcm))
    );
    drop(rendered);

    let mut capture = plan.payload.capture.clone();
    capture.range = TimeRange {
        start: point(1),
        end: point(2),
    };
    capture.tracks.truncate(1);
    capture.tracks[0].clips.truncate(1);
    let clip = &mut capture.tracks[0].clips[0];
    clip.sequence_range = capture.range;
    clip.source_range = capture.range;
    let still = engine
        .export_mixed_picture_png(&capture, 0, &[], &[], Vec::new(), limits())
        .await
        .unwrap();
    let path = scratch.join("luma-range-frame.png");
    std::fs::write(&path, still.bytes).unwrap();
    let decoded = ffmpeg(
        engine,
        &[
            "-f",
            "png_pipe",
            "-i",
            path.to_str().unwrap(),
            "-frames:v",
            "1",
            "-c:v",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        &token,
    )
    .await;
    std::fs::remove_file(path).unwrap();
    assert_eq!(decoded, expected[FRAME_BYTES..2 * FRAME_BYTES]);
}
