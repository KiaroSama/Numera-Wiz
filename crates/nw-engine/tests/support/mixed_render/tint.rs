//! Verify decoded tint endpoints, partial mix, alpha, and held picture.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::effects::SrgbTintSettings,
};

fn tint(settings: SrgbTintSettings, enable_keys: Vec<EnableKeyframe>) -> ClipEffect {
    ClipEffect {
        id: id(),
        effect: PictureEffect::TwoColorTint {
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
    let settings = SrgbTintSettings {
        black_rgb: [16, 32, 64],
        white_rgb: [224, 192, 160],
        amount_basis_points: 2500,
    };
    let stack = vec![tint(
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
        // A 25% tint maps source RGB 17, 34, 51 to 23, 39, 57.
        pixel.copy_from_slice(&[57, 39, 23, 255]);
    }
    assert_eq!(
        result.proof().video_sha256,
        hex::encode(Sha256::digest(expected))
    );
    assert_eq!(
        result.proof().pcm_sha256,
        hex::encode(Sha256::digest(fixture.pcm))
    );

    let sources = [[0, 0, 0, 4], [255, 255, 255, 241], [255, 0, 0, 31]];
    let repeats = WIDTH * HEIGHT / sources.len();
    let pixels = sources.concat().repeat(repeats);
    for (amount_basis_points, expected) in [
        (0, sources),
        (
            2500,
            [[4, 8, 16, 4], [247, 239, 231, 241], [221, 28, 28, 31]],
        ),
        (
            10_000,
            [[16, 32, 64, 4], [224, 192, 160, 241], [120, 112, 112, 31]],
        ),
    ] {
        let stack = [tint(
            SrgbTintSettings {
                amount_basis_points,
                ..settings
            },
            Vec::new(),
        )];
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
        assert_eq!(graph.is_some(), amount_basis_points != 0);
        assert_eq!(actual, expected.concat().repeat(repeats));
    }
}
