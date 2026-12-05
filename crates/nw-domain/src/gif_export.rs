use crate::{
    DomainError, Result,
    media::MediaSettings,
    projects::{self, EntityId, ProjectId, Revision},
    time::{Rational, TimeRange},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "timeline.gif";
pub const MAX_INLINE_BYTES: usize = 96 * 1024;
pub const MAX_INTERMEDIATE_BYTES: u64 = 64 * 1024 * 1024;
pub const MIME_TYPE: &str = "image/gif";
pub const MAX_ADDITIONAL_REPEATS: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Loop {
    Once,
    Forever,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PalettePolicy {
    FullFrame,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Playback {
    /// Append the selected interior frames in reverse order.
    pub boomerang: bool,
    /// Number of additional complete cycles stored in the GIF.
    #[schemars(range(max = 8))]
    pub repeat_count: u8,
}

impl Playback {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[schemars(range(min = 16, max = 320))]
    pub width: u16,
    #[schemars(range(min = 1, max = 25))]
    pub fps: u16,
    pub palette_policy: PalettePolicy,
    pub loop_mode: Loop,
    #[serde(default, skip_serializing_if = "Playback::is_default")]
    pub playback: Playback,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub revision: Revision,
    pub keep_ranges: [TimeRange; 2],
    pub settings: Settings,
}

#[derive(Debug, Clone, Copy)]
pub struct TimedPicture {
    pub keep_ticks: [(u64, u64); 2],
    pub resampled: Option<[ResampledRange; 2]>,
    pub width: u16,
    pub height: u16,
    pub selected_frames: u64,
    pub cycle_frames: u64,
    pub frames: u64,
    pub delay_centiseconds: u16,
}

#[derive(Debug, Clone, Copy)]
pub struct ResampledRange {
    pub source_frames: u64,
    pub output_frames: u64,
}

fn invalid(message: &str) -> DomainError {
    DomainError::new("INVALID_GIF_EXPORT", message)
}

impl Input {
    pub fn window(&self) -> Result<TimeRange> {
        let [first, second] = self.keep_ranges;
        first.validate()?;
        second.validate()?;
        if first.start < Rational::ZERO || first.end >= second.start {
            return Err(invalid(
                "Enter two nonempty, ordered keep ranges separated by a gap",
            ));
        }
        let window = TimeRange {
            start: first.start,
            end: second.end,
        };
        if window.end.checked_sub(window.start)? > Rational::new(8, 1)?
            || first
                .end
                .checked_sub(first.start)?
                .checked_add(second.end.checked_sub(second.start)?)?
                > Rational::new(4, 1)?
        {
            return Err(invalid(
                "GIF export admits an eight-second window and four seconds of retained frames",
            ));
        }
        if !(16..=320).contains(&self.settings.width)
            || !(1..=25).contains(&self.settings.fps)
            || !100_u16.is_multiple_of(self.settings.fps)
        {
            return Err(invalid(
                "Use a GIF width of 16–320 pixels and a frame rate of 1, 2, 4, 5, 10, 20 or 25",
            ));
        }
        if self.settings.playback.repeat_count > MAX_ADDITIONAL_REPEATS {
            return Err(invalid("GIF playback admits up to eight additional cycles"));
        }
        Ok(window)
    }

    pub fn resolve(&self, sequence: &MediaSettings) -> Result<TimedPicture> {
        let window = self.window()?;
        let timeline_fps = sequence.frame_rate;
        let output_fps = Rational::new(i64::from(self.settings.fps), 1)?;
        let start_tick = projects::grid_tick(window.start, timeline_fps)?;
        let mut keep_ticks = [(0, 0); 2];
        let mut output_frames = [0; 2];
        let mut resample = false;
        for (index, range) in self.keep_ranges.into_iter().enumerate() {
            let start = projects::grid_tick(range.start, timeline_fps)? - start_tick;
            let end = projects::grid_tick(range.end, timeline_fps)? - start_tick;
            keep_ticks[index] = (start, end);
            let count = range
                .end
                .checked_sub(range.start)?
                .checked_mul(output_fps)?;
            let numerator = i128::from(count.numerator());
            let denominator = i128::from(count.denominator());
            let frame_count: u64 = if denominator == 1 {
                numerator
            } else if timeline_fps.denominator() == 1 {
                return Err(invalid(
                    "Each GIF keep range must last a whole number of selected-rate frames",
                ));
            } else {
                resample = true;
                (2 * numerator + denominator) / (2 * denominator)
            }
            .try_into()
            .map_err(|_| invalid("GIF frame count exceeds its bounded cadence"))?;
            if frame_count == 0 {
                return Err(invalid(
                    "A GIF keep range must contribute at least one output frame",
                ));
            }
            output_frames[index] = frame_count;
        }
        let selected_frames = output_frames.iter().sum::<u64>();
        let width = self.settings.width;
        let denominator = u64::from(sequence.width);
        if denominator == 0 {
            return Err(invalid("GIF source sequence has no display width"));
        }
        let height =
            (u64::from(width) * u64::from(sequence.height) + denominator / 2) / denominator;
        let playback = self.settings.playback;
        let cycle_frames = if playback.boomerang {
            if selected_frames < 3 {
                return Err(invalid("A boomerang needs at least three selected frames"));
            }
            2 * selected_frames - 2
        } else {
            selected_frames
        };
        let frames = cycle_frames * (u64::from(playback.repeat_count) + 1);
        if !(1..=320).contains(&height) || !(2..=100).contains(&frames) {
            return Err(invalid(
                "GIF output exceeds the bounded raster or frame count",
            ));
        }
        let resampled = if resample {
            let sample_range = |index: usize| -> Result<ResampledRange> {
                let count = output_frames[index];
                let (start, end) = keep_ticks[index];
                let output_tick =
                    i128::from(self.settings.fps) * i128::from(timeline_fps.denominator());
                // Include only through the source frame covering the last retained sample.
                let source_frames =
                    1 + i128::from(count - 1) * i128::from(timeline_fps.numerator()) / output_tick;
                if source_frames > i128::from(end - start) {
                    return Err(invalid("GIF samples exceed their exact source range"));
                }
                Ok(ResampledRange {
                    source_frames: source_frames
                        .try_into()
                        .map_err(|_| invalid("GIF source count exceeds its bounded cadence"))?,
                    output_frames: count,
                })
            };
            Some([sample_range(0)?, sample_range(1)?])
        } else {
            None
        };
        Ok(TimedPicture {
            keep_ticks,
            resampled,
            width,
            height: height as u16,
            selected_frames,
            cycle_frames,
            frames,
            delay_centiseconds: 100 / self.settings.fps,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub project_id: ProjectId,
    pub input: Input,
    pub width: u16,
    pub height: u16,
    pub frame_count: u64,
    pub delay_centiseconds: u16,
    pub component_sha256: String,
    pub graph_sha256: String,
    pub edited_source_sha256: String,
    pub palette_sha256: String,
    pub encoded_sha256: String,
    pub encoded_byte_count: usize,
    pub mime_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub receipt: Receipt,
    pub gif_base64: String,
}
