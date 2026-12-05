//! Check decoded Rec.709 luminance and straight alpha on the shared FFmpeg route.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::effects::{MonochromeMethod, MonochromeSignal},
};

pub(super) async fn exercise(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    limits: MixedProcessLimits<'_>,
) {
    let token = limits.cancel.clone();
    let scratch = limits.workspace.path().to_owned();
    let stack = vec![ClipEffect {
        id: id(),
        effect: PictureEffect::Monochrome {
            method: MonochromeMethod::LuminanceMatrix,
            signal_domain: MonochromeSignal::Srgb8,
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
    }];
    let plan = fixture
        .review_first_picture(engine, stack.clone(), &token)
        .await;
    let result = engine
        .verify_mixed_candidate(&plan, fixture.assets, fixture.staged, limits)
        .await
        .unwrap();
    let mut expected = fixture.video.to_vec();
    let frame_bytes = 64 * 48 * 4;
    for pixel in expected[frame_bytes..2 * frame_bytes]
        .as_chunks_mut::<4>()
        .0
    {
        // The source is sRGB (17, 34, 51). Linear Rec.709 luminance encodes to 33.
        pixel.copy_from_slice(&[33, 33, 33, 255]);
    }
    assert_eq!(
        result.proof().video_sha256,
        hex::encode(Sha256::digest(expected))
    );
    assert_eq!(
        result.proof().pcm_sha256,
        hex::encode(Sha256::digest(fixture.pcm))
    );

    let samples = [
        ([255, 0, 0, 31], [127, 127, 127, 31]),
        ([0, 255, 0, 67], [220, 220, 220, 67]),
        ([0, 0, 255, 121], [76, 76, 76, 121]),
        ([20, 110, 210, 239], [111, 111, 111, 239]),
    ];
    let pixels = samples
        .iter()
        .flat_map(|(source, _)| *source)
        .collect::<Vec<_>>()
        .repeat(WIDTH * HEIGHT / samples.len());
    let expected = samples
        .iter()
        .flat_map(|(_, expected)| *expected)
        .collect::<Vec<_>>()
        .repeat(WIDTH * HEIGHT / samples.len());
    for (time, shown) in [(point(0), false), (point(1), true), (point(2), false)] {
        let (actual, graph) = engine
            .effect_monitor_rgba(pixels.clone(), &stack, time, scratch.clone(), token.clone())
            .await
            .unwrap();
        assert_eq!(graph.is_some(), shown);
        let expected = if shown {
            expected.as_slice()
        } else {
            pixels.as_slice()
        };
        assert_eq!(actual.as_slice(), expected);
    }
}
