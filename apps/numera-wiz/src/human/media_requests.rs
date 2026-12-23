//! Lower media and preview options to typed owner requests.
use super::*;

pub(super) fn media(command: Media) -> Result<Request> {
    Ok(match command {
        Media::Report { asset, format, .. } => {
            use nw_domain::reports::registered_inventory::{COMMAND, Input};
            let input = Input {
                asset_id: asset,
                format: commands::parse(json!(format))?,
            };
            query(COMMAND, serde_json::to_value(input)?)
        }
        Media::Probe { path, probe } => {
            let mut params = json!({"path":native_path(&path)?});
            probe.apply(&mut params)?;
            query("media.probe", params)
        }
        Media::BurnSubtitles { file } => {
            let mut input: nw_domain::subtitle_burn::BurnInput = commands::parse(document(&file)?)?;
            input.audio.validate()?;
            input.color.validate()?;
            input.output = native_path(Path::new(&input.output))?;
            query("subtitles.burn", serde_json::to_value(input)?)
        }
        Media::EditAudio { file } => {
            let mut input: nw_domain::audio_edit::EditInput = commands::parse(document(&file)?)?;
            input.output = native_path(Path::new(&input.output))?;
            query("audio.edit", serde_json::to_value(input)?)
        }
        Media::Encode { file } => {
            let mut input: nw_domain::avc_export::EncodeInput = commands::parse(document(&file)?)?;
            input.settings.validate()?;
            input.output = native_path(Path::new(&input.output))?;
            query("media.encode", serde_json::to_value(input)?)
        }
        Media::Retime { file } => {
            let mut input: nw_domain::video_retime::RetimeInput =
                commands::parse(document(&file)?)?;
            input.output = native_path(Path::new(&input.output))?;
            query("media.retime", serde_json::to_value(input)?)
        }
        Media::Join { file } => {
            let mut input: nw_domain::media_join::JoinInput = commands::parse(document(&file)?)?;
            input.validate()?;
            input.output = native_path(Path::new(&input.output))?;
            query("media.join", serde_json::to_value(input)?)
        }
        Media::Split { file } => {
            let input: nw_domain::packet_cut::SplitInput = commands::parse(document(&file)?)?;
            let mut input = input.resolve()?;
            for item in &mut input.outputs {
                item.output = native_path(Path::new(&item.output))?;
            }
            query("media.split_plan", serde_json::to_value(input)?)
        }
        Media::Normalize { file } => {
            let mut input: nw_domain::audio_normalization::NormalizeInput =
                commands::parse(document(&file)?)?;
            nw_domain::audio_normalization::validate_requests(&input.tracks)?;
            input.output = native_path(Path::new(&input.output))?;
            query("audio.normalize", serde_json::to_value(input)?)
        }
        Media::Cut {
            asset,
            start,
            end,
            out,
            drop_chapters,
            strategy,
            video_stream,
            drop_audio,
        } => {
            use nw_domain::packet_cut::{AccuratePicture, ChapterPolicy, CutInput, CutStrategy};
            use nw_domain::video_retime::AudioPolicy;
            if !drop_chapters {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Use --drop-chapters to confirm this cut's chapter policy",
                )
                .into());
            }
            let range = nw_domain::time::TimeRange {
                start: projects::rational(&start)?,
                end: projects::rational(&end)?,
            };
            let (strategy, picture) = match (strategy.as_str(), video_stream, drop_audio) {
                ("copy", None, false) => (CutStrategy::Copy, None),
                ("accurate", Some(stream_index), true) => (
                    CutStrategy::Accurate,
                    Some(AccuratePicture {
                        stream_index,
                        audio: AudioPolicy::Drop,
                    }),
                ),
                ("copy", _, _) => {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "--video-stream and --drop-audio require --strategy accurate",
                    )
                    .into());
                }
                _ => {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "--strategy accurate requires both --video-stream and --drop-audio",
                    )
                    .into());
                }
            };
            let cut = CutInput {
                asset_id: asset,
                output: native_path(&out)?,
                range,
                chapters: ChapterPolicy::Drop,
                strategy,
                picture,
            };
            cut.picture_retime()?;
            query("media.cut", json!(cut))
        }
        Media::PreviewFrame {
            asset,
            stream,
            frame,
            gpu_device,
            gpu_profile,
        } => {
            let input = nw_domain::preview::FrameInput {
                asset_id: asset,
                stream_index: stream,
                frame,
                compute: gpu_device
                    .as_deref()
                    .map(|device| {
                        nw_domain::preview::nvdec::ComputePolicy::required_profile(
                            device,
                            gpu_profile.unwrap_or(PreviewGpuProfile::H264).into(),
                        )
                    })
                    .transpose()?,
            };
            query("media.preview_frame", serde_json::to_value(input)?)
        }
        Media::PreviewSegment(input) => input.prepare(),
        Media::AnalyzeVolume { asset, stream } => query(
            "media.analyze.volume",
            json!({"asset_id":asset,"stream_index":stream}),
        ),
        Media::AnalyzeLoudness { asset, stream } => query(
            "media.analyze.loudness",
            json!({"asset_id":asset,"stream_index":stream}),
        ),
        Media::AnalyzeScenes {
            asset,
            stream,
            start,
            end,
            threshold_milli_percent,
        } => query(
            nw_domain::scene_analysis::COMMAND,
            json!({"asset_id": asset, "stream_index": stream, "threshold_milli_percent": threshold_milli_percent,
                "range": {"start": nw_domain::scene_analysis::parse_time(&start)?,
                    "end": nw_domain::scene_analysis::parse_time(&end)?}}),
        ),
        Media::ContactSheet {
            asset,
            stream_index,
            ..
        } => {
            nw_domain::projects::validate_id(&asset)?;
            query(
                nw_domain::contact_sheet::COMMAND,
                serde_json::to_value(nw_domain::contact_sheet::Input {
                    asset_id: asset,
                    stream_index,
                })?,
            )
        }
        Media::ExtractCover {
            asset,
            stream_index,
            ..
        } => {
            nw_domain::projects::validate_id(&asset)?;
            query(
                nw_domain::cover_extract::COMMAND,
                serde_json::to_value(nw_domain::cover_extract::Input {
                    asset_id: asset,
                    stream_index,
                })?,
            )
        }
        Media::AddCover { asset, image, out } => {
            nw_domain::projects::validate_id(&asset)?;
            nw_domain::projects::validate_id(&image)?;
            query(
                nw_domain::cover_add::COMMAND,
                serde_json::to_value(nw_domain::cover_add::Input {
                    asset_id: asset,
                    image_asset_id: image,
                    output: native_path(&out)?,
                })?,
            )
        }
        Media::RemoveCover {
            asset,
            stream_index,
            out,
        } => {
            nw_domain::projects::validate_id(&asset)?;
            query(
                nw_domain::cover_edit::REMOVE,
                serde_json::to_value(nw_domain::cover_edit::RemoveInput {
                    asset_id: asset,
                    stream_index,
                    output: native_path(&out)?,
                })?,
            )
        }
        Media::ReplaceCover {
            asset,
            stream_index,
            image,
            out,
        } => {
            nw_domain::projects::validate_id(&asset)?;
            nw_domain::projects::validate_id(&image)?;
            query(
                nw_domain::cover_edit::REPLACE,
                serde_json::to_value(nw_domain::cover_edit::ReplaceInput {
                    asset_id: asset,
                    stream_index,
                    image_asset_id: image,
                    output: native_path(&out)?,
                })?,
            )
        }
        Media::AnalyzeStream {
            asset,
            stream,
            kind,
            first,
            limit,
        } => {
            use nw_domain::stream_observations::{Input, Kind};
            let kind = match kind {
                ObservationKind::Packets => Kind::Packets,
                ObservationKind::Frames => Kind::Frames,
            };
            query(
                "media.analyze.stream",
                serde_json::to_value(Input {
                    asset_id: asset,
                    stream_index: stream,
                    kind,
                    first,
                    limit,
                })?,
            )
        }
        Media::CompareVideo {
            reference,
            reference_stream,
            reference_start,
            candidate,
            candidate_stream,
            candidate_start,
            frames,
        } => {
            use nw_domain::reference_metrics::{CompareInput, Window};
            let input = CompareInput {
                reference: Window {
                    asset_id: reference,
                    stream_index: reference_stream,
                    start_frame: reference_start,
                },
                candidate: Window {
                    asset_id: candidate,
                    stream_index: candidate_stream,
                    start_frame: candidate_start,
                },
                frame_count: frames,
            };
            input.frame_ranges()?;
            query("media.analyze.reference", serde_json::to_value(input)?)
        }
        Media::CompareAudio { asset, streams } => query(
            "media.analyze.audio_tracks",
            json!({"asset_id":asset,"stream_indices":streams}),
        ),
        Media::Capabilities(Capabilities::Inspect) => {
            query("capabilities.inspect", json!({"scope":"components"}))
        }
        Media::Capabilities(Capabilities::Refresh {
            force,
            devices,
            h264_mirror_job,
            h264_mirror_pair,
        }) => {
            let mut params = if let Some(job) = h264_mirror_job {
                json!({"components":false,"h264_mirror_job":job})
            } else {
                json!({"force":force,"devices":devices,"components":true})
            };
            if let Some(file) = h264_mirror_pair {
                let pair: nw_domain::capabilities::H264MirrorPairInput =
                    commands::parse(document(&file)?)?;
                pair.validate()?;
                params["h264_mirror_pair"] = serde_json::to_value(pair)?;
            }
            query("capabilities.refresh", params)
        }
        Media::Capabilities(Capabilities::Clear { fingerprint }) => query(
            "capabilities.clear",
            json!({"namespace":"components","fingerprint":fingerprint}),
        ),
    })
}

pub(super) fn previews(command: Previews) -> Result<Request> {
    Ok(match command {
        Previews::Observe {
            asset,
            stream,
            frame,
            ..
        } => query(
            nw_domain::preview::OBSERVE_COMMAND,
            serde_json::to_value(nw_domain::preview::ObserveInput::source(
                asset, stream, frame,
            ))?,
        ),
        Previews::ObserveTimeline {
            project,
            sequence,
            revision,
            at,
            ..
        } => {
            let input = nw_domain::preview::ObserveInput::timeline(
                nw_domain::projects::ProjectId::parse(project)?,
                nw_domain::projects::EntityId::parse(sequence)?,
                nw_domain::projects::Revision::parse(&revision)?,
                projects::rational(&at)?,
            );
            query(
                nw_domain::preview::OBSERVE_COMMAND,
                serde_json::to_value(input)?,
            )
        }
        Previews::ObserveAudio {
            asset,
            stream,
            start_sample,
            end_sample,
            sample_rate,
            channel_layout,
            ..
        } => {
            use nw_domain::{
                media::AudioLayout,
                preview::{
                    AudioEncoding, AudioObservationInput, AudioTarget, Delivery, OBSERVE_COMMAND,
                    ObserveInput, SampleRange, SourcePolicy,
                },
            };
            let channel_layout = match channel_layout.as_str() {
                "mono" => AudioLayout::Mono,
                "stereo" => AudioLayout::Stereo,
                _ => {
                    return Err(
                        DomainError::new("VALIDATION_ERROR", "Choose mono or stereo").into(),
                    );
                }
            };
            let input = AudioObservationInput {
                target: AudioTarget {
                    asset_id: asset,
                    stream_index: stream,
                },
                range: SampleRange {
                    start: start_sample,
                    end: end_sample,
                },
                sample_rate,
                channel_layout,
                source_policy: SourcePolicy::OriginalRequired,
                encoding: AudioEncoding::WavePcm16 {},
                delivery: Delivery::Inline,
            };
            input.frames()?;
            query(
                OBSERVE_COMMAND,
                serde_json::to_value(ObserveInput::Audio(input))?,
            )
        }
        Previews::Scope {
            project,
            sequence,
            revision,
            at,
            kind,
            generation,
            ..
        } => {
            use nw_domain::scopes::{COMMAND, ScopeKind, ScopeRequest};
            let kind = match kind {
                SignalScope::Histogram => ScopeKind::LumaHistogram,
                SignalScope::Waveform => ScopeKind::LumaWaveform,
                SignalScope::RgbParade => ScopeKind::RgbParade,
                SignalScope::Vectorscope => ScopeKind::ChromaVectorscope,
            };
            let input = ScopeRequest {
                sequence_id: nw_domain::projects::EntityId::parse(sequence)?,
                revision: nw_domain::projects::Revision::parse(&revision)?,
                at: projects::rational(&at)?,
                kind,
                generation,
            };
            let mut request = query(COMMAND, serde_json::to_value(input)?);
            request.project = Some(commands::ProjectRef {
                id: nw_domain::projects::ProjectId::parse(project)?.to_string(),
                expected_revision: None,
            });
            request
        }
        Previews::SignalStatistics {
            project,
            sequence,
            revision,
            at,
            generation,
        } => {
            use nw_domain::scopes::{STATISTICS_COMMAND, StatisticsRequest};
            let input = StatisticsRequest {
                sequence_id: nw_domain::projects::EntityId::parse(sequence)?,
                revision: nw_domain::projects::Revision::parse(&revision)?,
                at: projects::rational(&at)?,
                generation,
            };
            let mut request = query(STATISTICS_COMMAND, serde_json::to_value(input)?);
            request.project = Some(commands::ProjectRef {
                id: nw_domain::projects::ProjectId::parse(project)?.to_string(),
                expected_revision: None,
            });
            request
        }
    })
}
