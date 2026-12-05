//! Lower ordinary timeline options to the canonical owner request.
use super::*;

impl Timeline {
    pub(in crate::human) fn prepare(self) -> Result<Request> {
        match self {
            Self::MixPeakReview {
                project,
                sequence,
                revision,
                start,
                end,
                target_centidbfs,
            } => {
                let input = model::mix_peak::Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                    range: TimeRange {
                        start: crate::human::projects::rational(&start)?,
                        end: crate::human::projects::rational(&end)?,
                    },
                    target_centidbfs,
                };
                input.validate()?;
                let mut request = query(model::mix_peak::COMMAND, serde_json::to_value(input)?);
                request.project = Some(commands::ProjectRef {
                    id: model::ProjectId::parse(project)?.to_string(),
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::AddEdit {
                context,
                sequence,
                at,
                clip,
                track,
            } => {
                let input = model::add_edit::Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    at_sequence: super::super::projects::rational(&at)?,
                    selected_clip_ids: clip
                        .into_iter()
                        .map(model::EntityId::parse)
                        .collect::<nw_domain::Result<_>>()?,
                    target_track_id: track.map(model::EntityId::parse).transpose()?,
                };
                input.validate()?;
                context.request(model::add_edit::COMMAND, serde_json::to_value(input)?)
            }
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
                let at = crate::human::projects::rational(&at)?;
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
                boomerang,
                repeat_count,
                loop_forever,
                ..
            } => {
                use nw_domain::gif_export::{
                    COMMAND, Input, Loop, PalettePolicy, Playback, Settings,
                };
                use nw_domain::time::TimeRange;
                let time = crate::human::projects::rational;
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
                        playback: Playback {
                            boomerang,
                            repeat_count,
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
            Self::MatchFrame {
                project,
                revision,
                sequence,
                clip,
                at,
            } => {
                let input = model::frame_match::Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    clip_id: model::EntityId::parse(clip)?,
                    revision: model::Revision::parse(&revision)?,
                    at: crate::human::projects::rational(&at)?,
                };
                let mut request = query(model::frame_match::COMMAND, serde_json::to_value(input)?);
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
            Self::NavigateGap {
                project,
                revision,
                sequence,
                track,
                at,
                direction,
            } => {
                use model::gap_navigation::{COMMAND, Direction, Input};
                model::validate_id(&project)?;
                let input = Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                    at: crate::human::projects::rational(&at)?,
                    direction: match direction.as_str() {
                        "next" => Direction::Next,
                        "previous" => Direction::Previous,
                        _ => return Err(model::invalid("Choose next or previous gap").into()),
                    },
                    track_id: track.map(model::EntityId::parse).transpose()?,
                };
                input.validate()?;
                let mut request = query(COMMAND, serde_json::to_value(input)?);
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
                        start: crate::human::projects::rational(&start)?,
                        end: crate::human::projects::rational(&end)?,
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
                format,
                out: _,
            } => {
                use model::captions;
                model::validate_id(&project)?;
                let input = captions::ExportInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                };
                let command = if format == "vtt" {
                    captions::EXPORT_VTT
                } else {
                    captions::EXPORT
                };
                let mut request = query(command, serde_json::to_value(input)?);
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
                    start: crate::human::projects::rational(&start)?,
                    end: crate::human::projects::rational(&end)?,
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
                resolution,
                ..
            } => {
                model::validate_id(&project)?;
                let input = nw_domain::preview::ProgramSegmentInput {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                    range: TimeRange {
                        start: crate::human::projects::rational(&start)?,
                        end: crate::human::projects::rational(&end)?,
                    },
                    resolution: resolution.unwrap_or_default(),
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
                let at = crate::human::projects::rational(&at)?;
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
                    start: crate::human::projects::rational(&start)?,
                    end: crate::human::projects::rational(&end)?,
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
