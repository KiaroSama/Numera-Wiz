//! Typed human project verbs lower to the same envelope used by HTTP and MCP.
use super::*;
mod channel_matrix;
mod markers;
pub use markers::Markers;
#[cfg(test)]
pub(super) use markers::exercise as exercise_markers;
use nw_domain::{projects as model, time::Rational};

#[derive(Args)]
pub struct ReadContext {
    #[arg(long)]
    pub project: String,
    #[arg(long)]
    pub revision: Option<String>,
    #[arg(long, conflicts_with = "cursor")]
    pub replace_snapshot: Option<String>,
}
#[derive(Args)]
pub struct WriteContext {
    #[arg(long)]
    pub project: String,
    #[arg(long)]
    pub expected_revision: String,
    #[command(flatten)]
    pub identity: MutationIdentity,
}
impl WriteContext {
    pub(super) fn request(self, id: &str, params: Value) -> Result<Request> {
        let mut request = query(id, params);
        model::validate_id(&self.project)?;
        model::Revision::parse(&self.expected_revision)?;
        request.project = Some(commands::ProjectRef {
            id: self.project,
            expected_revision: Some(self.expected_revision),
        });
        self.identity.apply(&mut request)?;
        Ok(request)
    }
}
pub(super) fn rational(value: &str) -> Result<Rational> {
    let (num, den) = value.split_once('/').unwrap_or((value, "1"));
    Ok(Rational::new(num.parse::<i64>()?, den.parse::<i64>()?)?)
}
fn srgb_hex(value: &str) -> std::result::Result<[u8; 3], String> {
    let mut color = [0; 3];
    hex::decode_to_slice(value.as_bytes(), &mut color)
        .map_err(|_| "Use six sRGB hexadecimal digits in RRGGBB order".to_owned())?;
    Ok(color)
}
pub(super) fn read_request(context: ReadContext, id: &str, mut params: Value) -> Result<Request> {
    model::validate_id(&context.project)?;
    if let Some(revision) = context.revision {
        model::Revision::parse(&revision)?;
        params["revision"] = json!(revision);
    }
    if let Some(replacement) = context.replace_snapshot {
        params["replace_snapshot"] = json!(replacement);
    }
    let mut request = query(id, params);
    request.project = Some(commands::ProjectRef {
        id: context.project,
        expected_revision: None,
    });
    Ok(request)
}
#[derive(Subcommand)]
pub enum Projects {
    /// Read project notes at an exact committed revision.
    Notes {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
    },
    /// Replace project notes with a bounded UTF-8 text file.
    UpdateNotes {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        file: PathBuf,
    },
    List {
        #[command(flatten)]
        page: Page,
    },
    Create {
        #[arg(long)]
        name: String,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    Inspect {
        #[command(flatten)]
        context: ReadContext,
        #[arg(long, default_value = "summary", value_parser = ["summary", "entity", "bin_page"])]
        projection: String,
        #[arg(long)]
        entity: Option<String>,
        #[arg(long)]
        bin: Option<String>,
        /// Match a case-insensitive display-name substring in a bin page.
        #[arg(long, requires = "bin")]
        query: Option<String>,
        #[arg(long, default_value_t = 128)]
        limit: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Preview direct whole-file source registrations for one sequence.
    PackagePlan {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        /// Check held original content and include unresolved dependencies.
        #[arg(long)]
        verify_content: bool,
    },
}
impl Projects {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Notes { project, revision } => {
                model::validate_id(&project)?;
                let revision = model::Revision::parse(&revision)?;
                let mut request = query(model::notes::GET, json!({"revision":revision}));
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::UpdateNotes { context, file } => {
                let mut body = String::new();
                std::fs::File::open(file)?
                    .take((model::notes::MAX_BYTES + 1) as u64)
                    .read_to_string(&mut body)?;
                model::notes::validate(&body)?;
                context.request(model::notes::UPDATE, json!({"body":body}))
            }
            Self::List { page } => Ok(query("projects.list", page.params())),
            Self::Create { name, identity } => {
                model::label(&name)?;
                let mut request = query("projects.create", json!({"name":name}));
                identity.apply(&mut request)?;
                Ok(request)
            }
            Self::Inspect {
                context,
                projection,
                entity,
                bin,
                query,
                limit,
                cursor,
            } => {
                let mut params = json!({"projection":projection,"entity_id":entity,"bin_id":bin,"limit":limit,"cursor":cursor});
                if let Some(query) = query {
                    if projection != "bin_page" {
                        let error = model::invalid("Bin name search requires bin_page");
                        return Err(error.into());
                    }
                    model::label(&query)?;
                    params["query"] = json!(query);
                }
                read_request(context, "projects.inspect", params)
            }
            Self::PackagePlan {
                project,
                sequence,
                revision,
                verify_content,
            } => {
                let mut params = json!({"sequence_id":model::EntityId::parse(sequence)?});
                if verify_content {
                    params["verify_content"] = json!(true);
                }
                read_request(
                    ReadContext {
                        project,
                        revision: Some(revision),
                        replace_snapshot: None,
                    },
                    model::package_plan::COMMAND,
                    params,
                )
            }
        }
    }
}
#[derive(Subcommand)]
pub enum Bins {
    /// Create an empty child bin in the selected project.
    Add {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        parent: String,
        #[arg(long)]
        name: String,
    },
    /// Rename an existing bin as an undoable project edit.
    Rename {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        bin: String,
        #[arg(long)]
        name: String,
    },
}
impl Bins {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Add {
                context,
                parent,
                name,
            } => {
                model::label(&name)?;
                let input = model::CreateBinInput {
                    parent_id: model::EntityId::parse(parent)?,
                    name,
                };
                context.request("bins.add", serde_json::to_value(input)?)
            }
            Self::Rename { context, bin, name } => {
                model::label(&name)?;
                let input = model::RenameBinInput {
                    bin_id: model::EntityId::parse(bin)?,
                    name,
                };
                context.request(model::BIN_UPDATE, serde_json::to_value(input)?)
            }
        }
    }
}

#[derive(Subcommand)]
pub enum Sequences {
    Create {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        name: String,
        #[arg(long)]
        width: u32,
        #[arg(long)]
        height: u32,
        /// Exact numerator/denominator, for example 30000/1001.
        #[arg(long)]
        frame_rate: String,
        #[arg(long, default_value_t = 48000)]
        sample_rate: u32,
        #[arg(long, default_value = "stereo")]
        audio_layout: String,
        #[arg(long = "video-track")]
        video_tracks: Vec<String>,
        #[arg(long = "audio-track")]
        audio_tracks: Vec<String>,
    },
    Inspect {
        #[command(flatten)]
        context: ReadContext,
        #[arg(long)]
        sequence: String,
        #[arg(long, default_value = "entity", value_parser = ["entity", "track_page", "marker_page", "viewport"])]
        projection: String,
        #[arg(long = "track")]
        tracks: Vec<String>,
        #[arg(long, requires = "end")]
        start: Option<String>,
        #[arg(long, requires = "start")]
        end: Option<String>,
        #[arg(long, default_value_t = 128)]
        limit: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
}
impl Sequences {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Create {
                context,
                name,
                width,
                height,
                frame_rate,
                sample_rate,
                audio_layout,
                video_tracks,
                audio_tracks,
            } => {
                let settings = model::SequenceSettings {
                    width,
                    height,
                    frame_rate: rational(&frame_rate)?,
                    sample_rate,
                    audio_layout,
                };
                settings.validate()?;
                let tracks: Vec<_> = video_tracks
                    .into_iter()
                    .map(|name| model::TrackInput {
                        kind: model::TrackKind::Video,
                        name,
                    })
                    .chain(audio_tracks.into_iter().map(|name| model::TrackInput {
                        kind: model::TrackKind::Audio,
                        name,
                    }))
                    .collect();
                context.request(
                    "sequences.create",
                    json!({"name":name,"settings":settings,"tracks":tracks}),
                )
            }
            Self::Inspect {
                context,
                sequence,
                projection,
                tracks,
                start,
                end,
                limit,
                cursor,
            } => {
                let range = match (start, end) {
                    (Some(start), Some(end)) => {
                        Some(json!({"start":rational(&start)?,"end":rational(&end)?}))
                    }
                    (None, None) => None,
                    _ => return Err(model::invalid("Viewport requires both start and end").into()),
                };
                read_request(
                    context,
                    "sequences.inspect",
                    json!({"sequence_id":sequence,"projection":projection,"track_ids":tracks,"range":range,"limit":limit,"cursor":cursor}),
                )
            }
        }
    }
}
#[derive(Subcommand)]
pub enum Clips {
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
impl Clips {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Copy { project, sequence, revision, clips } => {
                let input = model::clipboard::CopyInput {
                    sequence_id: model::EntityId::parse(sequence)?, revision: model::Revision::parse(&revision)?,
                    clip_ids: clips.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?, link_policy: model::LinkPolicy::Expand,
                };
                input.validate()?;
                read_request(ReadContext { project, revision:None, replace_snapshot:None }, model::clipboard::COPY, serde_json::to_value(input)?)
            }
            Self::Duplicate { context, sequence, clips, at } => {
                let input = model::clipboard::DuplicateInput {
                    sequence_id: model::EntityId::parse(sequence)?, sequence_start:rational(&at)?,
                    clip_ids: clips.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?, link_policy: model::LinkPolicy::Expand,
                    collision:"reject".into(), clipboard_digest:None,
                };
                input.validate()?;
                context.request(model::clipboard::DUPLICATE,serde_json::to_value(input)?)
            }
            Self::Paste { context, clipboard, at } => {
                let capture = open_clipboard(&clipboard)?;
                let input = capture.paste(&context.project, rational(&at)?)?;
                context.request(model::clipboard::DUPLICATE, serde_json::to_value(input)?)
            }
            Self::AddCrop { context, clip, left_basis_points, top_basis_points,
                right_basis_points, bottom_basis_points, bypass, enable_keys } => {
                let effect = model::effects::PictureEffect::CropMask {
                    margins: model::effects::CropMargins {
                        left_basis_points, top_basis_points, right_basis_points, bottom_basis_points,
                    },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = model::effects::AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddMonochrome { context, clip, bypass, enable_keys } => {
                use model::effects::{AddInput, MonochromeMethod, MonochromeSignal, PictureEffect};
                let effect = PictureEffect::Monochrome {
                    method: MonochromeMethod::LuminanceMatrix,
                    signal_domain: MonochromeSignal::Srgb8,
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddPosterize { context, clip, levels, bypass, enable_keys } => {
                use model::effects::{AddInput, PictureEffect, SignalDomain};
                let effect = PictureEffect::Posterize {
                    signal_domain: SignalDomain::Rgb8,
                    levels,
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddGamma { context, clip, exponent_tenths, bypass, enable_keys } => {
                use model::effects::{AddInput, PictureEffect, SignalDomain};
                let effect = PictureEffect::Gamma {
                    signal_domain: SignalDomain::Rgb8,
                    exponent_tenths,
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddLevels { context, clip, input_black, input_white, output_black,
                output_white, gamma_hundredths, bypass, enable_keys } => {
                use model::effects::{AddInput, LevelsSettings, PictureEffect, SignalDomain};
                let effect = PictureEffect::Levels {
                    signal_domain: SignalDomain::Rgb8,
                    settings: LevelsSettings {
                        input_black, input_white, output_black, output_white, gamma_hundredths,
                    },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddTint { context, clip, black_rgb, white_rgb, amount_basis_points,
                bypass, enable_keys } => {
                use model::effects::{AddInput, PictureEffect, SrgbTintSettings};
                let effect = PictureEffect::TwoColorTint {
                    settings: SrgbTintSettings { black_rgb, white_rgb, amount_basis_points },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddTransform { context, clip, rotation, horizontal_basis_points,
                vertical_basis_points, bypass, enable_keys } => {
                use model::effects::{AddInput, AffinePlacement, PictureEffect, QuarterTurn};
                let rotation = match rotation.as_str() {
                    "none" => QuarterTurn::None,
                    "clockwise-90" => QuarterTurn::Clockwise90,
                    "counterclockwise-90" => QuarterTurn::Counterclockwise90,
                    "half-turn" => QuarterTurn::HalfTurn,
                    _ => return Err(model::invalid("Choose a supported right-angle rotation").into()),
                };
                let effect = PictureEffect::Transform {
                    placement: AffinePlacement { rotation, horizontal_basis_points, vertical_basis_points },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddBoxBlur { context, clip, strength, bypass, enable_keys } => {
                use model::effects::{AddInput, BoxBlurStrength, PictureEffect, SignalDomain};
                let strength = match strength.as_str() {
                    "light" => BoxBlurStrength::Light,
                    "medium" => BoxBlurStrength::Medium,
                    "heavy" => BoxBlurStrength::Heavy,
                    _ => return Err(model::invalid("Choose a supported box blur strength").into()),
                };
                let effect = PictureEffect::BoxBlur {
                    signal_domain: SignalDomain::Rgb8, strength, bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddChannelMix(input) => input.prepare(),
            Self::Place { context, sequence, track, asset, stream_index, asset_relative, rgba, source_duration, source_start, source_end, sequence_start } => {
                let source = match (asset, stream_index, rgba, source_duration) {
                    (Some(asset_id), Some(stream_index), None, None) => model::PlaceSource::Registered { asset_id, stream_index },
                    (None, None, Some(rgba), Some(duration)) => {
                        let channels = rgba.split(',').map(str::parse::<f64>).collect::<std::result::Result<Vec<_>, _>>()?;
                        let rgba: [f64; 4] = channels.try_into().map_err(|_| model::invalid("RGBA requires exactly four channels"))?;
                        if rgba.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v)) { return Err(model::invalid("RGBA channels must be finite and normalized").into()); }
                        model::PlaceSource::SolidColor { rgba, duration: rational(&duration)? }
                    }
                    _ => return Err(model::invalid("Choose an asset/stream or finite solid-color source").into()),
                };
                let mut params = json!({"sequence_id":sequence,"track_id":track,"source":source,"source_range":{"start":rational(&source_start)?,"end":rational(&source_end)?},"sequence_start":rational(&sequence_start)?,"collision":"reject"});
                if asset_relative {
                    params["source_clock"] = json!(model::PlaceSourceClock::AssetRelative);
                }
                context.request("clips.place", params)
            }
            Self::Link { context, clips } => context.request("clips.link", json!({"clip_ids":clips,"link_policy":"expand"})),
            Self::Unlink { context, clips } => context.request("clips.unlink", json!({"clip_ids":clips,"link_policy":"expand"})),
            Self::PlacePatched { context, sequence, asset, sequence_start, patches, collision, sync_tracks, shift_markers } => {
                if !(1..=8).contains(&patches.len()) || sync_tracks.len() > 16 || shift_markers.len() > 16 {
                    return Err(model::limit("Choose 1–8 source patches and at most 16 sync tracks or markers").into());
                }
                let patches = patches.iter().map(|row| serde_json::from_str::<model::SourcePatch>(row)).collect::<std::result::Result<Vec<_>,_>>()?;
                let input = model::PlacePatchedInput {
                    sequence_id:model::EntityId::parse(sequence)?, asset_id:asset, sequence_start:rational(&sequence_start)?, patches,
                    collision:serde_json::from_value(json!(collision))?,
                    sync_track_ids:sync_tracks.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?,
                    shift_marker_ids:shift_markers.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?,
                };
                input.validate()?;
                context.request("clips.place_patched", serde_json::to_value(input)?)
            }
            Self::Move { context, clips, delta, target_track_id } => {
                let mut params = json!({"clip_ids":clips,"delta":rational(&delta)?,"collision":"reject","link_policy":"expand"});
                if let Some(track) = target_track_id {
                    model::validate_id(&track)?;
                    params["target_track_id"] = json!(track);
                }
                context.request("clips.move", params)
            }
            Self::Split { context, clip, at } => context.request("clips.split", json!({"clip_id":clip,"at_sequence":rational(&at)?,"link_policy":"expand"})),
            Self::JoinThroughEdit { context, left, right } => context.request("clips.join_through_edit", json!({"left_id":left,"right_id":right})),
            Self::Roll { context, left, right, delta } => context.request("clips.roll", json!({
                "left_id":left,"right_id":right,"delta":rational(&delta)?,"link_policy":"expand"
            })),
            Self::Slide { context, left, clip, right, delta } => context.request("clips.slide", json!({
                "left_id":left,"clip_id":clip,"right_id":right,"delta":rational(&delta)?,"link_policy":"expand"
            })),
            Self::Trim { context, clips, head, tail } => context.request("clips.trim", json!({"clip_ids":clips,"head":rational(&head)?,"tail":rational(&tail)?,"link_policy":"expand"})),
            Self::Slip { context, clips, delta } => context.request("clips.slip", json!({"clip_ids":clips,"delta":rational(&delta)?,"link_policy":"expand"})),
            Self::Locked { context, clips, locked } => context.request("clips.set_locked", json!({
                "clip_ids":clips,"locked":locked,"link_policy":"expand"
            })),
            Self::Remove { context, clips } => context.request("clips.remove", json!({"clip_ids":clips,"mode":"lift","link_policy":"expand"})),
        }
    }
}
#[derive(Subcommand)]
pub enum Tracks {
    /// Set the audio track gain in hundredths of a decibel before mixing.
    #[command(name = "set-gain")]
    Gain {
        #[command(flatten)]
        context: WriteContext,
        track: String,
        #[arg(long, allow_hyphen_values = true)]
        centidb: i16,
    },
    /// Lock or unlock a track at the expected project revision.
    #[command(name = "set-locked")]
    Locked {
        #[command(flatten)]
        context: WriteContext,
        track: String,
        #[arg(long, action = clap::ArgAction::Set)]
        locked: bool,
    },
    /// Enable or mute a track at the expected project revision.
    #[command(name = "set-enabled")]
    Enabled {
        #[command(flatten)]
        context: WriteContext,
        track: String,
        #[arg(long, action = clap::ArgAction::Set)]
        enabled: bool,
    },
}

impl Tracks {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Enabled {
                context,
                track,
                enabled,
            } => context.request(
                "tracks.set_enabled",
                json!({"track_id":track,"enabled":enabled}),
            ),
            Self::Locked {
                context,
                track,
                locked,
            } => context.request(
                "tracks.set_locked",
                json!({"track_id":track,"locked":locked}),
            ),
            Self::Gain {
                context,
                track,
                centidb,
            } => {
                model::validate_track_gain(centidb)?;
                context.request(
                    "mixer.set_track_gain",
                    json!({"track_id":track,"gain_centidb":centidb}),
                )
            }
        }
    }
}

#[derive(Subcommand)]
pub enum History {
    Undo {
        #[command(flatten)]
        context: WriteContext,
    },
    Redo {
        #[command(flatten)]
        context: WriteContext,
    },
}
impl History {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Undo { context } => context.request("history.undo", json!({})),
            Self::Redo { context } => context.request("history.redo", json!({})),
        }
    }
}

fn open_clipboard(path: &Path) -> Result<model::clipboard::Capture> {
    let value = document(path)?;
    let capture = if value.get("ok").is_some() {
        let response: Response = commands::parse(value)?;
        if !response.ok || response.error.is_some() || response.receipt_id.is_some() {
            return Err(model::invalid("Paste requires a successful clips copy result").into());
        }
        response
            .result
            .ok_or_else(|| model::invalid("Copied response contains no clipboard"))?
    } else {
        value
    };
    Ok(commands::parse(capture)?)
}

#[cfg(test)]
pub(super) fn verify_move_destination() {
    #[derive(clap::Parser)]
    struct ClipCommand {
        #[command(subcommand)]
        edit: Clips,
    }
    use clap::Parser as _;
    let source = "00000000-0000-4000-8000-000000000001";
    let target = "00000000-0000-4000-8000-000000000002";
    let args = [
        "numera-wiz",
        "move",
        "--project",
        source,
        "--expected-revision",
        "4",
        "--clip",
        source,
        "--delta",
        "0",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "move-source",
    ];
    let legacy = ClipCommand::try_parse_from(args)
        .unwrap()
        .edit
        .prepare()
        .unwrap();
    assert!(legacy.params.get("target_track_id").is_none());
    let relocated = ClipCommand::try_parse_from(args.into_iter().chain(["--target-track", target]))
        .unwrap()
        .edit
        .prepare()
        .unwrap();
    assert_eq!(
        relocated.params,
        json!({"clip_ids":[source],"delta":{"num":"0","den":"1"},
        "collision":"reject","link_policy":"expand","target_track_id":target})
    );
    assert_eq!(
        relocated.project.unwrap().expected_revision.as_deref(),
        Some("4")
    );
    let placement = [
        "numera-wiz",
        "place",
        "--project",
        source,
        "--expected-revision",
        "4",
        "--sequence",
        source,
        "--track",
        target,
        "--asset",
        source,
        "--stream-index",
        "0",
        "--source-start",
        "1/2",
        "--source-end",
        "3/2",
        "--sequence-start",
        "0",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "place-source",
    ];
    let original = ClipCommand::try_parse_from(placement)
        .unwrap()
        .edit
        .prepare()
        .unwrap();
    assert!(original.params.get("source_clock").is_none());
    let relative = ClipCommand::try_parse_from(placement.into_iter().chain(["--asset-relative"]))
        .unwrap()
        .edit
        .prepare()
        .unwrap();
    assert_eq!(relative.params["source_clock"], "asset_relative");
    assert_eq!(
        relative.params["source_range"],
        original.params["source_range"]
    );
    let first = json!({"stream_index":0,"track_id":target,"source_range":original.params["source_range"],"offset":{"num":"0","den":"1"}});
    let encoded = first.to_string();
    let patched = ClipCommand::try_parse_from([
        "numera-wiz",
        "place-patched",
        "--project",
        source,
        "--expected-revision",
        "4",
        "--sequence",
        source,
        "--asset",
        source,
        "--sequence-start",
        "0",
        "--collision",
        "insert",
        "--patch",
        encoded.as_str(),
        "--sync-track",
        source,
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "patch-source",
    ])
    .unwrap()
    .edit
    .prepare()
    .unwrap();
    assert_eq!(patched.command.id, "clips.place_patched");
    assert_eq!(patched.params["patches"], json!([first]));
    assert_eq!(patched.params["sync_track_ids"], json!([source]));
    let copied = ClipCommand::try_parse_from([
        "numera-wiz",
        "copy",
        "--project",
        source,
        "--sequence",
        source,
        "--clip",
        target,
        "--revision",
        "4",
    ])
    .unwrap()
    .edit
    .prepare()
    .unwrap();
    assert_eq!(copied.command.id, model::clipboard::COPY);
    assert_eq!(
        copied.params,
        json!({"sequence_id":source,"clip_ids":[target],"link_policy":"expand","revision":"4"})
    );
    let directory = tempfile::tempdir().unwrap();
    let clipboard = directory.path().join("copied-clips.json");
    let digest = "ab".repeat(32);
    let capture = json!({"schema_version":1,"project_id":source,"sequence_id":source,
        "source_revision":"4","clip_ids":[target],"linked_clip_ids":[target],"clipboard_digest":digest,
        "timeline_span":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}}});
    std::fs::write(
        &clipboard,
        serde_json::to_vec(&Response::success(&copied.request_id, capture)).unwrap(),
    )
    .unwrap();
    let pasted = ClipCommand::try_parse_from([
        "numera-wiz",
        "paste",
        "--project",
        source,
        "--expected-revision",
        "5",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "paste-clip",
        "--clipboard",
        clipboard.to_str().unwrap(),
        "--at",
        "3/2",
    ])
    .unwrap()
    .edit
    .prepare()
    .unwrap();
    assert_eq!(pasted.command.id, model::clipboard::DUPLICATE);
    assert_eq!(
        pasted.params,
        json!({"sequence_id":source,"clip_ids":[target],"sequence_start":{"num":"3","den":"2"},
        "clipboard_digest":digest,"link_policy":"expand","collision":"reject"})
    );
    assert_eq!(
        pasted.project.unwrap().expected_revision.as_deref(),
        Some("5")
    );
}
