//! Apply bounded native morphology to selected straight RGB8 planes.
use nw_domain::projects::effects::{
    InvertChannels, MinimaxDirection, MinimaxOperation, MinimaxSettings,
};
use std::fmt::Write as _;

pub(super) const fn stages(operation: MinimaxOperation) -> (&'static str, Option<&'static str>) {
    match operation {
        MinimaxOperation::Minimum => ("erosion", None),
        MinimaxOperation::Maximum => ("dilation", None),
        MinimaxOperation::Opening => ("erosion", Some("dilation")),
        MinimaxOperation::Closing => ("dilation", Some("erosion")),
    }
}

pub(super) fn append(chain: &mut String, settings: MinimaxSettings, enable: Option<&str>) {
    if settings.radius_pixels == 0 {
        return;
    }
    let coordinates = match settings.direction {
        MinimaxDirection::Both => 255,
        MinimaxDirection::Horizontal => (1 << 3) | (1 << 4),
        MinimaxDirection::Vertical => (1 << 1) | (1 << 6),
    };
    // Planar GBR(A) orders green, blue, and red. Threshold zero copies a plane.
    let [green, blue, red] = [
        InvertChannels::Green,
        InvertChannels::Blue,
        InvertChannels::Red,
    ]
    .map(|channel| {
        u8::from(settings.channels == InvertChannels::Rgb || settings.channels == channel) * 255
    });
    chain.push_str(",format=gbrap");
    let (first, second) = stages(settings.operation);
    for stage in std::iter::once(first).chain(second) {
        for _ in 0..settings.radius_pixels {
            let _ = write!(
                chain,
                ",{stage}=coordinates={coordinates}:threshold0={green}:threshold1={blue}:threshold2={red}:threshold3=0"
            );
            if let Some(enable) = enable {
                let _ = write!(chain, ":enable='{enable}'");
            }
        }
    }
    chain.push_str(",format=bgra");
}
