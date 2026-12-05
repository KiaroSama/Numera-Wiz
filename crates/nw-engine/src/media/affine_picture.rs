//! Lower integer quarter turns and position to one fixed-canvas FFmpeg affine pass.
use nw_domain::projects::effects::{AffinePlacement, QuarterTurn};
use std::fmt::Write as _;

pub(super) fn append(chain: &mut String, placement: AffinePlacement, enable: Option<&str>) {
    if placement == AffinePlacement::default() {
        return;
    }
    let displacement = |dimension, points: i16| {
        let magnitude = points.unsigned_abs();
        let sign = if points < 0 { "-" } else { "" };
        format!("{sign}floor(({dimension}*{magnitude}+5000)/10000)")
    };
    let dx = displacement("W", placement.horizontal_basis_points);
    let dy = displacement("H", placement.vertical_basis_points);
    let x = format!("(X-({dx}))");
    let y = format!("(Y-({dy}))");
    // Sequence and monitor rasters are even-sized, so the center offsets of
    // either axis are integral. The inverse map never interpolates a pixel.
    let center_sum = "(W+H-2)/2";
    let (source_x, source_y) = match placement.rotation {
        QuarterTurn::None => (x, y),
        QuarterTurn::Clockwise90 => (format!("{y}+(W-H)/2"), format!("{center_sum}-{x}")),
        QuarterTurn::Counterclockwise90 => (format!("{center_sum}-{y}"), format!("{x}+(H-W)/2")),
        QuarterTurn::HalfTurn => (format!("W-1-{x}"), format!("H-1-{y}")),
    };
    let inside = format!("between({source_x},0,W-1)*between({source_y},0,H-1)");
    chain.push_str(",format=gbrap,geq=");
    for (field, plane, matte) in [
        ("r", "r", 0),
        ("g", "g", 0),
        ("b", "b", 0),
        ("a", "alpha", 255),
    ] {
        write!(
            chain,
            "{field}='if({inside},{plane}({source_x},{source_y}),{matte})':"
        )
        .expect("String formatting is infallible");
    }
    chain.push_str("interpolation=nearest");
    if let Some(enable) = enable {
        write!(chain, ":enable='{enable}'").expect("String formatting is infallible");
    }
    chain.push_str(",format=bgra");
}
