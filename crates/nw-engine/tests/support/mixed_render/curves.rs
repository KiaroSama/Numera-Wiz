//! Witness native PCHIP in the common encoded picture and RGBA monitor paths.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::effects::{CurvePoint, CurvesSettings, MAX_CURVE_POINTS},
    time::Rational,
};

fn knots(values: &[(u8, u8)]) -> Vec<CurvePoint> {
    values
        .iter()
        .map(|&(input_code, output_code)| CurvePoint {
            input_code,
            output_code,
        })
        .collect()
}

fn effect(settings: CurvesSettings, enable_keys: Vec<EnableKeyframe>) -> ClipEffect {
    ClipEffect {
        id: id(),
        effect: PictureEffect::Curves {
            signal_domain: SignalDomain::Rgb8,
            settings,
            bypass: false,
            enable_keys,
        },
    }
}

fn reject_invalid_curves() {
    let oversized = (0..MAX_CURVE_POINTS)
        .map(|code| (code as u8, 0))
        .chain([(255, 255)])
        .collect::<Vec<_>>();
    for red in [
        knots(&[(0, 0)]),
        knots(&[(1, 0), (255, 255)]),
        knots(&[(0, 0), (3, 200), (3, 30), (255, 255)]),
        knots(&oversized),
    ] {
        assert!(
            CurvesSettings {
                red,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
    let baseline = serde_json::to_value(effect(CurvesSettings::default(), vec![]).effect).unwrap();
    assert_eq!(baseline["capability_id"], "nw.video.color.curves");
    assert!(baseline["settings"].get("alpha").is_none());
    let mut curved_alpha = baseline.clone();
    curved_alpha["settings"]["alpha"] = json!(CurvePoint::IDENTITY);
    let effect = serde_json::from_value::<PictureEffect>(curved_alpha).unwrap();
    assert!(effect.has_alpha_curve());
    effect.validate().unwrap();
    let mut unsupported = baseline.clone();
    unsupported["settings"]["coverage"] = json!(CurvePoint::IDENTITY);
    assert!(serde_json::from_value::<PictureEffect>(unsupported).is_err());
    let mut invalid = baseline;
    invalid["settings"]["master"][0]["input_code"] = json!(256);
    assert!(serde_json::from_value::<PictureEffect>(invalid).is_err());
}

pub(super) async fn exercise(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    limits: MixedProcessLimits<'_>,
) {
    reject_invalid_curves();
    let token = limits.cancel.clone();
    let scratch = limits.workspace.path().to_owned();
    let settings = CurvesSettings {
        master: knots(&[(0, 255), (255, 0)]),
        red: knots(&[(0, 0), (17, 80), (255, 255)]),
        green: knots(&[(0, 255), (34, 101), (255, 0)]),
        blue: knots(&[(0, 20), (51, 190), (255, 255)]),
        ..Default::default()
    };
    let stack = vec![effect(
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
    assert!(stack[0].effect.enabled_at(point(-1)));
    assert!(!stack[0].effect.enabled_at(point(0)));
    assert!(!stack[0].effect.enabled_at(Rational::new(1, 8).unwrap()));
    assert!(stack[0].effect.enabled_at(point(1)));
    assert!(stack[0].effect.enabled_at(point(2)));
    let plan = fixture
        .review_first_picture(engine, stack.clone(), &token)
        .await;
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
        // Channel knots yield RGB 80, 101, 190, then the master inverts each code.
        pixel.copy_from_slice(&[65, 154, 175, 255]);
    }
    assert_eq!(
        result.proof().video_sha256,
        hex::encode(Sha256::digest(expected))
    );
    assert_eq!(
        result.proof().pcm_sha256,
        hex::encode(Sha256::digest(fixture.pcm))
    );
    drop(result);

    let original = [17, 34, 51, 127].repeat(WIDTH * HEIGHT);
    for (frame, expected) in [(0, [17, 34, 51, 127]), (1, [175, 154, 65, 127])] {
        let (rgba, graph) = engine
            .effect_monitor_rgba(
                original.clone(),
                &stack,
                point(frame),
                scratch.clone(),
                token.clone(),
            )
            .await
            .unwrap();
        assert_eq!(graph.is_some(), frame != 0);
        assert!(rgba == expected.repeat(WIDTH * HEIGHT));
    }
    let mut bypassed = stack[0].clone();
    let PictureEffect::Curves { bypass, .. } = &mut bypassed.effect else {
        unreachable!("The fixture constructed a curves effect");
    };
    *bypass = true;
    let untouched = engine
        .effect_monitor_rgba(
            original.clone(),
            std::slice::from_ref(&bypassed),
            point(1),
            scratch.clone(),
            token.clone(),
        )
        .await
        .unwrap();
    assert!(untouched.0 == original && untouched.1.is_none());

    let flip = ClipEffect {
        id: id(),
        effect: PictureEffect::FlipHorizontal {
            bypass: false,
            enable_keys: vec![],
        },
    };
    let moving_pixel = [191, 115, 35, 223];
    let mut flip_input = original.clone();
    flip_input[..4].copy_from_slice(&moving_pixel);
    let mut flipped = original.clone();
    flipped[(WIDTH - 1) * 4..WIDTH * 4].copy_from_slice(&moving_pixel);
    let (pixels, graph) = engine
        .effect_monitor_rgba(
            flip_input,
            &[flip, bypassed],
            point(2),
            scratch.clone(),
            token.clone(),
        )
        .await
        .unwrap();
    assert!(pixels == flipped && graph.is_some());

    let detailed = [effect(
        CurvesSettings {
            red: knots(&[(0, 0), (2, 200), (3, 30), (255, 255)]),
            green: knots(&[(0, 0), (64, 64), (128, 0), (255, 255)]),
            ..Default::default()
        },
        vec![],
    )];
    let input = [2, 80, 51, 19, 3, 96, 51, 127, 3, 112, 51, 242];
    let pixels = input.repeat(WIDTH * HEIGHT / 3 + 1)[..original.len()].to_vec();
    let (rgba, _) = engine
        .effect_monitor_rgba(pixels, &detailed, point(0), scratch, token)
        .await
        .unwrap();
    // The middle Hermite interval has zero slopes at both ends. Its three
    // sampled green codes are 54, 32 and 10 independent of FFmpeg's evaluator.
    let expected =
        [200, 54, 51, 19, 30, 32, 51, 127, 30, 10, 51, 242].repeat(WIDTH * HEIGHT / 3 + 1);
    assert!(
        rgba.as_slice() == &expected[..original.len()],
        "PCHIP between-knot samples, adjacent endpoints or retained channels differ"
    );
}
