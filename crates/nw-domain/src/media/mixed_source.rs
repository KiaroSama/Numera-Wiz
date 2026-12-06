//! Authoritative registered probe bindings and original presentation clocks.
use super::*;
use crate::{
    mux::StreamKind,
    projects::source_clock::{Axis, RegisteredClock},
    records::Asset,
};
use projects::TrackKind;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundSource {
    pub asset_id: String,
    pub asset_row_sha256: String,
    pub content_sha256: String,
    pub probe_sha256: String,
    pub stream_index: u32,
    pub media_kind: TrackKind,
    pub codec: String,
    pub time_base: Rational,
    pub asset_origin: Rational,
    pub stream_start: Rational,
}

impl BoundSource {
    pub fn original_tick(&self, relative: Rational) -> Result<i64> {
        if self.time_base <= Rational::ZERO || relative < Rational::ZERO {
            return Err(incompatible(
                "Original time requires a nonnegative offset and positive time base",
            ));
        }
        let original = self.asset_origin.checked_add(relative)?;
        let tick = original.checked_mul(Rational::new(
            self.time_base.denominator(),
            self.time_base.numerator(),
        )?)?;
        if original < self.stream_start || tick.denominator() != 1 {
            return Err(incompatible(
                "Requested offset is outside the original stream or its time grid",
            ));
        }
        Ok(tick.numerator())
    }

    pub fn original_audio_sample(&self, relative: Rational, sample_rate: u32) -> Result<u64> {
        if self.media_kind != TrackKind::Audio
            || !(8000..=384000).contains(&sample_rate)
            || relative < Rational::ZERO
        {
            return Err(incompatible(
                "Original audio requires a physical stream and admitted sample grid",
            ));
        }
        let time = self
            .asset_origin
            .checked_add(relative)?
            .checked_sub(self.stream_start)?;
        projects::grid_tick(time, Rational::new(i64::from(sample_rate), 1)?)
    }
}

fn incompatible(message: &str) -> DomainError {
    DomainError::new("UNSUPPORTED_SOURCE_CLOCK", message)
}

fn clock(asset: &Asset, index: u32, row: &serde_json::Value) -> Result<(Rational, Rational)> {
    let base = row["time_base"]
        .as_str()
        .and_then(|value| value.split_once('/'))
        .ok_or_else(|| incompatible("A registered stream has no exact time base"))?;
    let (num, den) = (base.0.parse::<i32>(), base.1.parse::<i32>());
    let (Ok(num), Ok(den)) = (num, den) else {
        return Err(incompatible(
            "A registered stream has a malformed time base",
        ));
    };
    if num <= 0 || den <= 0 {
        return Err(incompatible(
            "A registered stream time base must be positive",
        ));
    }
    let time_base = Rational::new(i64::from(num), i64::from(den))?;
    let start = match row.get("start_pts") {
        Some(value) => value.as_i64().or_else(|| value.as_str()?.parse().ok()),
        None if wave_pcm_sample_clock(asset, index, row, time_base) => Some(0),
        None => None,
    }
    .ok_or_else(|| incompatible("A registered stream has no exact original start tick"))?;
    Ok((time_base, time_base.checked_mul(Rational::new(start, 1)?)?))
}

fn wave_pcm_sample_clock(
    asset: &Asset,
    index: u32,
    row: &serde_json::Value,
    time_base: Rational,
) -> bool {
    let [stream] = asset.probe.streams.as_slice() else {
        return false;
    };
    // Native admission restricts the held WAVE demuxer to RIFF and RF64. For
    // signed 16-bit PCM it timestamps data from sample zero, even when ffprobe
    // omits the stream start. Broadcast WAVE time_reference is metadata.
    asset.source_object.is_some()
        && asset.probe.format == "wav"
        && index == 0
        && stream.index == index
        && stream.kind == StreamKind::Audio
        && stream.codec == "pcm_s16le"
        && row["index"].as_u64() == Some(u64::from(index))
        && row["codec_type"] == "audio"
        && row["codec_name"] == "pcm_s16le"
        && row["codec_tag"] == "0x0001"
        && row["sample_fmt"] == "s16"
        && row["bits_per_sample"].as_u64() == Some(16)
        && time_base.numerator() == 1
        && row["sample_rate"]
            .as_str()
            .and_then(|rate| rate.parse().ok())
            == Some(time_base.denominator())
        && declared_duration_ticks(asset, index).is_some()
}

fn asset_clock(asset: &Asset, selected_index: u32) -> Result<(Rational, Rational, Rational)> {
    let timing = |index| {
        let row =
            asset.probe.stream_details.get(&index).ok_or_else(|| {
                incompatible("A registered stream has no exact clock observation")
            })?;
        clock(asset, index, row)
    };
    let (time_base, stream_start) = timing(selected_index)?;
    let mut asset_origin = stream_start;
    for stream in &asset.probe.streams {
        if stream.index != selected_index
            && matches!(stream.kind, StreamKind::Audio | StreamKind::Video)
            && !stream.attached_picture()
        {
            asset_origin = asset_origin.min(timing(stream.index)?.1);
        }
    }
    Ok((time_base, stream_start, asset_origin))
}

/// Translate an independently observed original timestamp onto the existing clip source clock.
pub fn asset_relative_source_time(
    asset: &Asset,
    stream_index: u32,
    original: Rational,
) -> Result<Rational> {
    let (_, stream_start, asset_origin) = asset_clock(asset, stream_index)?;
    if original < stream_start {
        return Err(incompatible(
            "The observed point precedes the selected stream",
        ));
    }
    original.checked_sub(asset_origin)
}

/// Record the exact physical clock covered by the bound probe.
pub fn registered_source_clock(
    asset: &Asset,
    stream_index: u32,
    axis: Axis,
) -> Result<RegisteredClock> {
    let (time_base, stream_start, asset_origin) = asset_clock(asset, stream_index)?;
    let stream_end = declared_duration_ticks(asset, stream_index)
        .map(|ticks| stream_start.checked_add(time_base.checked_mul(Rational::new(ticks, 1)?)?))
        .transpose()?;
    let clock = RegisteredClock {
        version: 1,
        axis,
        time_base,
        asset_origin,
        stream_start,
        stream_end,
    };
    clock.validate()?;
    Ok(clock)
}

fn declared_duration_ticks(asset: &Asset, stream_index: u32) -> Option<i64> {
    let duration = &asset.probe.stream_details.get(&stream_index)?["duration_ts"];
    duration
        .as_i64()
        .or_else(|| duration.as_str()?.parse().ok())
        .filter(|duration| *duration > 0)
}

/// Return the probe-declared interval on the same asset clock used by timeline renders.
pub fn declared_relative_stream_window(
    asset: &Asset,
    stream_index: u32,
) -> Result<Option<TimeRange>> {
    let Some(ticks) = declared_duration_ticks(asset, stream_index) else {
        return Ok(None);
    };
    let (time_base, stream_start, asset_origin) = asset_clock(asset, stream_index)?;
    let start = stream_start.checked_sub(asset_origin)?;
    let end = start.checked_add(time_base.checked_mul(Rational::new(ticks, 1)?)?)?;
    Ok(Some(TimeRange { start, end }))
}

pub fn bind_mixed_source(
    occurrence: &CapturedOccurrence,
    asset: &Asset,
    asset_row_sha256: String,
) -> Result<BoundSource> {
    let OccurrenceSource::Registered {
        asset_id,
        content_sha256,
        probe_sha256,
        stream_index,
        media_kind,
        source_clock,
    } = &occurrence.source
    else {
        return Err(invalid(
            "A registered occurrence is required for an asset binding",
        ));
    };
    hash_text(&asset_row_sha256)?;
    if asset.id != *asset_id
        || asset.identity.sha256 != *content_sha256
        || projects::hash(&encode(&asset.probe)?) != *probe_sha256
    {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Registered asset or probe differs from the captured binding",
        ));
    }
    let requested = match media_kind {
        TrackKind::Video => StreamKind::Video,
        TrackKind::Audio => StreamKind::Audio,
    };
    let selected = asset
        .probe
        .streams
        .iter()
        .find(|stream| {
            stream.index == *stream_index && stream.kind == requested && !stream.attached_picture()
        })
        .ok_or_else(|| {
            DomainError::new(
                "UNRESOLVED_SOURCE_INDEX",
                "Captured physical stream differs from the registered probe",
            )
        })?;
    let (time_base, stream_start, asset_origin) = asset_clock(asset, selected.index)?;
    if let Some(clock) = source_clock
        && registered_source_clock(asset, selected.index, clock.axis)? != *clock
    {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Registered presentation clock differs from the captured source",
        ));
    }
    Ok(BoundSource {
        asset_id: asset_id.clone(),
        asset_row_sha256,
        content_sha256: content_sha256.clone(),
        probe_sha256: probe_sha256.clone(),
        stream_index: *stream_index,
        media_kind: *media_kind,
        codec: selected.codec.clone(),
        time_base,
        asset_origin,
        stream_start,
    })
}
