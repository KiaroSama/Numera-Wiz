//! Configure audio selection from the held original source.
use super::{Engine, blocking, identities};
use crate::{admission, preservation};
use nw_domain::{
    DomainError, Result,
    audio_analysis::{AudioTrackReport, MAX_TRACKS},
    config_import::audio_policy::{self, ConfiguredAudioMode},
    mux::{Stream, StreamKind},
    records::{Asset, FileIdentity},
    time::Rational,
};
use nw_platform::files::SourceStamp;
use std::collections::BTreeMap;
use tokio_util::sync::CancellationToken;

impl Engine {
    pub async fn configured_audio_ordinals(
        &self,
        asset: &Asset,
        source: SourceStamp,
        mode: ConfiguredAudioMode,
        cancel: CancellationToken,
    ) -> Result<(Vec<u32>, SourceStamp)> {
        let mut audio: Vec<_> = asset
            .probe
            .streams
            .iter()
            .filter(|stream| stream.kind == StreamKind::Audio)
            .collect();
        audio.sort_unstable_by_key(|stream| stream.index);
        if audio.len() > MAX_TRACKS {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Configured audio compares at most 16 original tracks",
            ));
        }

        if audio.len() < 2 {
            return Ok((
                audio_policy::keep_original_ordinals(audio.len(), Vec::new())?,
                source,
            ));
        }
        let remove_sparse = mode != ConfiguredAudioMode::Duplicates;
        let indices: Vec<_> = audio.iter().map(|stream| stream.index).collect();
        let admission::RegisteredInput {
            input,
            source,
            expected,
            length,
        } = admission::registered_stream(
            asset,
            source,
            indices[0],
            StreamKind::Audio,
            cancel.clone(),
        )
        .await?;
        identities(self, cancel.clone()).await?;
        source.revalidate()?;
        let packets = preservation::audio_packet_facts(
            self,
            input,
            &asset.probe,
            &indices,
            remove_sparse,
            cancel.clone(),
        )
        .await?;
        let sizes: Vec<_> = indices
            .iter()
            .map(|index| packets.get(index).map_or(-1, |entry| entry.bytes))
            .collect();
        let durations: Vec<_> = indices
            .iter()
            .map(|index| duration(asset, *index))
            .collect();
        let eligible: Vec<_> = if mode == ConfiguredAudioMode::Sparse {
            Vec::new()
        } else {
            audio_policy::nonsparse_positions(sizes.clone(), &durations)?
                .into_iter()
                .map(|position| indices[position])
                .filter(|index| {
                    packets
                        .get(index)
                        .is_some_and(|fact| fact.fingerprint.is_some())
                })
                .collect()
        };
        let (pairs, source) = if eligible.len() > 1 {
            let (report, source) = self
                .compare_captured_audio_tracks(asset, source, &eligible, cancel)
                .await?;
            (
                confirmed_pairs(asset, &audio, &eligible, &packets, report)?,
                source,
            )
        } else {
            (
                Vec::new(),
                revalidate_packet_source(self, source, expected, length, cancel).await?,
            )
        };
        let ordinals = if remove_sparse {
            let packet_durations: Vec<_> = indices
                .iter()
                .map(|index| {
                    packets
                        .get(index)
                        .and_then(|fact| fact.duration)
                        .map_or(-1.0, duration_as_seconds)
                })
                .collect();
            let confirmed = (mode == ConfiguredAudioMode::DuplicatesAndSparse).then_some(pairs);
            audio_policy::keep_sparse_survivors(sizes, &durations, &packet_durations, confirmed)?
        } else {
            audio_policy::keep_original_ordinals(audio.len(), pairs)?
        };
        Ok((ordinals, source))
    }
}

async fn revalidate_packet_source(
    engine: &Engine,
    source: SourceStamp,
    expected: FileIdentity,
    length: u64,
    cancel: CancellationToken,
) -> Result<SourceStamp> {
    identities(engine, cancel.clone()).await?;
    blocking(move || {
        if source.identity_with_limit(&cancel, length)? != expected {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered bytes changed during audio scan",
            ));
        }
        Ok(source)
    })
    .await
}

fn duration_as_seconds(time: Rational) -> f64 {
    time.numerator() as f64 / time.denominator() as f64
}

fn duration(asset: &Asset, index: u32) -> f64 {
    asset
        .probe
        .stream_details
        .get(&index)
        .and_then(|details| details["duration"].as_str())
        .and_then(|duration| duration.parse::<f64>().ok())
        .filter(|duration| duration.is_finite() && *duration > 0.0)
        .or_else(|| asset.probe.container_duration.map(duration_as_seconds))
        .filter(|duration| duration.is_finite() && *duration > 0.0)
        .unwrap_or(-1.0)
}

fn confirmed_pairs(
    asset: &Asset,
    audio: &[&Stream],
    eligible: &[u32],
    packets: &BTreeMap<u32, preservation::AudioPacketFact>,
    report: AudioTrackReport,
) -> Result<Vec<i64>> {
    let unavailable = || {
        DomainError::new(
            "MEASUREMENT_UNAVAILABLE",
            "Configured duplicate evidence differs from the captured audio inventory",
        )
    };
    if report.asset_id != asset.id
        || report.source_sha256 != asset.identity.sha256
        || report
            .tracks
            .iter()
            .map(|track| track.stream_index)
            .ne(eligible.iter().copied())
    {
        return Err(unavailable());
    }
    let positions: BTreeMap<_, _> = audio
        .iter()
        .enumerate()
        .map(|(position, stream)| (stream.index, position))
        .collect();
    let mut pairs = Vec::new();
    for group in &report.duplicate_groups {
        for (start, left) in group.iter().enumerate() {
            for right in &group[start + 1..] {
                if !eligible.contains(left) || !eligible.contains(right) || left == right {
                    return Err(unavailable());
                }
                let a = *positions.get(left).ok_or_else(unavailable)?;
                let b = *positions.get(right).ok_or_else(unavailable)?;
                let original = |index| {
                    asset
                        .probe
                        .stream_details
                        .get(index)
                        .and_then(|details| details.get("extradata_hash"))
                };
                if audio[a].codec == audio[b].codec
                    && audio[a].tags == audio[b].tags
                    && audio[a].dispositions == audio[b].dispositions
                    && original(left) == original(right)
                    && let Some(first) = packets.get(left).and_then(|fact| fact.fingerprint)
                    && packets.get(right).and_then(|fact| fact.fingerprint) == Some(first)
                {
                    pairs.extend([a as i64, b as i64]);
                }
            }
        }
    }
    Ok(pairs)
}
