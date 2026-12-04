//! Lower the reviewed picture and audio spans to one fixed composition graph.
use super::*;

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
            let observed_probe = serde_json::to_vec(&original.probe)
                .map_err(|_| invalid("Cannot encode original probe"))?;
            if stream.content_sha256 != original.identity.sha256
                || stream.probe_sha256 != nw_domain::projects::hash(&observed_probe)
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
pub(super) fn mixed_filtergraph(plan: &MediaPlanV2, assets: &[&Asset]) -> Result<MixedFiltergraph> {
    plan.validate_hash()?;
    compose_filtergraph(
        &plan.payload.capture,
        &plan.payload.graph,
        &plan.payload.sources,
        assets,
    )
}

pub(super) fn compose_picture_chains(
    capture: &MixedCapture,
    video: &[nw_domain::media::VideoSpan],
    inputs: &Inputs<'_>,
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
                    let stage_clock = inputs.stage_clocks[input];
                    let start = stage_clock.picture_tick(stream, window.range.start)?;
                    let end = stage_clock.picture_tick(stream, window.range.end)?;
                    let clock_num = stream.time_base.numerator();
                    let clock_den = stream.time_base.denominator();
                    let speed_num = clip.rate.numerator();
                    let speed_den = clip.rate.denominator();
                    format!(
                        "[{input}:{index}]settb={clock_num}/{clock_den},trim=start_pts={start}:end_pts={end},setpts=(PTS-STARTPTS)*{speed_den}/{speed_num},fps={fps}:round=near,scale={width}:{height}:force_original_aspect_ratio=decrease:reset_sar=1,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,format=bgr0,format=bgra"
                    )
                }
            }
        } else {
            color(&[0, 0, 0])
        };
        if let Some(window) = &span.foreground {
            let clip = inputs.clip(window.occurrence_id.as_str())?;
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

pub(super) fn compose_filtergraph(
    capture: &MixedCapture,
    graph: &MixedGraph,
    sources: &[BoundSource],
    assets: &[&Asset],
) -> Result<MixedFiltergraph> {
    let inputs = Inputs::new(capture, sources, assets)?;
    let mut chains = compose_picture_chains(capture, &graph.video, &inputs)?;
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
