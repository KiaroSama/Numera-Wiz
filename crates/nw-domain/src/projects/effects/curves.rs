//! Bounded PCHIP control points on the authored RGB8 code grid.
use super::{Result, invalid};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const CURVES_CAPABILITY: &str = "nw.video.color.curves";
pub const MIN_CURVE_POINTS: usize = 2;
pub const MAX_CURVE_POINTS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CurveInterpolation {
    Pchip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    pub input_code: u8,
    pub output_code: u8,
}

impl CurvePoint {
    pub const IDENTITY: [Self; 2] = [
        Self {
            input_code: 0,
            output_code: 0,
        },
        Self {
            input_code: 255,
            output_code: 255,
        },
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurvesSettings {
    pub interpolation: CurveInterpolation,
    /// Apply the master curve after the three channel curves.
    #[schemars(length(min = MIN_CURVE_POINTS, max = MAX_CURVE_POINTS))]
    pub master: Vec<CurvePoint>,
    #[schemars(length(min = MIN_CURVE_POINTS, max = MAX_CURVE_POINTS))]
    pub red: Vec<CurvePoint>,
    #[schemars(length(min = MIN_CURVE_POINTS, max = MAX_CURVE_POINTS))]
    pub green: Vec<CurvePoint>,
    #[schemars(length(min = MIN_CURVE_POINTS, max = MAX_CURVE_POINTS))]
    pub blue: Vec<CurvePoint>,
    /// Optional coverage curve for an opted-in generated straight-alpha foreground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = MIN_CURVE_POINTS, max = MAX_CURVE_POINTS))]
    pub alpha: Option<Vec<CurvePoint>>,
}

impl Default for CurvesSettings {
    fn default() -> Self {
        Self {
            interpolation: CurveInterpolation::Pchip,
            master: CurvePoint::IDENTITY.to_vec(),
            red: CurvePoint::IDENTITY.to_vec(),
            green: CurvePoint::IDENTITY.to_vec(),
            blue: CurvePoint::IDENTITY.to_vec(),
            alpha: None,
        }
    }
}

impl CurvesSettings {
    pub fn validate(&self) -> Result<()> {
        for points in [&self.master, &self.red, &self.green, &self.blue]
            .into_iter()
            .chain(self.alpha.iter())
        {
            if !(MIN_CURVE_POINTS..=MAX_CURVE_POINTS).contains(&points.len()) {
                return Err(invalid("Each curve requires two to sixteen points"));
            }
            if points[0].input_code != 0 || points[points.len() - 1].input_code != 255 {
                return Err(invalid("Curves require input endpoints at 0 and 255"));
            }
            if points
                .windows(2)
                .any(|pair| pair[0].input_code >= pair[1].input_code)
            {
                return Err(invalid("Curve input codes must be strictly increasing"));
            }
        }
        Ok(())
    }
}
