//! Lower the reviewed picture and audio spans to one fixed composition graph.
use super::*;
use std::collections::BTreeSet;

pub(super) struct Inputs<'a> {
    assets: BTreeMap<&'a str, (usize, &'a Asset)>,
    streams: BTreeMap<(&'a str, u32), (usize, &'a BoundSource)>,
    clips: BTreeMap<&'a str, &'a CapturedOccurrence>,
    stage_clocks: Vec<StageClock>,
}

impl<'a> Inputs<'a> {
    pub(super) fn new(
        capture: &'a MixedCapture,
        sources: &'a [BoundSource],
        assets: &'a [&'a Asset],
    ) -> Result<Self> {
        let indexed: BTreeMap<_, _> = assets
            .iter()
            .enumerate()
            .map(|(index, asset)| (asset.id.as_str(), (index, *asset)))
            .collect();
        let mut streams = BTreeMap::new();
        let mut next_stream = BTreeMap::new();
        for stream in sources {
            let (_, original) = indexed
                .get(stream.asset_id.as_str())
                .ok_or_else(|| invalid("Mixed asset is missing from the admitted inputs"))?;
            if stream.content_sha256 != original.identity.sha256
                || stream.probe_sha256 != source_probe_sha256(original)?
            {
                return Err(invalid(
                    "Mixed graph original hash differs from the reviewed source",
                ));
            }
            let ordinal = next_stream.entry(stream.asset_id.as_str()).or_insert(0);
            streams.insert(
                (stream.asset_id.as_str(), stream.stream_index),
                (*ordinal, stream),
            );
            *ordinal += 1;
        }
        let expected = streams
            .keys()
            .map(|(id, _)| *id)
            .collect::<std::collections::BTreeSet<_>>();
        if indexed.len() != assets.len() || !indexed.keys().copied().eq(expected) {
            return Err(invalid(
                "Admitted rendering inputs differ from the exact reviewed asset set",
            ));
        }
        let clips = capture
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .map(|clip| (clip.occurrence_id.as_str(), clip))
            .collect();
        let stage_clocks = assets
            .iter()
            .map(|asset| {
                StageClock::choose(sources.iter().filter(|stream| stream.asset_id == asset.id))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            assets: indexed,
            streams,
            clips,
            stage_clocks,
        })
    }

    fn clip(&self, id: &str) -> Result<&'a CapturedOccurrence> {
        self.clips
            .get(id)
            .copied()
            .ok_or_else(|| invalid("Mixed graph occurrence is missing"))
    }

    fn original(
        &self,
        clip: &CapturedOccurrence,
    ) -> Result<(usize, usize, &'a Asset, &'a BoundSource)> {
        let OccurrenceSource::Registered {
            asset_id,
            stream_index,
            ..
        } = &clip.source
        else {
            return Err(invalid(
                "Mixed graph window requires an admitted registered stream",
            ));
        };
        let (index, asset) = self
            .assets
            .get(asset_id.as_str())
            .copied()
            .ok_or_else(|| invalid("Mixed graph original asset is missing"))?;
        let (ordinal, stream) = self
            .streams
            .get(&(asset_id.as_str(), *stream_index))
            .copied()
            .ok_or_else(|| invalid("Mixed graph physical stream is missing"))?;
        Ok((index, ordinal, asset, stream))
    }
}

/// Produce only the application-owned filtergraph for a selected input order.
/// The execution phase freezes input handles, demuxers and component identity.
pub(super) fn mixed_filtergraph(
    plan: &MediaPlanV2,
    assets: &[&Asset],
    clocks: &PictureClocks,
) -> Result<MixedFiltergraph> {
    plan.validate_hash()?;
    compose_filtergraph(
        &plan.payload.capture,
        &plan.payload.graph,
        &plan.payload.sources,
        assets,
        clocks,
    )
}

#[derive(Default)]
pub(super) struct PictureClockRequests {
    pub(super) whole: BTreeMap<(usize, usize), bool>,
    pub(super) windows: BTreeMap<(usize, usize), Vec<(usize, PictureWindow)>>,
    pub(super) fallback_to_whole: BTreeSet<(usize, usize)>,
}

pub(super) fn picture_clock_requests(
    picture: (&MixedCapture, &[nw_domain::media::VideoSpan]),
    sources: &[BoundSource],
    assets: &[&Asset],
) -> Result<PictureClockRequests> {
    let (capture, video) = picture;
    let inputs = Inputs::new(capture, sources, assets)?;
    let mut requests = PictureClockRequests::default();
    for (span_index, span) in video.iter().enumerate() {
        let Some(window) = &span.window else { continue };
        let clip = inputs.clip(window.occurrence_id.as_str())?;
        let OccurrenceSource::Registered { source_clock, .. } = &clip.source else {
            continue;
        };
        let (input, ordinal, asset, stream) = inputs.original(clip)?;
        let stage_clock = inputs.stage_clocks[input];
        let needs_measurement = |at| match stage_clock.picture_tick(stream, at) {
            Ok(_) => Ok(false),
            Err(error) if error.code == "UNSUPPORTED_SOURCE_CLOCK" => {
                // Omitted capture clocks still bind the original stream. Keep
                // their existing refusal for offsets before its reviewed start.
                if source_clock.is_none()
                    && (at < Rational::ZERO
                        || stream.asset_origin.checked_add(at)? < stream.stream_start)
                {
                    return Err(error);
                }
                Ok(true)
            }
            Err(error) => Err(error),
        };
        let start_off_grid = needs_measurement(window.range.start)?;
        let end_off_grid = needs_measurement(window.range.end)?;
        // An integral media tick need not start a decoded picture. Only the
        // registered stream start can trim directly without measuring coverage.
        let starts_inside_stream =
            stream.asset_origin.checked_add(window.range.start)? != stream.stream_start;
        let required = start_off_grid
            || end_off_grid
            || starts_inside_stream
            || picture_speed_clock(stream.time_base, clip.rate).is_none();
        let key = (input, ordinal);
        let nominal = reported_rate(asset, stream, "r_frame_rate");
        let seek_conversion = nominal.is_some_and(|rate| {
            rate.checked_mul(clip.rate)
                .is_ok_and(|rate| rate != capture.settings.frame_rate)
        });
        let compact = small_original(asset);
        let whole = required || (source_clock.is_some() && seek_conversion && compact);
        let compact_clock_hint = compact
            && nominal
                .zip(reported_rate(asset, stream, "avg_frame_rate"))
                .is_some_and(|(nominal, average)| nominal != average);
        if required || compact_clock_hint || (!whole && seek_conversion && large_original(asset)) {
            let window = requested_samples(
                stream,
                window.range.start,
                clip.rate,
                capture.settings.frame_rate,
                &span.frame_count,
            )?;
            // Rate hints select a bounded observation. Only the measured
            // source and held carrier determine the selected intervals.
            if window.last.checked_sub(window.first)? <= Rational::new(12, 1)? {
                requests
                    .windows
                    .entry(key)
                    .or_default()
                    .push((span_index, window));
                if required {
                    requests.fallback_to_whole.insert(key);
                }
                continue;
            }
        }
        if whole {
            requests
                .whole
                .entry(key)
                .and_modify(|existing| *existing |= required)
                .or_insert(required);
        }
    }
    for (key, required) in &requests.whole {
        if *required || !requests.fallback_to_whole.contains(key) {
            requests.windows.remove(key);
            requests.fallback_to_whole.remove(key);
        }
    }
    Ok(requests)
}

fn picture_speed_clock(time_base: Rational, speed: Rational) -> Option<Rational> {
    let tick = time_base
        .checked_mul(Rational::new(1, speed.numerator()).ok()?)
        .ok()?;
    i32::try_from(tick.numerator()).ok()?;
    i32::try_from(tick.denominator()).ok()?;
    Some(tick)
}

fn reported_rate(asset: &Asset, stream: &BoundSource, field: &str) -> Option<Rational> {
    asset
        .probe
        .stream_details
        .get(&stream.stream_index)
        .and_then(|details| details[field].as_str())
        .and_then(|rate| rate.split_once('/'))
        .and_then(|(num, den)| Rational::new(num.parse().ok()?, den.parse().ok()?).ok())
        .filter(|rate| *rate > Rational::ZERO)
}

fn large_original(asset: &Asset) -> bool {
    asset
        .identity
        .bytes
        .parse::<u64>()
        .is_ok_and(|bytes| bytes > 8 * 1024 * 1024)
}

fn small_original(asset: &Asset) -> bool {
    asset
        .identity
        .bytes
        .parse::<u64>()
        .is_ok_and(|bytes| bytes <= 8 * 1024 * 1024)
        && asset
            .probe
            .container_duration
            .is_some_and(|duration| Rational::new(12, 1).is_ok_and(|limit| duration <= limit))
}

pub(super) fn requested_samples(
    stream: &BoundSource,
    start: Rational,
    speed: Rational,
    rate: Rational,
    count: &str,
) -> Result<PictureWindow> {
    let step = speed.checked_mul(Rational::new(rate.denominator(), rate.numerator())?)?;
    let first = stream.asset_origin.checked_add(start)?;
    let frames = nw_domain::media_execution::exact(count)?;
    let last_frame = frames
        .checked_sub(1)
        .ok_or_else(|| invalid("Mixed picture span contains no output frame"))?;
    let last = sample(first, step, last_frame)?;
    let frames = i64::try_from(frames).map_err(|_| invalid("Picture sample count overflow"))?;
    Ok(PictureWindow {
        first,
        last,
        step,
        frames,
    })
}

pub(super) fn compose_picture_chains(
    capture: &MixedCapture,
    video: &[nw_domain::media::VideoSpan],
    inputs: &Inputs<'_>,
    clocks: &PictureClocks,
) -> Result<Vec<String>> {
    let (width, height) = (capture.settings.width, capture.settings.height);
    let rate = capture.settings.frame_rate;
    let fps = format!("{}/{}", rate.numerator(), rate.denominator());
    let clock = format!("{}/{}", rate.denominator(), rate.numerator());
    let mut chains = Vec::new();
    let mut video_labels = String::new();
    for (ordinal, span) in video.iter().enumerate() {
        let count = &span.frame_count;
        let label = format!("[v{ordinal}]");
        let foreground = span
            .foreground
            .as_ref()
            .map(|window| {
                let clip = inputs.clip(window.occurrence_id.as_str())?;
                Ok::<_, DomainError>((clip, window))
            })
            .transpose()?;
        if let Some((clip, window)) = foreground
            && clip.uses_generated_alpha_effect()
        {
            let background = match &span.window {
                Some(base) => inputs
                    .clip(base.occurrence_id.as_str())?
                    .solid_rgb()
                    .ok_or_else(|| invalid("Missing the opaque generated background"))?,
                None => [0, 0, 0],
            };
            chains.extend(picture_effects::generated_alpha::picture_chains(
                clip,
                window.range.start,
                background,
                rate,
                nw_domain::media_execution::exact(count)?,
                (width, height),
                ordinal,
            )?);
            video_labels.push_str(&label);
            continue;
        }
        let color = |rgb: &[u8; 3]| {
            format!(
                "color=c=0x{:02x}{:02x}{:02x}:s={width}x{height}:r={fps},format=bgra",
                rgb[0], rgb[1], rgb[2]
            )
        };
        let mut effects = String::new();
        let source = if let Some(window) = &span.window {
            let clip = inputs.clip(window.occurrence_id.as_str())?;
            if !clip.picture_effects.is_empty() {
                let source_step = clip
                    .rate
                    .checked_mul(Rational::new(rate.denominator(), rate.numerator())?)?;
                effects = picture_effects::filters(
                    &clip.picture_effects,
                    clip.editor_source_time(window.range.start)?,
                    source_step,
                    nw_domain::media_execution::exact(count)?,
                    (capture.settings.width, capture.settings.height),
                )?;
            }
            match &clip.source {
                OccurrenceSource::SolidColor { rgb } => color(rgb),
                OccurrenceSource::Registered { .. } => {
                    let (input, index, _, stream) = inputs.original(clip)?;
                    let speed_clock = picture_speed_clock(stream.time_base, clip.rate);
                    let exact = || {
                        let stage_clock = inputs.stage_clocks[input];
                        let start = stage_clock.picture_tick(stream, window.range.start)?;
                        let end = stage_clock.picture_tick(stream, window.range.end)?;
                        let clock_num = stream.time_base.numerator();
                        let clock_den = stream.time_base.denominator();
                        let speed_num = clip.rate.numerator();
                        let speed_den = clip.rate.denominator();
                        let retime = if speed_num == 1 {
                            format!("setpts=(PTS-STARTPTS)*{speed_den}/{speed_num}")
                        } else {
                            let tick = speed_clock.ok_or_else(|| {
                                DomainError::new(
                                    "UNSUPPORTED_SOURCE_CLOCK",
                                    "Playback speed requires a measured source picture clock",
                                )
                            })?;
                            // Normalize after the original trim, then give every scaled source
                            // timestamp an integral tick before the FPS filter samples it.
                            format!(
                                "setpts=PTS-STARTPTS,settb={}/{},setpts=PTS/{speed_num}*{speed_den}",
                                tick.numerator(),
                                tick.denominator(),
                            )
                        };
                        Ok::<_, DomainError>(format!(
                            "settb={clock_num}/{clock_den},trim=start_pts={start}:end_pts={end},{retime},fps={fps}:round=near"
                        ))
                    };
                    let samples =
                        || requested_samples(stream, window.range.start, clip.rate, rate, count);
                    let selection = if let Some(cadence) = clocks.windows.get(&ordinal) {
                        let samples = samples()?;
                        let phase = match &cadence.timing {
                            WindowTiming::Constant { first, period } => sequence_phase(
                                *first,
                                samples.first,
                                *period,
                                samples.step,
                                cadence.frames,
                            )?,
                            WindowTiming::Variable { activations } => {
                                activation_expression(activations)?
                            }
                        };
                        format!(
                            "settb={}/{},trim=start_pts={},trim=end_frame={},settb={clock},setpts='{phase}',fps={fps}:start_time=0:round=up",
                            cadence.staged_base.numerator(),
                            cadence.staged_base.denominator(),
                            cadence.staged_tick,
                            cadence.frames,
                        )
                    } else if let Some(cadence) = clocks.whole.get(&(input, index)) {
                        let samples = samples()?;
                        let step = samples.step;
                        let (first, first_pts) = cadence.covering(samples.first)?;
                        let (last, _) = cadence.covering(samples.last)?;
                        if first_pts == samples.first
                            && cadence.period == step
                            && speed_clock.is_some()
                        {
                            exact()?
                        } else {
                            let end = (last + 2).min(cadence.frames);
                            let phase = sequence_phase(
                                first_pts,
                                samples.first,
                                cadence.period,
                                step,
                                end - first,
                            )?;
                            format!(
                                "trim=start_frame={first}:end_frame={end},settb={clock},setpts={phase},fps={fps}:start_time=0:round=up"
                            )
                        }
                    } else {
                        exact()?
                    };
                    format!(
                        "[{input}:{index}]{selection},scale={width}:{height}:force_original_aspect_ratio=decrease:reset_sar=1,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,format=bgr0,format=bgra"
                    )
                }
            }
        } else {
            color(&[0, 0, 0])
        };
        if let Some((clip, _)) = foreground {
            let rgb = clip
                .solid_rgb()
                .ok_or_else(|| invalid("Missing straight-alpha color"))?;
            let alpha = clip
                .straight_alpha
                .ok_or_else(|| invalid("Missing straight-alpha coverage"))?;
            picture_effects::straight_source_over(&mut effects, rgb, alpha);
        }
        chains.push(format!(
            "{source},trim=end_frame={count},settb={clock},setpts=N{effects}{label}"
        ));
        video_labels.push_str(&label);
    }
    chains.push(format!(
        "{video_labels}concat=n={}:v=1:a=0,settb={clock},setpts=N[outv]",
        video.len()
    ));

    Ok(chains)
}

fn sample(origin: Rational, step: Rational, frame: u64) -> Result<Rational> {
    let frame = i64::try_from(frame).map_err(|_| invalid("Picture sample count overflow"))?;
    origin.checked_add(step.checked_mul(Rational::new(frame, 1)?)?)
}

fn sequence_phase(
    source: Rational,
    request: Rational,
    period: Rational,
    step: Rational,
    frames: i64,
) -> Result<String> {
    let rate = Rational::new(step.denominator(), step.numerator())?;
    let initial = source.checked_sub(request)?.checked_mul(rate)?;
    let pitch = period.checked_mul(rate)?;
    let first_den = i128::from(initial.denominator());
    let next_den = i128::from(pitch.denominator());
    let (mut common, mut other) = (first_den, next_den);
    while other != 0 {
        (common, other) = (other, common % other);
    }
    let denominator = (first_den / common) * next_den;
    let offset = i128::from(initial.numerator()) * (denominator / first_den);
    let stride = i128::from(pitch.numerator()) * (denominator / next_den);
    let limit = 1_i128 << 48;
    if denominator >= limit
        || offset.abs() >= limit
        || stride >= limit
        || offset.abs() + i128::from(frames) * stride + denominator >= limit
    {
        return Err(DomainError::new(
            "UNSUPPORTED_SOURCE_CLOCK",
            "Requested picture phase exceeds exact filter arithmetic",
        ));
    }
    Ok(format!(
        "floor(({offset}+N*{stride}+{})/{denominator})",
        denominator - 1
    ))
}

pub(super) fn compose_filtergraph(
    capture: &MixedCapture,
    graph: &MixedGraph,
    sources: &[BoundSource],
    assets: &[&Asset],
    clocks: &PictureClocks,
) -> Result<MixedFiltergraph> {
    let inputs = Inputs::new(capture, sources, assets)?;
    let mut chains = compose_picture_chains(capture, &graph.video, &inputs, clocks)?;
    let (audio, audio_extents) = compose_audio_chains(
        capture,
        graph,
        &inputs,
        "aformat=sample_fmts=s16,asetpts=N/SR/TB[outa]",
    )?;
    chains.extend(audio);
    let script = chains.join(";\n");
    if script.len() > nw_domain::media::MAX_PLAN_BYTES {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Mixed filtergraph exceeds the reviewed media budget",
        ));
    }
    Ok(MixedFiltergraph {
        script,
        audio_extents,
    })
}

pub(super) fn compose_audio_chains(
    capture: &MixedCapture,
    graph: &MixedGraph,
    inputs: &Inputs<'_>,
    output: &str,
) -> Result<(Vec<String>, Vec<AudioExtent>)> {
    let sample_rate = capture.settings.sample_rate;
    let layout = capture.settings.audio_layout.name();
    let output_samples = &graph.output_samples;
    let mut chains = Vec::new();
    chains.push(format!("anullsrc=r={sample_rate}:cl={layout},atrim=end_sample={output_samples},asetpts=N/SR/TB[abase]"));
    let mut audio_labels = String::from("[abase]");
    let mut extents = BTreeMap::<_, AudioExtent>::new();
    let unit_speed = Rational::new(1, 1)?;
    for (ordinal, span) in graph.audio.iter().enumerate() {
        let clip = inputs.clip(span.window.occurrence_id.as_str())?;
        if clip.rate != unit_speed {
            return Err(invalid(
                "This PCM composition profile requires unit audio playback rate",
            ));
        }
        let (input, index, asset, stream) = inputs.original(clip)?;
        let details = asset
            .probe
            .stream_details
            .get(&stream.stream_index)
            .ok_or_else(|| invalid("Registered audio stream details are missing"))?;
        let source_rate = details["sample_rate"]
            .as_str()
            .and_then(|rate| rate.parse::<u32>().ok())
            .ok_or_else(|| invalid("Registered audio sample rate is absent"))?;
        let channels = match capture.settings.audio_layout {
            AudioLayout::Mono => 1,
            AudioLayout::Stereo => 2,
        };
        if details["channels"].as_u64() != Some(channels)
            || details["channel_layout"]
                .as_str()
                .is_some_and(|value| value != layout && value != "unknown")
        {
            return Err(invalid(
                "Reviewed output layout requires a separately specified channel mapping",
            ));
        }
        let start = stream.original_audio_sample(span.window.range.start, source_rate)?;
        let end = stream.original_audio_sample(span.window.range.end, source_rate)?;
        let extent = extents.entry((input, index)).or_insert(AudioExtent {
            input,
            index,
            channels,
            samples: end,
            sample_rate: source_rate,
            stream_start: stream.stream_start,
        });
        extent.samples = extent.samples.max(end);
        let delay = &span.start_sample;
        let count = &span.sample_count;
        let label = format!("[a{ordinal}]");
        let gain = span.gain_centidb;
        let mut volume = String::new();
        if gain != 0 {
            let magnitude = gain.unsigned_abs();
            let sign = if gain < 0 { "-" } else { "" };
            volume = format!(
                "volume={sign}{}.{:02}dB:precision=float,",
                magnitude / 100,
                magnitude % 100
            );
        }
        chains.push(format!("[{input}:{index}]atrim=start_sample={start}:end_sample={end},asetpts=N/SR/TB,aresample={sample_rate},aformat=sample_fmts=s16:channel_layouts={layout},atrim=end_sample={count},{volume}adelay={delay}S:all=1{label}"));
        audio_labels.push_str(&label);
    }
    chains.push(format!("{audio_labels}amix=inputs={}:normalize=0:dropout_transition=0:duration=longest,atrim=end_sample={output_samples},{output}", graph.audio.len() + 1));
    Ok((chains, extents.into_values().collect()))
}
