//! Lower typed RGB8 knots to FFmpeg's native PCHIP filter.
use nw_domain::projects::effects::{CurveInterpolation, CurvePoint, CurvesSettings};
use std::fmt::Write as _;

pub(super) const FILTER: &str = "curves";

pub(super) fn options(settings: &CurvesSettings) -> Option<String> {
    let mut channels = [
        ("master", &settings.master),
        ("red", &settings.red),
        ("green", &settings.green),
        ("blue", &settings.blue),
    ]
    .into_iter()
    .filter(|(_, points)| points.as_slice() != CurvePoint::IDENTITY.as_slice())
    .peekable();
    channels.peek()?;
    let mut options = String::from(match settings.interpolation {
        CurveInterpolation::Pchip => "interp=pchip",
    });
    for (channel, points) in channels {
        append_points(&mut options, channel, points);
    }
    Some(options)
}

pub(super) fn append_points(options: &mut String, channel: &str, points: &[CurvePoint]) {
    write!(options, ":{channel}='").expect("String formatting cannot fail");
    for (index, point) in points.iter().enumerate() {
        if index != 0 {
            options.push(' ');
        }
        // The native parser truncates x*255 before testing adjacent knots.
        // Keep enough decimal places to round-trip every normalized RGB8 code.
        let input = f64::from(point.input_code) / 255.0;
        let output = f64::from(point.output_code) / 255.0;
        write!(options, "{input:.20}/{output:.20}").expect("String formatting cannot fail");
    }
    options.push('\'');
}
