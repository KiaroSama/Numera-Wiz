use super::Range;
use crate::{
    DomainError, Result,
    mux::StreamKind,
    records::MediaProbe,
    scopes::{CodeLevels, SignalStatistics},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "video-signaling.estimate";
pub const MAX_SAMPLES: usize = 128;
pub const MAX_SOURCE_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_NATIVE_PIXELS: u64 = 1920 * 1080;
pub const STRIDES: [u16; 3] = [5, 30, 120];
pub const LIMITATION: &str = "Sampled native luma is heuristic evidence. Limited-compatible values can occur in full-range footage; excursions may be footroom, headroom, noise or clipping. Sampling can miss frames, and these observations cannot establish the intended range.";

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub asset_id: String,
    pub stream_index: u32,
    #[schemars(extend("enum" = [5, 30, 120]))]
    pub stride: u16,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        if STRIDES.contains(&self.stride) {
            Ok(())
        } else {
            Err(DomainError::new(
                "INVALID_RANGE_SAMPLING",
                "Sample every 5th, 30th or 120th decoded frame",
            ))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    CompleteAtStride,
    SampleLimitReached,
    DeadlineReached,
}
impl Coverage {
    pub const fn label(self) -> &'static str {
        match self {
            Self::CompleteAtStride => "Complete scan at this stride",
            Self::SampleLimitReached => "Incomplete · sample limit reached",
            Self::DeadlineReached => "Incomplete · processing deadline reached",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Hint {
    LimitedCompatible,
    PossibleFullRange,
    Indeterminate,
    NoSamples,
}
impl Hint {
    pub const fn label(self) -> &'static str {
        match self {
            Self::LimitedCompatible => "Typical samples are compatible with limited range",
            Self::PossibleFullRange => "Typical samples show possible full-range excursions",
            Self::Indeterminate => "Typical sample evidence is indeterminate",
            Self::NoSamples => "No complete sample was observed",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    HeuristicOnly,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeCodes {
    pub y: CodeLevels,
    pub cb: CodeLevels,
    pub cr: CodeLevels,
}

impl TryFrom<SignalStatistics> for NativeCodes {
    type Error = DomainError;

    fn try_from(statistics: SignalStatistics) -> Result<Self> {
        let SignalStatistics { y, cb, cr } = statistics;
        if [y, cb, cr].into_iter().any(|level| {
            level.min > level.p10
                || level.p10 > level.p90
                || level.p90 > level.max
                || !(f64::from(level.min)..=f64::from(level.max)).contains(&level.mean)
        }) {
            return Err(DomainError::new(
                "INVALID_VIDEO_RANGE_OBSERVATION",
                "Original measurements must contain ordered native 8-bit code values",
            ));
        }
        Ok(Self { y, cb, cr })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Sample {
    pub decoded_frame_index: u32,
    pub codes: NativeCodes,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Summary {
    pub hint: Hint,
    pub confidence: Confidence,
    pub limited_compatible_frames: usize,
    pub possible_full_range_frames: usize,
    pub indeterminate_frames: usize,
    pub median_luma_min: Option<f64>,
    pub median_luma_max: Option<f64>,
}

fn hint(minimum: f64, maximum: f64) -> Hint {
    // Median-of-extrema thresholds follow the donor's 8-bit luma heuristic.
    if minimum >= 8.0 && maximum <= 247.0 {
        Hint::LimitedCompatible
    } else if minimum <= 5.0 || maximum >= 250.0 {
        Hint::PossibleFullRange
    } else {
        Hint::Indeterminate
    }
}

impl Summary {
    pub fn from_samples(samples: &[Sample]) -> Self {
        let median = |component: fn(&Sample) -> u8| {
            let mut values: Vec<_> = samples.iter().map(component).collect();
            values.sort_unstable();
            let middle = values.len() / 2;
            let high = f64::from(*values.get(middle)?);
            let low = f64::from(values[(values.len() - 1) / 2]);
            Some((high + low) / 2.0)
        };
        let median_luma_min = median(|sample| sample.codes.y.min);
        let median_luma_max = median(|sample| sample.codes.y.max);
        let mut summary = Self {
            hint: median_luma_min
                .zip(median_luma_max)
                .map_or(Hint::NoSamples, |(min, max)| hint(min, max)),
            confidence: Confidence::HeuristicOnly,
            limited_compatible_frames: 0,
            possible_full_range_frames: 0,
            indeterminate_frames: 0,
            median_luma_min,
            median_luma_max,
        };
        for sample in samples {
            match hint(f64::from(sample.codes.y.min), f64::from(sample.codes.y.max)) {
                Hint::LimitedCompatible => summary.limited_compatible_frames += 1,
                Hint::PossibleFullRange => summary.possible_full_range_frames += 1,
                _ => summary.indeterminate_frames += 1,
            }
        }
        summary
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Report {
    pub asset_id: String,
    pub source_sha256: String,
    pub stream_index: u32,
    pub declared_range: Option<Range>,
    pub stride: u16,
    pub native_bit_depth: u8,
    pub coverage: Coverage,
    pub sample_limit: usize,
    pub summary: Summary,
    pub limitation: String,
    pub ffmpeg_sha256: String,
    pub graph_sha256: String,
    #[schemars(length(max = 128))]
    pub samples: Vec<Sample>,
}

pub fn declared_native_range(probe: &MediaProbe, index: u32) -> Result<Option<Range>> {
    let unsupported = || {
        DomainError::new(
            "VIDEO_RANGE_ESTIMATE_UNSUPPORTED",
            "Range estimation requires an ordinary native 8-bit 4:2:0 video stream up to 2,073,600 pixels",
        )
    };
    if !probe.streams.iter().any(|stream| {
        stream.index == index && stream.kind == StreamKind::Video && !stream.attached_picture()
    }) {
        return Err(unsupported());
    }
    let stream = probe.stream_details.get(&index).ok_or_else(unsupported)?;
    let pixels = stream["width"]
        .as_u64()
        .zip(stream["height"].as_u64())
        .and_then(|(w, h)| w.checked_mul(h));
    if !matches!(stream["pix_fmt"].as_str(), Some("yuv420p" | "yuvj420p"))
        || !pixels.is_some_and(|count| (1..=MAX_NATIVE_PIXELS).contains(&count))
    {
        return Err(unsupported());
    }
    Ok(stream["color_range"].as_str().and_then(Range::from_probe))
}
