//! Bounded signal scope captures from the exact rendered timeline monitor.
use crate::{
    preview::FrameOrigin,
    projects::{EntityId, ProjectId, Revision},
    time::{Rational, TimeRange},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "analysis.scopes.request";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    LumaHistogram,
    LumaWaveform,
    RgbParade,
    ChromaVectorscope,
}

impl ScopeKind {
    pub const fn dimensions(self) -> (usize, usize) {
        match self {
            Self::LumaHistogram => (256, 128),
            Self::LumaWaveform => (160, 256),
            Self::RgbParade => (240, 128),
            Self::ChromaVectorscope => (192, 192),
        }
    }

    pub const fn rgba_bytes(self) -> usize {
        let (width, height) = self.dimensions();
        width * height * 4
    }

    pub const fn signal_profile(self) -> SignalProfile {
        match self {
            Self::RgbParade => SignalProfile::MonitorRgb8FullRange,
            Self::LumaHistogram | Self::LumaWaveform | Self::ChromaVectorscope => {
                SignalProfile::MonitorRgb8ToBt709Limited
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignalProfile {
    MonitorRgb8ToBt709Limited,
    MonitorRgb8FullRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopeRequest {
    pub sequence_id: EntityId,
    pub revision: Revision,
    #[serde(deserialize_with = "crate::media::read_rational")]
    pub at: Rational,
    pub kind: ScopeKind,
    pub generation: u32,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopeResult {
    pub project_id: ProjectId,
    pub selection: ScopeRequest,
    pub interval: TimeRange,
    pub origin: FrameOrigin,
    pub original_source_pts: Option<Rational>,
    pub signal_profile: SignalProfile,
    pub component_sha256: String,
    pub graph_sha256: String,
    pub monitor_rgba_sha256: String,
    pub rgba_sha256: String,
    pub width: usize,
    pub height: usize,
    #[schemars(length(min = 1, max = 218456))]
    pub rgba_base64: String,
}

impl ScopeResult {
    pub fn verified_rgba(&self) -> crate::Result<Vec<u8>> {
        let kind = self.selection.kind;
        let size = kind.rgba_bytes();
        if (self.width, self.height) != kind.dimensions()
            || self.rgba_base64.len() != size.div_ceil(3) * 4
            || self.signal_profile != kind.signal_profile()
        {
            return Err(crate::DomainError::new(
                "INVALID_RESPONSE",
                "Invalid signal scope raster dimensions or color range",
            ));
        }
        let rgba = STANDARD.decode(&self.rgba_base64).map_err(|_| {
            crate::DomainError::new("INVALID_RESPONSE", "Invalid signal scope pixel encoding")
        })?;
        if rgba.len() != size || crate::projects::hash(&rgba) != self.rgba_sha256 {
            return Err(crate::DomainError::new(
                "ARTIFACT_CHANGED",
                "Signal scope pixel identity differs from the owner result",
            ));
        }
        Ok(rgba)
    }
}

pub const STATISTICS_COMMAND: &str = "analysis.scopes.statistics";

#[derive(Debug, Clone, Eq, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatisticsRequest {
    pub sequence_id: EntityId,
    pub revision: Revision,
    #[serde(deserialize_with = "crate::media::read_rational")]
    pub at: Rational,
    pub generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeLevels {
    pub min: u8,
    pub p10: u8,
    pub mean: f64,
    pub p90: u8,
    pub max: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignalStatistics {
    pub y: CodeLevels,
    pub cb: CodeLevels,
    pub cr: CodeLevels,
}

impl SignalStatistics {
    pub fn validate(&self) -> crate::Result<()> {
        for (level, upper) in [(self.y, 235), (self.cb, 240), (self.cr, 240)] {
            if level.min < 16
                || level.max > upper
                || level.min > level.p10
                || level.p10 > level.p90
                || level.p90 > level.max
                || !(f64::from(level.min)..=f64::from(level.max)).contains(&level.mean)
            {
                return Err(crate::DomainError::new(
                    "INVALID_SIGNAL_STATISTICS",
                    "Signal statistics exceed their ordered 8-bit BT.709 limited range",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatisticsResult {
    pub project_id: ProjectId,
    pub selection: StatisticsRequest,
    pub interval: TimeRange,
    pub origin: FrameOrigin,
    pub original_source_pts: Option<Rational>,
    pub signal_profile: SignalProfile,
    pub component_sha256: String,
    pub graph_sha256: String,
    pub monitor_rgba_sha256: String,
    pub statistics: SignalStatistics,
}
