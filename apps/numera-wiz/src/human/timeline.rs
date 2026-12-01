//! Typed finite timeline intent lowers through the shared canonical request port.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::interchange::{self, BinaryTrackImport, OtioImportInput};
use nw_domain::{projects as model, time::TimeRange};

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
    /// Read or save the captured sequence's SubRip sidecar.
    ExportCaptions {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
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

impl Timeline {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::AddDipToBlack {
                context,
                outgoing_clip,
                incoming_clip,
                frames_per_side,
            } => {
                let input = model::transitions::AddDip {
                    outgoing_clip: model::EntityId::parse(outgoing_clip)?,
                    incoming_clip: model::EntityId::parse(incoming_clip)?,
                    frames_per_side,
                };
                context.request(model::transitions::ADD, serde_json::to_value(input)?)
            }
            Self::RemoveDipToBlack {
                context,
                clip,
                transition,
            } => {
                let input = model::transitions::RemoveDip {
                    clip_id: model::EntityId::parse(clip)?,
                    transition_id: model::EntityId::parse(transition)?,
                };
                context.request(model::transitions::REMOVE, serde_json::to_value(input)?)
            }
            Self::ExportFrame {
                project,
                revision,
                sequence,
                at,
                ..
            } => {
                let sequence_id = model::EntityId::parse(sequence)?;
                let revision = model::Revision::parse(&revision)?;
                let at = super::projects::rational(&at)?;
                let mut request = query(
                    nw_domain::preview::FRAME_EXPORT_COMMAND,
                    json!({
                        "sequence_id":sequence_id,"revision":revision,"at":at,
                    }),
                );
                request.project = Some(commands::ProjectRef {
                    id: model::ProjectId::parse(project)?.to_string(),
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::ExportGif {
                project,
                revision,
                sequence,
                first_start,
                first_end,
                second_start,
                second_end,
                width,
                fps,
                loop_forever,
                ..
            } => {
                use nw_domain::gif_export::{COMMAND, Input, Loop, PalettePolicy, Settings};
                use nw_domain::time::TimeRange;
                let time = super::projects::rational;
                let input = Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                    keep_ranges: [
                        TimeRange {
                            start: time(&first_start)?,
                            end: time(&first_end)?,
                        },
                        TimeRange {
                            start: time(&second_start)?,
                            end: time(&second_end)?,
                        },
                    ],
                    settings: Settings {
                        width,
                        fps,
                        palette_policy: PalettePolicy::FullFrame,
                        loop_mode: if loop_forever {
                            Loop::Forever
                        } else {
                            Loop::Once
                        },
                    },
                };
                input.window()?;
                let mut request = query(COMMAND, serde_json::to_value(input)?);
                request.project = Some(commands::ProjectRef {
                    id: model::ProjectId::parse(project)?.to_string(),
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::ReverseMatchFrame {
                project,
                revision,
                sequence,
                track,
                asset,
                source_sha256,
                stream_index,
                frame,
            } => {
                let input = model::reverse_match::Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    track_id: model::EntityId::parse(track)?,
                    revision: model::Revision::parse(&revision)?,
                    asset_id: asset,
                    source_sha256,
                    stream_index,
                    frame_index: frame,
                };
                model::validate_id(&project)?;
                input.validate()?;
                let mut request =
                    query(model::reverse_match::COMMAND, serde_json::to_value(input)?);
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::ListThroughEdits {
                project,
                revision,
                sequence,
                track,
                start,
                end,
            } => {
                model::validate_id(&project)?;
                let input = model::through_edits::Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    track_id: model::EntityId::parse(track)?,
                    revision: model::Revision::parse(&revision)?,
                    range: TimeRange {
                        start: super::projects::rational(&start)?,
                        end: super::projects::rational(&end)?,
                    },
                };
                input.range.validate()?;
                let mut request =
                    query(model::through_edits::COMMAND, serde_json::to_value(input)?);
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::Viewport { command } => command.prepare(),
            Self::UpdateCaptions {
                context,
                sequence,
                language,
                file,
            } => {
                use model::captions;
                let bytes =
                    read_cut_file(file, captions::MAX_BYTES, "SubRip document exceeds 12 KiB")?;
                let document = String::from_utf8(bytes)
                    .map_err(|_| model::invalid("SubRip document must use UTF-8"))?;
                captions::parse_srt(&language, &document)?;
                let input = captions::UpdateInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    language,
                    document,
                };
                context.request(captions::UPDATE, serde_json::to_value(input)?)
            }
            Self::SplitCaption {
                context,
                target,
                at_ms,
                text_split_policy,
            } => {
                use model::captions;
                let (sequence_id, cue) = target.target()?;
                let input = captions::SplitInput {
                    sequence_id,
                    cue,
                    at_ms,
                    text_split_policy: commands::parse(json!(text_split_policy))?,
                };
                context.request(captions::SPLIT, serde_json::to_value(input)?)
            }
            Self::RetimeCaption {
                context,
                target,
                start_ms,
                end_ms,
            } => {
                use model::captions;
                let (sequence_id, cue) = target.target()?;
                let input = captions::RetimeInput {
                    sequence_id,
                    cue,
                    start_ms,
                    end_ms,
                };
                context.request(captions::RETIME, serde_json::to_value(input)?)
            }
            Self::MergeCaptions {
                context,
                sequence,
                cues,
                join_text_policy,
                gap_policy,
            } => {
                use model::captions;
                let input = captions::MergeInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    cues,
                    join_text_policy: commands::parse(json!(join_text_policy))?,
                    gap_policy: commands::parse(json!(gap_policy))?,
                };
                context.request(captions::MERGE, serde_json::to_value(input)?)
            }
            Self::RemoveCaptions {
                context,
                sequence,
                cues,
            } => {
                use model::captions;
                let input = captions::RemoveInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    cues,
                };
                context.request(captions::REMOVE, serde_json::to_value(input)?)
            }
            Self::AddCaption {
                context,
                sequence,
                start_ms,
                end_ms,
                text,
            } => {
                use model::captions;
                let input = captions::AddInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    start_ms,
                    end_ms,
                    text,
                };
                context.request(captions::ADD, serde_json::to_value(input)?)
            }
            Self::MoveCaptions {
                context,
                sequence,
                cues,
                delta_ms,
            } => {
                use model::captions;
                let input = captions::MoveInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    cues,
                    delta_ms,
                };
                context.request(captions::MOVE, serde_json::to_value(input)?)
            }
            Self::ExportCaptions {
                project,
                revision,
                sequence,
                out: _,
            } => {
                use model::captions;
                model::validate_id(&project)?;
                let input = captions::ExportInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                };
                let mut request = query(captions::EXPORT, serde_json::to_value(input)?);
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::PlaceSceneSubclip {
                context,
                subclip,
                sequence,
                track,
                at,
            } => {
                use nw_domain::scene_analysis::{self, PlaceSubclip};
                let input = PlaceSubclip {
                    subclip_id: model::EntityId::parse(subclip)?,
                    sequence_id: model::EntityId::parse(sequence)?,
                    track_id: model::EntityId::parse(track)?,
                    sequence_start: scene_analysis::parse_time(&at)?,
                };
                context.request(scene_analysis::PLACE_COMMAND, serde_json::to_value(input)?)
            }
            Self::ApplyScenes {
                context,
                clip,
                mode,
                report,
                ticks,
            } => {
                use nw_domain::scene_analysis::{self, ApplyInput, Report};
                let raw = read_cut_file(
                    report,
                    commands::MAX_COMMAND_BYTES,
                    "Scene report exceeds 1 MiB",
                )?;
                let json = commands::decode_json(&raw)?;
                let report: Report = commands::parse(json.get("result").cloned().unwrap_or(json))?;
                let input = ApplyInput {
                    clip_id: model::EntityId::parse(clip)?,
                    mode: commands::parse(json!(mode))?,
                    selection: report.selection.clone(),
                    source_sha256: report.source_sha256.clone(),
                    ffmpeg_sha256: report.ffmpeg_sha256.clone(),
                    ticks,
                };
                input.verified_points(&report)?;
                context.request(scene_analysis::APPLY_COMMAND, serde_json::to_value(input)?)
            }
            Self::RemoveGap {
                context,
                sequence,
                tracks,
                start,
                end,
            } => {
                let range = TimeRange {
                    start: super::projects::rational(&start)?,
                    end: super::projects::rational(&end)?,
                };
                range.validate()?;
                let input: model::RemoveGapInput = commands::parse(json!({
                    "sequence_id":sequence,"track_ids":tracks,"range":range
                }))?;
                context.request("timeline.remove_gap", serde_json::to_value(input)?)
            }
            Self::ExportEdl(args) => args.prepare("interchange.edl.export"),
            Self::ExportOtio(args) => args.prepare("interchange.otio.export"),
            Self::ExportFcp7(args) => args.prepare("interchange.fcp7.export"),
            Self::ExportFcpxml(args) => args.prepare("interchange.fcpxml.export"),
            Self::ExportAaf(args) => args.prepare("interchange.aaf.export"),
            Self::ExportOmf(args) => args.prepare("interchange.omf.export"),
            Self::ImportEdl {
                context,
                sequence,
                track,
                fps,
                file,
                reels,
            } => {
                let reels = if let Some(path) = reels {
                    commands::parse(commands::decode_json(&read_cmx_file(path)?)?)?
                } else {
                    Vec::new()
                };
                let document = String::from_utf8(read_cmx_file(file)?)
                    .map_err(|_| DomainError::new("EDL_INVALID", "EDL document must be UTF-8"))?;
                let input = nw_domain::interchange::EdlImportInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    track_id: model::EntityId::parse(track)?,
                    frames_per_second: fps,
                    document,
                    reels,
                };
                context.request("interchange.edl.import", serde_json::to_value(input)?)
            }
            Self::ImportOtio(args) => args.prepare("interchange.otio.import", "OTIO_INVALID"),
            Self::ImportFcp7(args) => args.prepare("interchange.fcp7.import", "FCP7_INVALID"),
            Self::ImportFcpxml(args) => args.prepare("interchange.fcpxml.import", "FCPXML_INVALID"),
            Self::ImportAaf(args) => args.prepare_binary("interchange.aaf.import"),
            Self::ImportOmf(args) => args.prepare_binary("interchange.omf.import"),
            Self::PreviewSegment {
                project,
                revision,
                sequence,
                start,
                end,
                continuous,
                ..
            } => {
                model::validate_id(&project)?;
                let input = nw_domain::preview::ProgramSegmentInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                    range: TimeRange {
                        start: super::projects::rational(&start)?,
                        end: super::projects::rational(&end)?,
                    },
                };
                input.range.validate()?;
                let id = if continuous {
                    nw_domain::preview::PROGRAM_PLAYBACK_COMMAND
                } else {
                    nw_domain::preview::PROGRAM_SEGMENT_COMMAND
                };
                let mut request = query(id, serde_json::to_value(input)?);
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::PreviewFrame {
                project,
                revision,
                sequence,
                at,
            } => {
                model::validate_id(&project)?;
                model::validate_id(&sequence)?;
                model::Revision::parse(&revision)?;
                let at = super::projects::rational(&at)?;
                let mut request = query(
                    "timeline.preview_frame",
                    json!({"sequence_id":sequence,"revision":revision,"at":at}),
                );
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::Render {
                project,
                revision,
                sequence,
                start,
                end,
                mixed,
                mux_captions,
            } => {
                model::validate_id(&project)?;
                model::validate_id(&sequence)?;
                model::Revision::parse(&revision)?;
                let range = TimeRange {
                    start: super::projects::rational(&start)?,
                    end: super::projects::rational(&end)?,
                };
                range.validate()?;
                let mut params = json!({"sequence_id":sequence,"revision":revision,"range":range,
                    "output":{"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le",
                        "destination":{"kind":"download"}}});
                let mut request = if mixed {
                    params["contract_kind"] = json!("media_v2");
                    if mux_captions {
                        params["output"]["captions"] = json!(nw_domain::media::CaptionMux::Subrip);
                    }
                    let input: nw_domain::media::RenderContractV2 = commands::parse(params)?;
                    query("timeline.render_mixed", serde_json::to_value(input)?)
                } else {
                    params["output"]["audio"] = json!("silence");
                    let input: nw_domain::media::RenderInput = commands::parse(params)?;
                    query("timeline.render", serde_json::to_value(input)?)
                };
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
        }
    }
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
