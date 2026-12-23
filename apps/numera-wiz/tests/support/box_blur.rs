#[path = "box_blur/arithmetic.rs"]
mod arithmetic;
#[path = "box_blur/sequence.rs"]
mod sequence;
use nw_domain::{
    preview,
    projects::{
        self, EntityId,
        effects::{BoxBlurStrength, ClipEffect, PictureEffect, SignalDomain},
    },
    time::Rational,
};
use nw_engine::Engine;
use nw_platform::process;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const TIMEOUT: Duration = Duration::from_secs(30);
const LEFT: [u8; 3] = [0, 24, 80];
const RIGHT: [u8; 3] = [255, 215, 120];

fn source_pixels(width: usize, height: usize, alpha: bool) -> Vec<u8> {
    (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                let [r, g, b] = if x < width / 2 { LEFT } else { RIGHT };
                [
                    r,
                    g,
                    b,
                    if alpha {
                        ((x + y * 17) % 256) as u8
                    } else {
                        255
                    },
                ]
            })
        })
        .collect()
}

fn independent_average(input: &[u8], actual: &[u8], width: usize, radius: usize) {
    assert_eq!(input.len(), actual.len());
    let (input, input_tail) = input.as_chunks::<4>();
    let (actual, actual_tail) = actual.as_chunks::<4>();
    assert!(input_tail.is_empty() && actual_tail.is_empty());
    let taps = 2 * radius + 1;
    for (index, (original, observed)) in input.iter().zip(actual).enumerate() {
        let x = index % width;
        let right = (x + radius + 1).saturating_sub(width / 2).min(taps);
        for channel in 0..3 {
            let numerator =
                usize::from(LEFT[channel]) * (taps - right) + usize::from(RIGHT[channel]) * right;
            assert!(
                (usize::from(observed[channel]) * taps).abs_diff(numerator) <= taps,
                "Channel {channel} at column {x} differs from the independent average",
            );
        }
        assert_eq!(observed[3], original[3], "Alpha differs at pixel {index}");
    }
}

async fn ffmpeg(bin: &Path, args: &[&str], max: usize) -> Vec<u8> {
    process::run(
        &bin.join("ffmpeg"),
        &args.iter().copied().map(str::to_owned).collect::<Vec<_>>(),
        TIMEOUT,
        max,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

pub(super) async fn journey(parent: &Path) -> Value {
    let components = PathBuf::from(
        std::env::var_os("NW_CAPTION_COMPONENTS").expect("Hosted standard CPU media components"),
    );
    let scratch = nw_platform::security::private_directory(&parent.join("box-blur")).unwrap();
    let engine = Engine::new(components.join("ffmpeg"), components.join("ffprobe"))
        .await
        .unwrap();
    let monitor = source_pixels(preview::WIDTH, preview::HEIGHT, true);
    let mut cases = Vec::new();
    for strength in BoxBlurStrength::ALL {
        let (actual, graph) = engine
            .effect_monitor_rgba(
                monitor.clone(),
                &[ClipEffect {
                    id: EntityId::parse(uuid::Uuid::new_v4().to_string()).unwrap(),
                    effect: PictureEffect::BoxBlur {
                        signal_domain: SignalDomain::Rgb8,
                        strength,
                        bypass: false,
                        enable_keys: Vec::new(),
                    },
                }],
                Rational::ZERO,
                scratch.clone(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert!(graph.is_some());
        independent_average(
            &monitor,
            &actual,
            preview::WIDTH,
            strength.radius() as usize,
        );
        cases.push(json!({"strength":strength,"rgb_and_alpha_verified":true,"decoded_sha256":projects::hash(&actual)}));
    }
    let arithmetic_monitor = arithmetic::prove(&engine, &scratch).await;
    let (blur, arithmetic) = sequence::prove(&components, &scratch).await;
    json!({
        "monitor_cases":cases, "sequence_frames":blur,
        "channel_arithmetic_frames":arithmetic, "channel_arithmetic_monitor":arithmetic_monitor,
    })
}
