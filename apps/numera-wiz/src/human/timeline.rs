//! Typed finite timeline intent lowers through the shared canonical request port.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::interchange::{self, BinaryTrackImport, OtioImportInput};
use nw_domain::{projects as model, time::TimeRange};

mod requests;

#[derive(Args)]
pub struct TrackExport {
    #[arg(long)]
    project: String,
    #[arg(long)]
    revision: String,
    #[arg(long)]
    sequence: String,
    #[arg(long)]
    track: String,
    #[arg(long, default_value = "0")]
    start: String,
    #[arg(long)]
    end: String,
    /// Save the verified cut list to a new client-side file.
    #[arg(long)]
    pub(super) out: Option<PathBuf>,
}

#[derive(Args)]
pub struct CaptionCue {
    #[arg(long)]
    sequence: String,
    /// One-based cue number from the captured SubRip sidecar.
    #[arg(long)]
    cue_number: u16,
    #[arg(long)]
    cue_start_ms: u32,
    #[arg(long)]
    cue_end_ms: u32,
}

impl CaptionCue {
    fn target(self) -> Result<(model::EntityId, model::captions::CueTarget)> {
        Ok((
            model::EntityId::parse(self.sequence)?,
            model::captions::CueTarget {
                number: self.cue_number,
                start_ms: self.cue_start_ms,
                end_ms: self.cue_end_ms,
            },
        ))
    }
}

fn parse_cue(value: &str) -> std::result::Result<model::captions::CueTarget, String> {
    let invalid = || "Enter each cue as NUMBER:START_MS:END_MS".to_owned();
    let (number, interval) = value.split_once(':').ok_or_else(invalid)?;
    let (start_ms, end_ms) = interval.split_once(':').ok_or_else(invalid)?;
    let target = model::captions::CueTarget {
        number: number.parse().map_err(|_| invalid())?,
        start_ms: start_ms.parse().map_err(|_| invalid())?,
        end_ms: end_ms.parse().map_err(|_| invalid())?,
    };
    Ok(target)
}

impl TrackExport {
    fn prepare(self, command: &str) -> Result<Request> {
        model::validate_id(&self.project)?;
        let input = nw_domain::interchange::EdlInput {
            sequence_id: model::EntityId::parse(self.sequence)?,
            track_id: model::EntityId::parse(self.track)?,
            revision: model::Revision::parse(&self.revision)?,
            range: TimeRange {
                start: super::projects::rational(&self.start)?,
                end: super::projects::rational(&self.end)?,
            },
        };
        input.range.validate()?;
        let mut request = query(command, serde_json::to_value(input)?);
        request.project = Some(commands::ProjectRef {
            id: self.project,
            expected_revision: None,
        });
        Ok(request)
    }
}

#[derive(Subcommand)]
pub enum Timeline {
    /// Review a finite stereo mix sample peak and remeasure a proposed gain.
    MixPeakReview {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        start: String,
        #[arg(long)]
        end: String,
        #[arg(long, allow_hyphen_values = true)]
        target_centidbfs: i16,
    },
    /// Split selected clips at the playhead, or use one explicitly focused track.
    AddEdit {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long, allow_hyphen_values = true)]
        at: String,
        /// Repeat for every selected clip.
        #[arg(long)]
        clip: Vec<String>,
        /// Fallback only when none of the selected clips crosses the playhead.
        #[arg(long)]
        track: Option<String>,
    },
    /// Blend two adjacent video clips through an opaque black cut.
    AddDipToBlack {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        outgoing_clip: String,
        #[arg(long)]
        incoming_clip: String,
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=120))]
        frames_per_side: u16,
    },
    /// Remove the complete dip selected from either of its clips.
    RemoveDipToBlack {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        transition: String,
    },
    /// Inspect or move a named live timeline viewport.
    Viewport {
        #[command(subcommand)]
        command: super::viewport::Command,
    },
    /// Find the observed original video frame at a selected clip's exact sequence time.
    MatchFrame {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        at: String,
    },
    /// Find an original decoded frame on one captured picture track.
    ReverseMatchFrame {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        track: String,
        #[arg(long)]
        asset: String,
        #[arg(long)]
        source_sha256: String,
        #[arg(long)]
        stream_index: u32,
        #[arg(long)]
        frame: u32,
    },
    /// Find an earlier or later gap start in a committed sequence or track.
    NavigateGap {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        /// Search only this committed track. Omit it to search across the sequence.
        #[arg(long)]
        track: Option<String>,
        /// Exact sequence seconds, as a number or a fraction.
        #[arg(long, allow_hyphen_values = true)]
        at: String,
        #[arg(long, value_parser = ["next", "previous"])]
        direction: String,
    },
    /// Find joinable cuts on one track at a captured revision.
    ListThroughEdits {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        track: String,
        #[arg(long, default_value = "0")]
        start: String,
        #[arg(long)]
        end: String,
    },
    /// Replace one sequence caption set from a UTF-8 SubRip file.
    UpdateCaptions {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long, default_value = "und")]
        language: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// Split one captured cue at a millisecond and keep its text on both parts.
    SplitCaption {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[command(flatten)]
        target: CaptionCue,
        #[arg(long)]
        at_ms: u32,
        #[arg(long, value_parser = ["duplicate"])]
        text_split_policy: String,
    },
    /// Replace a captured cue's interval and preserve its text.
    RetimeCaption {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[command(flatten)]
        target: CaptionCue,
        #[arg(long)]
        start_ms: u32,
        #[arg(long)]
        end_ms: u32,
    },
    /// Merge consecutive captured cues, keeping the text in sidecar order.
    MergeCaptions {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        sequence: String,
        /// Repeat for each cue in NUMBER:START_MS:END_MS form.
        #[arg(long = "cue", required = true, value_parser = parse_cue)]
        cues: Vec<model::captions::CueTarget>,
        #[arg(long, value_parser = ["newline", "space"])]
        join_text_policy: String,
        #[arg(long, value_parser = ["require_contiguous", "include_gaps"])]
        gap_policy: String,
    },
    /// Remove selected captured cues in one reversible edit.
    RemoveCaptions {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        sequence: String,
        /// Repeat for each cue in NUMBER:START_MS:END_MS form.
        #[arg(long = "cue", required = true, value_parser = parse_cue)]
        cues: Vec<model::captions::CueTarget>,
    },
    /// Add a plain-text cue with explicit millisecond bounds.
    AddCaption {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        start_ms: u32,
        #[arg(long)]
        end_ms: u32,
        #[arg(long)]
        text: String,
    },
    /// Move selected cues by the same signed millisecond offset.
    MoveCaptions {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        sequence: String,
        /// Repeat for each cue in NUMBER:START_MS:END_MS form.
        #[arg(long = "cue", required = true, value_parser = parse_cue)]
        cues: Vec<model::captions::CueTarget>,
        #[arg(long, allow_negative_numbers = true)]
        delta_ms: i32,
    },
    /// Read or save the captured sequence's SubRip or WebVTT sidecar.
    ExportCaptions {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long, default_value = "srt", value_parser = ["srt", "vtt"])]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Apply selected original source ticks from a reviewed scene scan.
    ApplyScenes {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        clip: String,
        #[arg(long, value_parser = ["cuts", "markers", "subclips"])]
        mode: String,
        #[arg(long)]
        report: PathBuf,
        #[arg(long = "tick", required = true, allow_negative_numbers = true)]
        ticks: Vec<String>,
    },
    /// Place a retained scene subclip on the selected track.
    PlaceSceneSubclip {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        subclip: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        track: String,
        #[arg(long)]
        at: String,
    },
    /// Close an empty range on the selected tracks and move the later clips left.
    RemoveGap {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long = "track", required = true)]
        tracks: Vec<String>,
        #[arg(long)]
        start: String,
        #[arg(long)]
        end: String,
    },
    /// Export one selected picture track as a CMX 3600 cut list.
    ExportEdl(TrackExport),
    /// Export one selected video or audio track as OpenTimelineIO.
    ExportOtio(TrackExport),
    /// Export one selected video or frame-aligned audio track as Final Cut Pro 7 XML.
    ExportFcp7(TrackExport),
    /// Export one selected track as Final Cut Pro XML.
    ExportFcpxml(TrackExport),
    /// Export one selected linked picture or PCM audio track as AAF.
    ExportAaf(TrackExport),
    /// Export one selected linked PCM audio track as OMF 2.
    ExportOmf(TrackExport),
    /// Import a UTF-8 CMX 3600 cut list as one reversible edit.
    ImportEdl {
        #[command(flatten)]
        context: super::projects::WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        track: String,
        #[arg(long)]
        fps: u32,
        #[arg(long)]
        file: PathBuf,
        /// JSON array binding every non-black reel to a registered asset, stream and digest.
        #[arg(long)]
        reels: Option<PathBuf>,
    },
    /// Import one OpenTimelineIO track as one reversible edit.
    ImportOtio(TrackImport),
    /// Import one Final Cut Pro 7 XML track as one reversible edit.
    ImportFcp7(TrackImport),
    /// Import one Final Cut Pro XML primary story as one reversible edit.
    ImportFcpxml(TrackImport),
    /// Import one linked AAF track as one reversible edit.
    ImportAaf(TrackImport),
    /// Import one linked OMF 2 audio track as one reversible edit.
    ImportOmf(TrackImport),
    /// Decode the visible source at one exact sequence time.
    PreviewFrame {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        at: String,
    },
    /// Save a full sequence-resolution PNG at one exact timeline frame.
    ExportFrame {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        at: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Save a bounded GIF from two exact, separated timeline ranges.
    ExportGif {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        first_start: String,
        #[arg(long)]
        first_end: String,
        #[arg(long)]
        second_start: String,
        #[arg(long)]
        second_end: String,
        #[arg(long, default_value_t = 160)]
        width: u16,
        #[arg(long, default_value_t = 10)]
        fps: u16,
        /// Append the selected interior frames in reverse order.
        #[arg(long)]
        boomerang: bool,
        /// Store zero to eight additional complete cycles.
        #[arg(long, default_value_t = 0)]
        repeat_count: u8,
        /// Let the GIF viewer replay the stored frames indefinitely.
        #[arg(long)]
        loop_forever: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Prepare a short, authenticated program preview manifest.
    PreviewSegment {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long, default_value = "0")]
        start: String,
        #[arg(long)]
        end: String,
        /// Select continuous playback for the requested range.
        #[arg(long)]
        continuous: bool,
        /// Select compact (default) or hd720p (up to two seconds at up to 30 fps).
        #[arg(long)]
        resolution: Option<nw_domain::preview::ProgramPreviewResolution>,
        /// Save the verified preview to a new client file.
        #[arg(long, value_name = "MP4")]
        out: Option<PathBuf>,
    },
    /// Review a lossless FFV1/PCM export.
    Render {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        /// Exact nonnegative sequence time, as numerator/denominator.
        #[arg(long, default_value = "0")]
        start: String,
        /// Exclusive endpoint, as numerator/denominator.
        #[arg(long)]
        end: String,
        /// Include registered video and overlapping audio from a mixed-media generation.
        #[arg(long)]
        mixed: bool,
        /// Embed the sequence's SubRip cues as a selectable Matroska track.
        #[arg(long, requires = "mixed")]
        mux_captions: bool,
    },
}

#[derive(Args)]
pub struct TrackImport {
    #[command(flatten)]
    context: super::projects::WriteContext,
    #[arg(long)]
    sequence: String,
    #[arg(long)]
    track: String,
    #[arg(long, default_value = "0")]
    start: String,
    #[arg(long)]
    file: PathBuf,
    /// JSON array binding each media URL to a registered asset, stream and digest.
    #[arg(long)]
    sources: Option<PathBuf>,
}

impl TrackImport {
    fn prepare(self, command: &str, code: &'static str) -> Result<Request> {
        let sources = read_track_bindings(self.sources)?;
        let document = read_cut_file(
            self.file,
            interchange::MAX_OTIO_BYTES,
            "Track interchange input exceeds 96 KiB",
        )?;
        let document = String::from_utf8(document)
            .map_err(|_| DomainError::new(code, "Track interchange document must be UTF-8"))?;
        let input = OtioImportInput {
            sequence_id: model::EntityId::parse(self.sequence)?,
            track_id: model::EntityId::parse(self.track)?,
            start: Some(super::projects::rational(&self.start)?),
            document,
            sources,
        };
        self.context.request(command, serde_json::to_value(input)?)
    }

    fn prepare_binary(self, command: &str) -> Result<Request> {
        let bytes = read_cut_file(
            self.file,
            interchange::MAX_BINARY_IMPORT_BYTES,
            "Binary track document exceeds 512 KiB",
        )?;
        let input = BinaryTrackImport {
            sequence_id: model::EntityId::parse(self.sequence)?,
            track_id: model::EntityId::parse(self.track)?,
            start: Some(super::projects::rational(&self.start)?),
            document_base64: STANDARD.encode(bytes),
            sources: read_track_bindings(self.sources)?,
        };
        self.context.request(command, serde_json::to_value(input)?)
    }
}

fn read_track_bindings(path: Option<PathBuf>) -> Result<Vec<interchange::OtioSource>> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let bytes = read_cut_file(
        path,
        interchange::MAX_OTIO_BYTES,
        "Track media bindings exceed 96 KiB",
    )?;
    Ok(commands::parse(commands::decode_json(&bytes)?)?)
}

fn read_cmx_file(path: PathBuf) -> Result<Vec<u8>> {
    read_cut_file(
        path,
        nw_domain::interchange::MAX_DOCUMENT_BYTES,
        "EDL input file exceeds 16 KiB",
    )
}

fn read_cut_file(path: PathBuf, limit: usize, message: &'static str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(DomainError::new("RESOURCE_LIMIT", message).into());
    }
    Ok(bytes)
}

#[cfg(test)]
pub(super) fn verify_gap_cli() {
    use clap::Parser;
    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        command: Timeline,
    }
    let id = "11111111-1111-4111-8111-111111111111";
    let command = |at: &str, extra: &[&str]| {
        Cli::try_parse_from(
            [
                "test",
                "navigate-gap",
                "--project",
                id,
                "--revision",
                "3",
                "--sequence",
                id,
                "--at",
                at,
                "--direction",
                "previous",
            ]
            .into_iter()
            .chain(extra.iter().copied()),
        )
        .unwrap()
        .command
        .prepare()
    };
    let test = command("48001/48000", &["--track", id]).unwrap();
    assert_eq!(test.command.id, model::gap_navigation::COMMAND);
    assert_eq!(test.project.as_ref().unwrap().id, id);
    assert!(test.project.unwrap().expected_revision.is_none());
    assert!(test.replay_scope.is_none() && test.idempotency_key.is_none());
    assert_eq!(
        test.params,
        json!({"sequence_id":id,"revision":"3",
        "at":{"num":"48001","den":"48000"},"direction":"previous","track_id":id})
    );
    assert!(command("0", &[]).unwrap().params.get("track_id").is_none());
    assert!(command("-1/4", &[]).is_err());
    assert!(command("0", &["--track", "track"]).is_err());
}
