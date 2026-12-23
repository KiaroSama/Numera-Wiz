//! Observe source packet clocks, cut boundaries and audio sample extents.
use super::*;
use crate::avc_export::{MAX_NVENC_DECODE_PIXELS, NvencFrameLayout};

pub(crate) struct AudioPacketFact {
    pub(crate) bytes: i64,
    pub(crate) fingerprint: Option<[u8; 32]>,
    pub(crate) duration: Option<Rational>,
}

pub(crate) async fn audio_packet_facts(
    engine: &Engine,
    input: admission::Input,
    probe: &MediaProbe,
    indices: &[u32],
    require_clean: bool,
    cancel: CancellationToken,
) -> Result<BTreeMap<u32, AudioPacketFact>> {
    let clocks = indices
        .iter()
        .map(|&index| stream_clock(probe, index).map(|clock| (index, clock)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let observer: Observer = Arc::new(|_| Box::pin(async { Ok(()) }));
    let ledger = Arc::new(Mutex::new(Ledger::with_clocks(clocks, None)));
    let consumer = ledger.clone();
    let scan = consume_admitted_packets(
        engine,
        input,
        Some("a"),
        cancel,
        &observer,
        nw_domain::execution::CleanupLimits::default().operation,
        move |bytes| {
            consumer
                .lock()
                .map_err(|_| invalid("Packet parser lock poisoned"))?
                .feed(bytes)
        },
    )
    .await?;
    if require_clean && scan.diagnostic_bytes != 0 {
        return Err(DomainError::new(
            "MEASUREMENT_UNAVAILABLE",
            "The sparse audio packet scan reported a demuxer error",
        ));
    }
    let ledger = take_observation(ledger)?;
    ledger.finish()?;
    ledger
        .streams
        .into_iter()
        .map(|(index, stream)| {
            let bytes = i64::try_from(stream.bytes)
                .map_err(|_| invalid("Audio packet size exceeds signed range"))?;
            let complete_clock = !stream.irregular_clock && stream.packets > 0;
            let duration = stream
                .first
                .zip(stream.last_end)
                .and_then(|((first, _), end)| end.checked_sub(first).ok())
                .filter(|duration| complete_clock && *duration > Rational::ZERO);
            let fingerprint = complete_clock.then(|| stream.hash.finalize().into());
            Ok((
                index,
                AudioPacketFact {
                    bytes,
                    fingerprint,
                    duration,
                },
            ))
        })
        .collect()
}

pub(crate) async fn check_cut(
    engine: &Engine,
    source: &nw_domain::records::Asset,
    window: TimeRange,
    cancel: CancellationToken,
) -> Result<()> {
    let observer: Observer = Arc::new(|_| Box::pin(async { Ok(()) }));
    let ledger = scan(
        engine,
        Path::new(&source.identity.path),
        &source.probe,
        cancel,
        &observer,
        nw_domain::execution::CleanupLimits::default().operation,
        Some(window),
    )
    .await?;
    validate_cut(&ledger, &source.probe, window)
}

pub(crate) async fn check_cuts(
    engine: &Engine,
    source: &nw_domain::records::Asset,
    windows: &[TimeRange],
    cancel: CancellationToken,
) -> Result<Vec<Result<()>>> {
    let observer: Observer = Arc::new(|_| Box::pin(async { Ok(()) }));
    let ledgers = windows
        .iter()
        .map(|&window| Ledger::new(&source.probe, Some(window)).map(Ok))
        .collect::<Result<Vec<Result<Ledger>>>>()?;
    let scan = Arc::new(Mutex::new((ProbeRecords::new(b"{\"packets\":["), ledgers)));
    let consumer = scan.clone();
    consume_packets(
        engine,
        Path::new(&source.identity.path),
        cancel,
        &observer,
        nw_domain::execution::CleanupLimits::default().operation,
        move |bytes| {
            let mut shared = consumer
                .lock()
                .map_err(|_| invalid("Packet parser lock poisoned"))?;
            let (parser, ledgers) = &mut *shared;
            parser.feed(bytes, |packet| {
                for entry in ledgers.iter_mut() {
                    if let Ok(ledger) = entry
                        && let Err(error) = Ledger::packet(
                            &ledger.clocks,
                            &ledger.normalized_pcm,
                            &mut ledger.streams,
                            ledger.window,
                            ledger.shift,
                            &packet,
                        )
                    {
                        *entry = Err(error);
                    }
                }
                Ok(())
            })
        },
    )
    .await?;
    let (parser, ledgers) = take_observation(scan)?;
    parser.finish()?;
    Ok(ledgers
        .into_iter()
        .zip(windows)
        .map(|(ledger, &window)| {
            ledger.and_then(|ledger| validate_cut(&ledger, &source.probe, window))
        })
        .collect())
}

pub(super) fn validate_cut(ledger: &Ledger, probe: &MediaProbe, range: TimeRange) -> Result<()> {
    let mut picture = probe
        .streams
        .iter()
        .filter(|stream| {
            stream.kind == nw_domain::mux::StreamKind::Video && !stream.attached_picture()
        })
        .peekable();
    if picture.peek().is_none()
        || picture.any(|stream| {
            ledger
                .streams
                .get(&stream.index)
                .and_then(|entry| entry.first)
                != Some((range.start, true))
        })
    {
        return Err(DomainError::new(
            "COPY_BOUNDARY_UNQUALIFIED",
            "Start must match an original keyframe on each retained picture stream",
        ));
    }
    Ok(())
}

#[derive(Default)]
struct FrameClock {
    count: u64,
    last: Option<Rational>,
    hash: Sha256,
}

struct PictureSelection {
    index: u32,
    nvenc_layout: Option<NvencFrameLayout>,
}

async fn decoded_picture_clock(
    engine: &Engine,
    path: &Path,
    probe: &MediaProbe,
    selection: PictureSelection,
    cancel: CancellationToken,
    observer: &Observer,
    deadline: nw_domain::execution::DeadlinePolicy,
) -> Result<(u64, sha2::digest::Output<Sha256>)> {
    let PictureSelection {
        index,
        nvenc_layout,
    } = selection;
    let clock = stream_clock(probe, index)?;
    let source = path.to_owned();
    let admission_cancel = cancel.clone();
    let input = crate::blocking(move || admission::open(&source, &admission_cancel)).await?;
    let mut args = ["-v", "error", "-max_alloc", "67108864", "-select_streams"]
        .map(str::to_owned)
        .to_vec();
    args.push(index.to_string());
    let mut frame_entries = "frame=stream_index,pts".to_owned();
    if nvenc_layout.is_some() {
        args.extend(["-max_pixels".into(), MAX_NVENC_DECODE_PIXELS.to_string()]);
        frame_entries.push_str(",width,height,sample_aspect_ratio,pix_fmt,interlaced_frame,color_range,color_space,color_primaries,color_transfer");
    }
    frame_entries.push_str(":frame_tags=:frame_side_data_list=:frame_side_data=:frame_side_data_components=:frame_side_data_component=:frame_side_data_pieces=:frame_side_data_piece=");
    args.extend(
        [
            "-threads",
            "1",
            "-show_frames",
            "-show_entries",
            &frame_entries,
            "-of",
            "json=compact=1:string_validation=fail",
        ]
        .map(str::to_owned),
    );
    args.extend(input.options());
    args.extend(["-i".into(), "fd:".into()]);
    let mut prepared = vec![engine.ffprobe.path.clone()];
    prepared.extend(args.clone());
    observer(ExecutionEvent::Prepared(prepared)).await?;
    let state = Arc::new(Mutex::new((
        ProbeRecords::new(b"{\"frames\":["),
        FrameClock::default(),
    )));
    let consumer = state.clone();
    let ticket = engine.process_budget.acquire(&cancel).await?;
    let output = nw_platform::process::stream_readonly_with_policy(
        Path::new(&engine.ffprobe.path),
        &args,
        deadline,
        input.file,
        Box::new(move |bytes| {
            let mut state = consumer
                .lock()
                .map_err(|_| invalid("Decoded picture clock lock poisoned"))?;
            let (parser, frames) = &mut *state;
            parser.feed(bytes, |record| {
                if record["stream_index"].as_u64() != Some(u64::from(index)) {
                    return Err(invalid("Unexpected decoded picture stream"));
                }
                if nvenc_layout.as_ref().is_some_and(|layout| !layout.matches(&record)) {
                    return Err(invalid("A decoded NVIDIA source or output frame differs from the reviewed raster or SDR signaling"));
                }
                let time = timestamp(&record["pts"], clock)?
                    .ok_or_else(|| invalid("Missing decoded picture presentation time"))?;
                if frames.last.is_some_and(|last| last >= time) {
                    return Err(invalid("Decoded picture timestamps must strictly increase"));
                }
                frames.last = Some(time);
                frames.count += 1;
                frames.hash.update(time.numerator().to_be_bytes());
                frames.hash.update(time.denominator().to_be_bytes());
                Ok(())
            })
        }),
        cancel,
    )
    .await;
    if ticket.finish(output)?.diagnostic_bytes != 0 {
        return Err(invalid(
            "ffprobe reported errors while verifying the decoded picture clock",
        ));
    }
    let (parser, frames) = take_observation(state)?;
    parser.finish()?;
    if frames.count == 0 {
        return Err(invalid(
            "The reviewed video stream produced no decoded pictures",
        ));
    }
    Ok((frames.count, frames.hash.finalize()))
}

pub(crate) async fn verify_avc_timing(
    engine: &Engine,
    plan: &Plan,
    path: &Path,
    observed: &MediaProbe,
    cancel: CancellationToken,
    observer: &Observer,
) -> Result<String> {
    let encode = plan.avc_export.as_ref().expect("Reviewed AVC export");
    let codec = match encode.codec {
        nw_domain::avc_export::VideoCodec::H264 => "AVC",
        nw_domain::avc_export::VideoCodec::Hevc => "HEVC",
        nw_domain::avc_export::VideoCodec::Av1 => "AV1",
        nw_domain::avc_export::VideoCodec::Vp9 => "VP9",
        nw_domain::avc_export::VideoCodec::Mpeg4 => "MPEG-4 Part 2",
    };
    let deadline = plan.execution_limits.clone().unwrap_or_default().operation;
    let source = scan(
        engine,
        Path::new(&plan.source.identity.path),
        &plan.source.probe,
        cancel.clone(),
        observer,
        deadline,
        None,
    )
    .await?;
    let output = scan(
        engine,
        path,
        observed,
        cancel.clone(),
        observer,
        deadline,
        None,
    )
    .await?;
    let (input_picture, output_picture) = source
        .streams
        .get(&encode.video_stream)
        .zip(output.streams.get(&0))
        .ok_or_else(|| invalid("Missing original or exported picture clock"))?;
    let picture = &plan.resolution.streams[0];
    let picture_count = if picture.codec == "ffv1" {
        if !input_picture.same_complete_presentation(output_picture) {
            return Err(invalid(
                "AVC encoding changed the source frame presentation times",
            ));
        }
        input_picture.packets
    } else {
        let nvenc_layout = if encode.required_gpu().is_some() {
            let original = plan
                .source
                .probe
                .stream_details
                .get(&encode.video_stream)
                .ok_or_else(|| invalid("The NVENC source has no retained picture layout"))?;
            Some(NvencFrameLayout::from_reviewed(original)?)
        } else {
            None
        };
        let original = decoded_picture_clock(
            engine,
            Path::new(&plan.source.identity.path),
            &plan.source.probe,
            PictureSelection {
                index: encode.video_stream,
                nvenc_layout,
            },
            cancel.clone(),
            observer,
            deadline,
        )
        .await?;
        let nvenc_layout = if encode.nvenc_profile()
            == Some(nw_domain::avc_export::NvencProfile::H264NvencCqp18CudaTranspose)
        {
            nvenc_layout.map(NvencFrameLayout::transpose_square_pixels)
        } else {
            nvenc_layout
        };
        let rendered = decoded_picture_clock(
            engine,
            path,
            observed,
            PictureSelection {
                index: 0,
                nvenc_layout,
            },
            cancel,
            observer,
            deadline,
        )
        .await?;
        if original != rendered {
            return Err(invalid(
                "AVC encoding changed the source decoded frame presentation times",
            ));
        }
        original.0
    };
    if let nw_domain::avc_export::Audio::Aac { stream_index, .. } = encode.audio {
        let first = |ledger: &Ledger, index: u32| {
            ledger
                .streams
                .get(&index)
                .and_then(|entry| entry.first.map(|(time, _)| time).zip(entry.last_end))
                .ok_or_else(|| invalid("Missing original or encoded audio clock"))
        };
        let (input_start, input_end) = first(&source, stream_index)?;
        let (output_start, output_end) = first(&output, 1)?;
        let tolerance = Rational::new(64, 1000)?;
        let within = |input: Rational, output: Rational| -> Result<bool> {
            Ok(input.max(output).checked_sub(input.min(output))? <= tolerance)
        };
        if !within(input_start, output_start)? || !within(input_end, output_end)? {
            return Err(invalid(
                "AAC timing differs beyond the reviewed encoder delay tolerance",
            ));
        }
    }
    Ok(format!(
        "Verified {picture_count} original picture presentation times across the {codec} output."
    ))
}

pub(crate) async fn check_join_clock(
    engine: &Engine,
    source: &nw_domain::records::Asset,
    streams: &[nw_domain::mux::Stream],
    duration: Rational,
    cancel: CancellationToken,
) -> Result<()> {
    let observer: Observer = Arc::new(|_| Box::pin(async { Ok(()) }));
    let observed = scan(
        engine,
        Path::new(&source.identity.path),
        &source.probe,
        cancel,
        &observer,
        nw_domain::execution::CleanupLimits::default().operation,
        None,
    )
    .await?;
    for stream in streams {
        let accepted = observed.streams.get(&stream.index).is_some_and(|ledger| {
            !ledger.irregular_clock
                && ledger.first.is_some_and(|(first, key)| {
                    first == Rational::ZERO
                        && (stream.kind != nw_domain::mux::StreamKind::Video || key)
                })
                && ledger.last_end.is_some_and(|end| end <= duration)
        });
        if !accepted {
            return Err(DomainError::new(
                "JOIN_INCOMPATIBLE",
                "Original copy segments require zero-based packet clocks, ordinary picture keyframes, and no packets beyond the reviewed boundary",
            ));
        }
    }
    Ok(())
}

pub(crate) async fn verify_join(
    engine: &Engine,
    plan: &Plan,
    path: &Path,
    observed: &MediaProbe,
    cancel: CancellationToken,
    observer: &Observer,
) -> Result<String> {
    let join = plan.media_join.as_ref().expect("Reviewed packet join");
    let deadline = plan.execution_limits.clone().unwrap_or_default().operation;
    let mut offset = Rational::ZERO;
    let mut expected = BTreeMap::new();
    for (source, duration) in join.all(&plan.source) {
        let mut ledger = Ledger::new(&source.probe, None)?;
        ledger.shift = offset;
        ledger.streams = expected;
        expected = scan_into(
            engine,
            Path::new(&source.identity.path),
            ledger,
            cancel.clone(),
            observer,
            deadline,
        )
        .await?
        .streams;
        offset = offset.checked_add(duration)?;
    }
    let actual = scan(engine, path, observed, cancel, observer, deadline, None).await?;
    let mut packets = 0u64;
    for (source, output) in plan.resolution.streams.iter().zip(&observed.streams) {
        let (left, right) = expected
            .get(&source.index)
            .zip(actual.streams.get(&output.index))
            .ok_or_else(|| invalid("Missing joined packet ledger"))?;
        if left.packets != right.packets
            || left.bytes != right.bytes
            || left.hash.clone().finalize() != right.hash.clone().finalize()
        {
            return Err(invalid(
                "A joined stream differs from the reviewed ordered packet payloads or rebased clocks",
            ));
        }
        verify_codec(
            &plan.source.probe,
            source.index,
            observed,
            output.index,
            "Original joined stream format",
        )?;
        packets = packets
            .checked_add(left.packets)
            .ok_or_else(|| invalid("Joined packet count overflow"))?;
    }
    Ok(format!(
        "Verified {packets} ordered original packets, rebased timestamps, codec parameters and exposed side data across {} joined segments.",
        join.following.len() + 1
    ))
}

pub(crate) async fn pcm_frames(
    engine: &Engine,
    path: &Path,
    probe: &MediaProbe,
    index: u32,
    channels: u8,
    cancel: CancellationToken,
) -> Result<u32> {
    let observer: Observer = Arc::new(|_| Box::pin(async { Ok(()) }));
    let ledger = scan(
        engine,
        path,
        probe,
        cancel,
        &observer,
        nw_domain::execution::CleanupLimits::default().operation,
        None,
    )
    .await?;
    let frame_bytes = u64::from(channels) * 2;
    let bytes = ledger
        .streams
        .get(&index)
        .filter(|stream| stream.bytes > 0)
        .ok_or_else(|| invalid("Source PCM has no observed sample bytes"))?
        .bytes;
    if frame_bytes == 0 || bytes % frame_bytes != 0 {
        return Err(invalid(
            "Observed PCM bytes do not align with original sample frames",
        ));
    }
    u32::try_from(bytes / frame_bytes)
        .map_err(|_| invalid("PCM sample count exceeds the admitted range"))
}
