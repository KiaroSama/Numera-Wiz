//! Clip command-line flags and their clap parsers.
use super::{WriteContext, channel_arithmetic, channel_matrix, curves};
use clap::Subcommand;
use nw_domain::projects as model;
use std::path::PathBuf;

fn srgb_hex(value: &str) -> std::result::Result<[u8; 3], String> {
    let mut color = [0; 3];
    hex::decode_to_slice(value.as_bytes(), &mut color)
        .map_err(|_| "Use six sRGB hexadecimal digits in RRGGBB order".to_owned())?;
    Ok(color)
}

#[derive(Subcommand)]
pub enum Clips {
    /// Enable, disable or toggle each selected clip and its linked companions.
    Update {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
        #[arg(long, value_parser = ["true", "false", "toggle-each"])]
        enabled: String,
    },
    /// Set or adjust the gain of one or more audio clips.
    Gain {
        #[command(flatten)]
        context: WriteContext,
        /// Repeat for each audio clip.
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
        #[arg(long, value_parser = ["set", "adjust"])]
        mode: String,
        /// Absolute gain or relative change in hundredths of a decibel.
        #[arg(long, allow_hyphen_values = true)]
        centidb: i16,
    },
    /// Rename one committed timeline clip without changing its source.
    Rename {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        name: String,
    },
    /// Capture selected clips and their links at the specified committed revision.
    Copy {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
    },
    /// Clone selected clips at an exact sequence position on their existing tracks.
    Duplicate {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
        #[arg(long)]
        at: String,
    },
    /// Paste the selected clips saved by clips copy if the captured sources still match.
    Paste {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clipboard: PathBuf,
        #[arg(long)]
        at: String,
    },
    /// Append selected picture effects from one committed clip onto another.
    PastePictureEffects {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clipboard: PathBuf,
        #[arg(long)]
        clip: String,
        /// Repeat for each selected source effect ID. Source stack order is retained.
        #[arg(long = "effect", required = true, num_args = 1)]
        effects: Vec<String>,
    },
    /// Add a crop that masks the canvas edges with opaque black.
    AddCrop {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u16).range(0..=9999))]
        left_basis_points: u16,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u16).range(0..=9999))]
        top_basis_points: u16,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u16).range(0..=9999))]
        right_basis_points: u16,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u16).range(0..=9999))]
        bottom_basis_points: u16,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    /// Convert declared sRGB samples to black and white using Rec.709 linear luminance.
    AddMonochrome {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    /// Visualize the selected sRGB luma interval as a grayscale mask.
    AddLumaRange {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long, default_value_t = 0)]
        low_luma: u8,
        #[arg(long, default_value_t = u8::MAX)]
        high_luma: u8,
        #[arg(long, default_value_t = 0,
            value_parser = clap::value_parser!(u16).range(0..=i64::from(model::effects::MAX_LUMA_SOFTNESS_BASIS_POINTS)))]
        softness_basis_points: u16,
        #[arg(long)]
        invert: bool,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    /// Round each display RGB code to one of 2 to 255 levels.
    AddPosterize {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long, default_value_t = model::effects::DEFAULT_POSTERIZE_LEVELS,
            value_parser = clap::value_parser!(u8).range(2..=255))]
        levels: u8,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    /// Apply a gamma exponent to display RGB codes.
    AddGamma {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        /// Gamma exponent in tenths. Use 10 to keep the original RGB codes.
        #[arg(long, default_value_t = model::effects::IDENTITY_GAMMA_EXPONENT_TENTHS,
            value_parser = clap::value_parser!(u8).range(1..=28))]
        exponent_tenths: u8,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    /// Remap input and output RGB black and white levels with midpoint gamma.
    AddLevels {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long, default_value_t = 0)]
        input_black: u8,
        #[arg(long, default_value_t = 255)]
        input_white: u8,
        #[arg(long, default_value_t = 0)]
        output_black: u8,
        #[arg(long, default_value_t = 255)]
        output_white: u8,
        /// Gamma in hundredths. The power is 100 divided by this value.
        #[arg(long, default_value_t = model::effects::DEFAULT_LEVELS_GAMMA_HUNDREDTHS,
            value_parser = clap::value_parser!(u16).range(10..=1000))]
        gamma_hundredths: u16,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    /// Add PCHIP color curves and optional coverage for an opted-in generated solid.
    AddCurves(curves::Add),
    /// Replace a committed Curves effect and optionally move it.
    UpdateCurves(curves::Update),
    /// Map sRGB luminance to selected black and white colors.
    AddTint {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long, default_value = "000000", value_name = "RRGGBB", value_parser = srgb_hex)]
        black_rgb: [u8; 3],
        #[arg(long, default_value = "FFFFFF", value_name = "RRGGBB", value_parser = srgb_hex)]
        white_rgb: [u8; 3],
        #[arg(long, default_value_t = model::effects::MAX_TINT_AMOUNT_BASIS_POINTS,
            value_parser = clap::value_parser!(u16).range(0..=10000))]
        amount_basis_points: u16,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    /// Blur display RGB with a single box pass and preserve alpha.
    AddBoxBlur {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long, default_value = "light", value_parser = ["light", "medium", "heavy"])]
        strength: String,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    /// Mix display RGB channels with a signed affine matrix.
    AddChannelMix(channel_matrix::Input),
    /// Add a clipped RGB8 channel arithmetic effect.
    AddChannelArithmetic(channel_arithmetic::Add),
    /// Change a committed channel arithmetic effect and optionally move it.
    UpdateChannelArithmetic(channel_arithmetic::Update),
    /// Add position and right-angle rotation on the same picture canvas.
    AddTransform {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long, default_value = "none", value_parser = ["none", "clockwise-90", "counterclockwise-90", "half-turn"])]
        rotation: String,
        #[arg(long, default_value_t = 0, allow_negative_numbers = true, value_parser = clap::value_parser!(i16).range(-10000..=10000))]
        horizontal_basis_points: i16,
        #[arg(long, default_value_t = 0, allow_negative_numbers = true, value_parser = clap::value_parser!(i16).range(-10000..=10000))]
        vertical_basis_points: i16,
        #[arg(long)]
        bypass: bool,
        /// Repeat with one canonical enable-key JSON object per option.
        #[arg(long = "enable-key")]
        enable_keys: Vec<String>,
    },
    Link {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
    },
    Unlink {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
    },
    Place {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        track: String,
        #[arg(long, conflicts_with = "rgba", requires = "stream_index")]
        asset: Option<String>,
        #[arg(long, requires = "asset")]
        stream_index: Option<u32>,
        /// Interpret the registered source interval relative to the asset's earliest A/V start.
        #[arg(long, requires = "asset")]
        asset_relative: bool,
        /// Four comma-separated normalized finite channels.
        #[arg(long, conflicts_with = "asset", requires = "source_duration")]
        rgba: Option<String>,
        #[arg(long, requires = "rgba")]
        source_duration: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        source_start: String,
        #[arg(long, allow_hyphen_values = true)]
        source_end: String,
        #[arg(long)]
        sequence_start: String,
    },
    /// Place physical streams from one asset with independently patched source windows.
    PlacePatched {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        asset: String,
        #[arg(long)]
        sequence_start: String,
        /// One JSON object per track with stream_index, track_id, source_range and offset.
        #[arg(long = "patch", required = true)]
        patches: Vec<String>,
        #[arg(long, value_parser = ["reject", "insert", "overwrite"])]
        collision: String,
        #[arg(long = "sync-track")]
        sync_tracks: Vec<String>,
        #[arg(long = "shift-marker")]
        shift_markers: Vec<String>,
    },
    Move {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
        #[arg(long, allow_hyphen_values = true)]
        delta: String,
        /// Move one explicitly selected clip to a compatible track in the same sequence.
        #[arg(long = "target-track")]
        target_track_id: Option<String>,
    },
    Split {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        at: String,
    },
    /// Rejoin adjacent halves of the same source on every linked track.
    JoinThroughEdit {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        left: String,
        #[arg(long)]
        right: String,
    },
    /// Rejoin explicit adjacent through edits in one history operation.
    JoinThroughEdits {
        #[command(flatten)]
        context: WriteContext,
        /// Earlier and later clip IDs, separated by a comma. Repeat for each cut.
        #[arg(long = "pair", value_name = "LEFT,RIGHT", required = true)]
        pairs: Vec<String>,
    },
    /// Roll the cut between two adjacent clips by an exact number of seconds.
    Roll {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        left: String,
        #[arg(long)]
        right: String,
        #[arg(long, allow_hyphen_values = true)]
        delta: String,
    },
    /// Shift a clip between adjacent neighbors without changing its source window.
    Slide {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        left: String,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        right: String,
        #[arg(long, allow_hyphen_values = true)]
        delta: String,
    },
    Trim {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
        #[arg(long, default_value = "0/1")]
        head: String,
        #[arg(long, default_value = "0/1")]
        tail: String,
    },
    /// Shift the selected source windows on the frame or sample grid.
    Slip {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
        #[arg(long, allow_hyphen_values = true)]
        delta: String,
    },
    /// Lock or unlock the selected clips and their linked companions.
    #[command(name = "set-locked")]
    Locked {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
        #[arg(long, required = true, action = clap::ArgAction::Set)]
        locked: bool,
    },
    Remove {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long = "clip", required = true)]
        clips: Vec<String>,
    },
}
