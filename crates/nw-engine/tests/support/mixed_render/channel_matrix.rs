//! Verify signed mix, clipping, red-row monochrome, alpha, and source holds.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::effects::ChannelMixSettings,
};

fn matrix(settings: ChannelMixSettings, enable_keys: Vec<EnableKeyframe>) -> ClipEffect {
    ClipEffect {
        id: id(),
        effect: PictureEffect::ChannelMix {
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
    let settings = ChannelMixSettings {
        red: [5000, 3500, 1500, 1250],
        green: [-10000, 10000, 0, -500],
        blue: [0, 0, 20000, -2500],
        monochrome: false,
    };
    let stack = vec![matrix(
        settings,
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
        // The signed matrix converts the source RGB 17, 34, 51 to 60, 4, 38.
        pixel.copy_from_slice(&[38, 4, 60, 255]);
    }
    assert_eq!(
        result.proof().video_sha256,
        hex::encode(Sha256::digest(expected))
    );
    assert_eq!(
        result.proof().pcm_sha256,
        hex::encode(Sha256::digest(fixture.pcm))
    );

    let pixels = [
        [0, 0, 0, 4],
        [255, 255, 255, 241],
        [255, 0, 0, 31],
        [17, 34, 51, 127],
    ];
    let repeats = WIDTH * HEIGHT / pixels.len();
    let source = pixels.concat().repeat(repeats);
    for (matrix_settings, expected) in [
        (ChannelMixSettings::default(), pixels),
        (
            settings,
            [
                [32, 0, 0, 4],
                [255, 0, 255, 241],
                [159, 0, 0, 31],
                [60, 4, 38, 127],
            ],
        ),
        (
            ChannelMixSettings {
                monochrome: true,
                ..settings
            },
            [
                [32, 32, 32, 4],
                [255, 255, 255, 241],
                [159, 159, 159, 31],
                [60, 60, 60, 127],
            ],
        ),
    ] {
        let stack = [matrix(matrix_settings, Vec::new())];
        let (actual, graph) = engine
            .effect_monitor_rgba(
                source.clone(),
                &stack,
                point(0),
                scratch.clone(),
                token.clone(),
            )
            .await
            .unwrap();
        assert_eq!(
            graph.is_some(),
            matrix_settings != ChannelMixSettings::default()
        );
        assert_eq!(actual, expected.concat().repeat(repeats));
    }
}
