//! Verify decoded levels, alpha, source-clock holds and stack order.
use super::*;
use nw_domain::preview::{HEIGHT, WIDTH};

pub(super) async fn exercise(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    limits: MixedProcessLimits<'_>,
) {
    let token = limits.cancel.clone();
    let scratch = limits.workspace.path().to_owned();
    let posterize = |enable_keys| ClipEffect {
        id: id(),
        effect: PictureEffect::Posterize {
            signal_domain: SignalDomain::Rgb8,
            levels: 4,
            bypass: false,
            enable_keys,
        },
    };
    let stack = vec![posterize(vec![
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
    ])];
    let plan = fixture.review_first_picture(engine, stack, &token).await;
    let result = engine
        .verify_mixed_candidate(&plan, fixture.assets, fixture.staged, limits)
        .await
        .unwrap();
    let frame_bytes = 64 * 48 * 4;
    let mut expected = fixture.video.to_vec();
    for pixel in expected[frame_bytes..2 * frame_bytes]
        .as_chunks_mut::<4>()
        .0
    {
        // Codes 17, 34, 51 become 0, 0, 85. The verified encoder exposes BGRA.
        pixel.copy_from_slice(&[85, 0, 0, 255]);
    }
    assert_eq!(
        result.proof().video_sha256,
        hex::encode(Sha256::digest(expected))
    );
    assert_eq!(
        result.proof().pcm_sha256,
        hex::encode(Sha256::digest(fixture.pcm))
    );

    let brightness = || ClipEffect {
        id: id(),
        effect: PictureEffect::BrightnessContrast {
            signal_domain: SignalDomain::Rgb8,
            brightness_steps: 20,
            contrast_basis_points: 10_000,
            bypass: false,
            enable_keys: Vec::new(),
        },
    };
    let pixels = [17, 34, 51, 127].repeat(WIDTH * HEIGHT);
    for (stack, expected) in [
        ([brightness(), posterize(Vec::new())], [0, 85, 85, 127]),
        ([posterize(Vec::new()), brightness()], [20, 20, 105, 127]),
    ] {
        let (actual, graph) = engine
            .effect_monitor_rgba(
                pixels.clone(),
                &stack,
                point(0),
                scratch.clone(),
                token.clone(),
            )
            .await
            .unwrap();
        assert!(graph.is_some());
        assert_eq!(actual, expected.repeat(WIDTH * HEIGHT));
    }
}
