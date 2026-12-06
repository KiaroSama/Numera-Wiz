//! Compare every admitted arithmetic mode against an independent RGB8 oracle.
use super::*;
use nw_domain::projects::effects::{ArithmeticOperation, ArithmeticOverflow};

pub(super) async fn prove(engine: &Engine, scratch: &Path) -> Vec<Value> {
    let input: Vec<_> = (0..preview::WIDTH * preview::HEIGHT)
        .flat_map(|index| {
            let value = index % 256;
            [
                value,
                (value * 137 + 19) % 256,
                255 - value,
                (value * 61 + 23) % 256,
            ]
            .map(|channel| u8::try_from(channel).unwrap())
        })
        .collect();
    assert_eq!(input.len(), preview::RGBA_BYTES);
    let mut evidence = Vec::with_capacity(2 * ArithmeticOperation::ALL.len());
    let mut failures = Vec::new();
    for operation in ArithmeticOperation::ALL {
        for operands_rgb in [[0, 127, 255], [241, 37, 129]] {
            let expected: Vec<_> = input
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, a]| {
                    [
                        arithmetic(operation, r, operands_rgb[0]),
                        arithmetic(operation, g, operands_rgb[1]),
                        arithmetic(operation, b, operands_rgb[2]),
                        a,
                    ]
                })
                .collect();
            let observed = engine
                .effect_monitor_rgba(
                    input.clone(),
                    &[ClipEffect {
                        id: EntityId::parse(uuid::Uuid::new_v4().to_string()).unwrap(),
                        effect: PictureEffect::Arithmetic {
                            signal_domain: SignalDomain::Rgb8,
                            operation,
                            operands_rgb,
                            overflow: ArithmeticOverflow::Clip,
                            bypass: false,
                            enable_keys: Vec::new(),
                        },
                    }],
                    Rational::ZERO,
                    scratch.to_path_buf(),
                    CancellationToken::new(),
                )
                .await;
            match observed {
                Ok((actual, Some(graph_sha256))) if actual == expected => {
                    evidence.push(json!({
                        "operation":operation, "operands_rgb":operands_rgb,
                        "decoded_sha256":projects::hash(&actual),
                        "graph_sha256":graph_sha256,
                        "rgb_and_alpha_verified":true,
                    }));
                }
                Ok((actual, graph)) => failures.push(json!({
                    "operation":operation, "operands_rgb":operands_rgb,
                    "graph_present":graph.is_some(), "actual_sha256":projects::hash(&actual),
                    "expected_sha256":projects::hash(&expected),
                })),
                Err(error) => failures.push(json!({
                    "operation":operation, "operands_rgb":operands_rgb, "code":error.code,
                })),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Channel arithmetic mismatches: {failures:?}"
    );
    evidence
}

fn arithmetic(operation: ArithmeticOperation, sample: u8, operand: u8) -> u8 {
    fn scaled_product(a: u8, b: u8) -> u8 {
        let product = u16::from(a) * u16::from(b);
        let rounded = product / 255 + u16::from(product % 255 >= 128);
        u8::try_from(rounded).unwrap()
    }
    match operation {
        ArithmeticOperation::And => sample & operand,
        ArithmeticOperation::Or => sample | operand,
        ArithmeticOperation::Xor => sample ^ operand,
        ArithmeticOperation::Add => sample.saturating_add(operand),
        ArithmeticOperation::Subtract => sample.saturating_sub(operand),
        ArithmeticOperation::Difference => sample.abs_diff(operand),
        ArithmeticOperation::Min => sample.min(operand),
        ArithmeticOperation::Max => sample.max(operand),
        ArithmeticOperation::BlockAbove => sample * u8::from(sample <= operand),
        ArithmeticOperation::BlockBelow => sample * u8::from(sample >= operand),
        ArithmeticOperation::Slice => u8::MAX * u8::from(sample >= operand),
        ArithmeticOperation::Multiply => scaled_product(sample, operand),
        ArithmeticOperation::Screen => {
            u8::MAX - scaled_product(u8::MAX - sample, u8::MAX - operand)
        }
    }
}
