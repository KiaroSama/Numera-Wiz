//! Compare clipped channel arithmetic in the decoded export, still and monitor.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::effects::{ArithmeticOperation, ArithmeticOverflow},
};

pub(super) async fn exercise<'a>(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    limits: &impl Fn() -> MixedProcessLimits<'a>,
) {
    let token = limits().cancel.clone();
    let scratch = limits().workspace.path().to_owned();
    let operands = [250, 10, 7];
    let stack = [ClipEffect {
        id: id(),
        effect: PictureEffect::Arithmetic {
            operation: ArithmeticOperation::Add,
            operands_rgb: operands,
            signal_domain: SignalDomain::Rgb8,
            overflow: ArithmeticOverflow::Clip,
            bypass: false,
            enable_keys: vec![
                EnableKeyframe {
                    id: id(),
                    source_time: point(0),
                    enabled: false,
                },
                EnableKeyframe {
                    id: id(),
                    source_time: point(1),
                    enabled: true,
                },
            ],
        },
    }];
    let plan = fixture
        .review_first_picture(engine, stack.to_vec(), &token)
        .await;
    let rendered = engine
        .verify_mixed_candidate(&plan, fixture.assets, fixture.staged, limits())
        .await
        .unwrap();
    const FRAME_BYTES: usize = 64 * 48 * 4;
    let mut expected = fixture.video.to_vec();
    let processed = &mut expected[FRAME_BYTES..2 * FRAME_BYTES];
    for pixel in processed.as_chunks_mut::<4>().0 {
        assert_eq!(&*pixel, &[51, 34, 17, 255]);
        // Decode order is BGRA. Only the second frame is inside the source hold.
        pixel.copy_from_slice(&[58, 44, 255, 255]);
    }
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
    let path = scratch.join("channel-arithmetic-frame.png");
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

    let pixels = [
        [0_u8, 1, 2, 0],
        [17, 34, 51, 127],
        [250, 253, 255, 255],
        [4, 90, 8, 31],
    ];
    let repeats = WIDTH * HEIGHT / pixels.len();
    let source = pixels.concat().repeat(repeats);
    let adjusted = pixels.map(|mut pixel| {
        for (channel, operand) in pixel[..3].iter_mut().zip(operands) {
            *channel = channel.saturating_add(operand);
        }
        pixel
    });
    for (at, expected, filtered) in [(point(0), pixels, false), (point(1), adjusted, true)] {
        let (actual, graph) = engine
            .effect_monitor_rgba(source.clone(), &stack, at, scratch.clone(), token.clone())
            .await
            .unwrap();
        assert_eq!(graph.is_some(), filtered);
        assert_eq!(actual, expected.concat().repeat(repeats));
    }
}
