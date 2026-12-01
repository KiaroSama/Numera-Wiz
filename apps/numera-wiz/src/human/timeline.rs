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
    },
}

impl Timeline {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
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
