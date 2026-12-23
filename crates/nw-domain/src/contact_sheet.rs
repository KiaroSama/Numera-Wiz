//! Exact percentage samples of a completed, bounded registered video scan.
use crate::{
    DomainError, Result,
    interchange::decode_binary_document,
    mux::StreamKind,
    preview::FrameTiming,
    projects::{hash, validate_id},
    records::Asset,
    time::Rational,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const COMMAND: &str = "media.contact_sheet";
pub const PERCENTAGES: [u8; 5] = [10, 25, 50, 75, 90];
pub const THUMB_WIDTH: usize = 96;
pub const THUMB_HEIGHT: usize = 54;
pub const WIDTH: usize = 3 * THUMB_WIDTH;
pub const HEIGHT: usize = 2 * THUMB_HEIGHT;
pub const MAX_INLINE_BYTES: usize = 132 * 1024;
const MAX_INPUT_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PIXEL_COUNT: u64 = 3840 * 2160;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub asset_id: String,
    pub stream_index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clock {
    pub time_base: Rational,
    pub frame_rate: Rational,
    pub duration: Rational,
    pub frame_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub percentage: u8,
    pub percentage_at: Rational,
    pub frame_index: u32,
    pub observed_pts: Rational,
}

fn unsupported(message: &str) -> DomainError {
    DomainError::new("CONTACT_SHEET_UNSUPPORTED", message)
}

fn timing_changed() -> DomainError {
    DomainError::new(
        "CONTACT_SHEET_TIMING",
        "Decoded frames do not prove the complete, zero-origin constant cadence",
    )
}

fn integer(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

fn ratio(value: &Value) -> Option<Rational> {
    let (num, den) = value.as_str()?.split_once('/')?;
    Rational::new(num.parse().ok()?, den.parse().ok()?).ok()
}

impl Input {
    pub fn clock(&self, asset: &Asset) -> Result<Clock> {
        validate_id(&self.asset_id)?;
        if self.asset_id != asset.id
            || asset.probe.is_still_image()
            || !asset.probe.streams.iter().any(|stream| {
                stream.index == self.stream_index
                    && stream.kind == StreamKind::Video
                    && !stream.attached_picture()
            })
        {
            return Err(unsupported("Select an original timed video stream"));
        }
        let bounded = asset
            .identity
            .bytes
            .parse::<u64>()
            .is_ok_and(|bytes| bytes <= MAX_INPUT_BYTES);
        if !bounded {
            return Err(unsupported(
                "Contact sheets support registered originals up to 128 MiB",
            ));
        }
        let details = asset
            .probe
            .stream_details
            .get(&self.stream_index)
            .ok_or_else(|| unsupported("The selected video has no registered clock"))?;
        let pixels = details["width"]
            .as_u64()
            .zip(details["height"].as_u64())
            .and_then(|(width, height)| width.checked_mul(height));
        if !pixels.is_some_and(|pixels| (1..=MAX_PIXEL_COUNT).contains(&pixels)) {
            return Err(unsupported(
                "The selected video exceeds the admitted decoded raster",
            ));
        }
        let (Some(time_base), Some(frame_rate), Some(duration_ticks), Some(0)) = (
            ratio(&details["time_base"]),
            ratio(&details["avg_frame_rate"]),
            integer(&details["duration_ts"]),
            integer(&details["start_pts"]),
        ) else {
            return Err(unsupported(
                "A positive declared duration and exact zero-origin stream clock are required",
            ));
        };
        let duration = time_base.checked_mul(Rational::new(duration_ticks, 1)?)?;
        let frames = duration.checked_mul(frame_rate)?;
        let frame_count = u32::try_from(frames.numerator()).unwrap_or_default();
        let clock = Clock {
            time_base,
            frame_rate,
            duration,
            frame_count,
        };
        clock.period()?;
        Ok(clock)
    }
}

impl Clock {
    fn period(&self) -> Result<Rational> {
        let minimum = Rational::new(1, 1)?;
        if self.time_base <= Rational::ZERO
            || self.frame_rate < minimum
            || self.frame_rate > Rational::new(120, 1)?
            || self.duration <= Rational::ZERO
            || self.duration > Rational::new(60, 1)?
            || !(5..=100).contains(&self.frame_count)
            || self.duration.checked_mul(self.frame_rate)?
                != Rational::new(i64::from(self.frame_count), 1)?
        {
            return Err(unsupported(
                "The exact range must fit 5–100 frames, 1–120 fps and at most 60 seconds",
            ));
        }
        Rational::new(self.frame_rate.denominator(), self.frame_rate.numerator())
    }

    pub fn samples(&self) -> Result<Vec<Sample>> {
        let period = self.period()?;
        PERCENTAGES
            .into_iter()
            .map(|percentage| {
                let frame_index = self.frame_count * u32::from(percentage) / 100;
                let percentage_at = self
                    .duration
                    .checked_mul(Rational::new(i64::from(percentage), 100)?)?;
                let observed_pts = period.checked_mul(Rational::new(i64::from(frame_index), 1)?)?;
                Ok(Sample {
                    percentage,
                    percentage_at,
                    frame_index,
                    observed_pts,
                })
            })
            .collect()
    }

    pub fn verify_timings(&self, frames: &[FrameTiming]) -> Result<Vec<Sample>> {
        let period = self.period()?;
        if frames.len() != self.frame_count as usize {
            return Err(timing_changed());
        }
        for (index, frame) in frames.iter().enumerate() {
            let pts = period.checked_mul(Rational::new(index as i64, 1)?)?;
            if frame.time_base != self.time_base
                || frame.pts != Some(pts)
                || frame.duration != Some(period)
            {
                return Err(timing_changed());
            }
        }
        self.samples()
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export {
    #[schemars(extend("const" = 1))]
    pub schema_version: u32,
    pub selection: Input,
    pub clock: Clock,
    pub samples: Vec<Sample>,
    pub source_sha256: String,
    pub component_sha256: String,
    pub encoded_bytes: usize,
    pub encoded_sha256: String,
    pub png_base64: String,
}

impl Export {
    pub fn captured(
        selection: Input,
        clock: Clock,
        samples: Vec<Sample>,
        source_sha256: String,
        component_sha256: String,
        bytes: &[u8],
    ) -> Result<Self> {
        let result = Self {
            schema_version: 1,
            selection,
            clock,
            samples,
            source_sha256,
            component_sha256,
            encoded_bytes: bytes.len(),
            encoded_sha256: hash(bytes),
            png_base64: STANDARD.encode(bytes),
        };
        result.verify(bytes)?;
        Ok(result)
    }

    pub fn bytes(&self) -> Result<Vec<u8>> {
        let bytes = decode_binary_document(&self.png_base64, MAX_INLINE_BYTES)?;
        self.verify(&bytes)?;
        Ok(bytes)
    }

    fn verify(&self, bytes: &[u8]) -> Result<()> {
        validate_id(&self.selection.asset_id)?;
        let width = (WIDTH as u32).to_be_bytes();
        let height = (HEIGHT as u32).to_be_bytes();
        let valid_raster = bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR")
            && bytes.get(16..20) == Some(width.as_slice())
            && bytes.get(20..24) == Some(height.as_slice())
            && bytes.get(24..26) == Some(b"\x08\x06".as_slice())
            && bytes.ends_with(b"\x00\x00\x00\x00IEND\xaeB\x60\x82");
        let digest = |text: &str| {
            text.len() == 64
                && text
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        };
        if self.schema_version != 1
            || self.samples != self.clock.samples()?
            || self.encoded_bytes != bytes.len()
            || bytes.len() > MAX_INLINE_BYTES
            || !valid_raster
            || self.encoded_sha256 != hash(bytes)
            || !digest(&self.source_sha256)
            || !digest(&self.component_sha256)
        {
            return Err(DomainError::new(
                "ARTIFACT_CHANGED",
                "Contact sheet differs from its verified sample grid or encoded bytes",
            ));
        }
        Ok(())
    }
}
