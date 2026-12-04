//! Check retained alpha, exact clip holds and ordered morphology in rendered pictures.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::effects::{
        CropMargins, InvertChannels, MAX_MINIMAX_RADIUS_PIXELS, MinimaxDirection, MinimaxOperation,
        MinimaxSettings,
    },
};

fn held_keys() -> Vec<EnableKeyframe> {
    [(point(0), false), (point(1), true), (point(2), false)]
        .into_iter()
        .map(|(source_time, enabled)| EnableKeyframe {
            id: id(),
            source_time,
            enabled,
        })
        .collect()
}

fn maximum_red() -> ClipEffect {
    ClipEffect {
        id: id(),
        effect: PictureEffect::Minimax {
            signal_domain: SignalDomain::Rgb8,
            settings: MinimaxSettings {
                operation: MinimaxOperation::Maximum,
                direction: MinimaxDirection::Horizontal,
                channels: InvertChannels::Red,
                radius_pixels: 1,
            },
            bypass: false,
            enable_keys: held_keys(),
        },
    }
}

pub(super) async fn exercise<'a>(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    limits: &impl Fn() -> MixedProcessLimits<'a>,
) {
    let token = limits().cancel.clone();
    let scratch = limits().workspace.path().to_owned();
    let mut source = [2, 81, 104, 255].repeat(WIDTH * HEIGHT);
    for (index, pixel) in source.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel[3] = (index % 256) as u8;
    }
    let at = |x, y| 4 * (y * WIDTH + x);
    for (x, y, red) in [(0, 0, 20), (1, 0, 255), (2, 0, 30), (1, 1, 40)] {
        source[at(x, y)] = red;
    }
    let mut expected = source.clone();
    for (x, y, red) in [
        (0, 0, 255),
        (1, 0, 255),
        (2, 0, 255),
        (3, 0, 30),
        (0, 1, 40),
        (2, 1, 40),
    ] {
        expected[at(x, y)] = red;
    }
    let effect = maximum_red();
    let serialized = serde_json::to_value(&effect.effect).unwrap();
    assert_eq!(
        serde_json::from_value::<PictureEffect>(serialized.clone()).unwrap(),
        effect.effect
    );
    let mut wrong = serialized;
    wrong["settings"]["radius_pixels"] = json!(MAX_MINIMAX_RADIUS_PIXELS + 1);
    assert!(
        serde_json::from_value::<PictureEffect>(wrong)
            .unwrap()
            .validate()
            .is_err()
    );
    for (at, enabled) in [(point(0), false), (point(1), true), (point(2), false)] {
        let (actual, graph) = engine
            .effect_monitor_rgba(
                source.clone(),
                std::slice::from_ref(&effect),
                at,
                scratch.clone(),
                token.clone(),
            )
            .await
            .unwrap();
        assert_eq!(graph.is_some(), enabled);
        assert_eq!(&actual, if enabled { &expected } else { &source });
    }

    let crop = ClipEffect {
        id: id(),
        effect: PictureEffect::CropMask {
            margins: CropMargins {
                left_basis_points: 2500,
                ..CropMargins::default()
            },
            bypass: false,
            enable_keys: held_keys(),
        },
    };
    let plan = fixture
        .review_first_picture(engine, vec![crop, effect], &token)
        .await;
    let rendered = engine
        .verify_mixed_candidate(&plan, fixture.assets, fixture.staged, limits())
        .await
        .unwrap();
    const FRAME_BYTES: usize = 64 * 48 * 4;
    let mut expected_video = fixture.video.to_vec();
    let frame = &mut expected_video[FRAME_BYTES..2 * FRAME_BYTES];
    let (rows, remainder) = frame.as_chunks_mut::<{ 64 * 4 }>();
    assert!(remainder.is_empty());
    for row in rows {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            assert_eq!(*pixel, [51, 34, 17, 255]);
            if x < 16 {
                *pixel = [0, 0, if x == 15 { 17 } else { 0 }, 255];
            }
        }
    }
    assert_eq!(
        rendered.proof().video_sha256,
        hex::encode(Sha256::digest(&expected_video))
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
    let path = scratch.join("minimax-frame.png");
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
    assert_eq!(decoded, expected_video[FRAME_BYTES..2 * FRAME_BYTES]);
}
