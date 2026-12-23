//! Verify decoded gamma direction, identity, alpha, and source-clock holds.
use super::*;
use nw_domain::preview::{HEIGHT, WIDTH};

fn gamma(exponent_tenths: u8, enable_keys: Vec<EnableKeyframe>) -> ClipEffect {
    ClipEffect {
        id: id(),
        effect: PictureEffect::Gamma {
            signal_domain: SignalDomain::Rgb8,
            exponent_tenths,
            bypass: false,
            enable_keys,
        },
    }
}

pub(super) async fn exercise(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    limits: MixedProcessLimits<'_>,
) {
    let token = limits.cancel.clone();
    let scratch = limits.workspace.path().to_owned();
    let stack = vec![gamma(
        20,
        vec![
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
    )];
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
        // Squaring the normalized 17, 34, 51 display codes yields 1, 5, 10.
        pixel.copy_from_slice(&[10, 5, 1, 255]);
    }
    assert_eq!(
        result.proof().video_sha256,
        hex::encode(Sha256::digest(expected))
    );
    assert_eq!(
        result.proof().pcm_sha256,
        hex::encode(Sha256::digest(fixture.pcm))
    );

    let pixels = [64, 128, 192, 127].repeat(WIDTH * HEIGHT);
    for (exponent, expected) in [
        (5, [128, 181, 221, 127]),
        (10, [64, 128, 192, 127]),
        (20, [16, 64, 145, 127]),
    ] {
        let stack = [gamma(exponent, Vec::new())];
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
        assert_eq!(graph.is_some(), exponent != 10);
        assert_eq!(actual, expected.repeat(WIDTH * HEIGHT));
    }
}
