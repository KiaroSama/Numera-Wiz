//! Lower an opaque retained-canvas crop to FFmpeg without altering the input raster.
use nw_domain::projects::effects::CropMargins;
use std::fmt::Write as _;

pub(super) fn append(
    chain: &mut String,
    margins: CropMargins,
    (width, height): (u32, u32),
    enable: Option<&str>,
) {
    // The monitor and exporter can use different raster sizes. Both round each
    // normalized margin down so a fractional edge never masks a whole extra pixel.
    let pixels = |extent, points| u64::from(extent) * u64::from(points) / 10_000;
    let (width, height, left, top, right, bottom) = (
        u64::from(width),
        u64::from(height),
        pixels(width, margins.left_basis_points),
        pixels(height, margins.top_basis_points),
        pixels(width, margins.right_basis_points),
        pixels(height, margins.bottom_basis_points),
    );
    for (x, y, w, h) in [
        (0, 0, left, height),
        (width - right, 0, right, height),
        (0, 0, width, top),
        (0, height - bottom, width, bottom),
    ] {
        if w == 0 || h == 0 {
            continue;
        }
        write!(
            chain,
            ",drawbox=x={x}:y={y}:w={w}:h={h}:color=black:thickness=fill:replace=1"
        )
        .expect("String formatting is infallible");
        if let Some(enable) = enable {
            write!(chain, ":enable='{enable}'").expect("String formatting is infallible");
        }
    }
}
