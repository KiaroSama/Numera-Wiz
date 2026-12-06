//! Verify decoded levels endpoints, midpoint direction, and source-clock holds.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::effects::LevelsSettings,
};

fn levels(settings: LevelsSettings, enable_keys: Vec<EnableKeyframe>) -> ClipEffect {
    ClipEffect {
        id: id(),
        effect: PictureEffect::Levels {
            signal_domain: SignalDomain::Rgb8,
            settings,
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
    let curve = LevelsSettings {
        input_black: 20,
        input_white: 200,
        output_black: 12,
        output_white: 230,
        gamma_hundredths: 200,
    };
    let stack = vec![levels(
        curve,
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
        // The clipped square-root curve maps display codes 17, 34, 51 to 12, 73, 102.
        pixel.copy_from_slice(&[102, 73, 12, 255]);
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
    for (settings, expected) in [
        (LevelsSettings::default(), [64, 128, 192, 127]),
        (curve, [120, 181, 225, 127]),
        (
            LevelsSettings {
                input_black: 16,
                input_white: 235,
                output_black: 240,
                output_white: 12,
                ..Default::default()
            },
            [190, 123, 57, 127],
        ),
        (
            LevelsSettings {
                input_black: 128,
                input_white: 128,
                output_black: 32,
                output_white: 240,
                ..Default::default()
            },
            [32, 32, 240, 127],
        ),
        (
            LevelsSettings {
                input_black: 128,
                input_white: 32,
                output_black: 32,
                output_white: 240,
                ..Default::default()
            },
            [32, 32, 240, 127],
        ),
    ] {
        let stack = [levels(settings, Vec::new())];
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
        assert_eq!(graph.is_some(), settings != LevelsSettings::default());
        assert_eq!(actual, expected.repeat(WIDTH * HEIGHT));
    }
}
