//! Individually measured loudness and source-preserving publication checks.
use super::{Engine, Result, blocking, lower_remux, plan_digest};
use nw_domain::{
    DomainError,
    audio_normalization::{Track, TrackRequest, validate_requests},
    mux::{self, CleanAction, CleanIntent, StreamKind},
    records::{Asset, FileIdentity, MediaProbe, Plan},
};
use nw_platform::files;
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

use crate::{
    matroska_encoder::MAX_ENCODER_TAG_BYTES,
    muxing::{apply_matroska_encoder, expected_container_tags},
    output_profile::OutputProfile,
};

pub(super) const SCOPE: &str = "Selected PCM tracks receive independently measured linear two-pass loudness, verified output loudness and peak, sample counts and original starts. Other retained streams keep exact packets, timing, codec parameters and tags.";

fn unavailable(message: &str) -> DomainError {
    DomainError::new("NORMALIZATION_UNQUALIFIED", message)
}

fn rate(probe: &MediaProbe, index: u32) -> Result<u32> {
    let same_pcm = probe.streams.iter().any(|stream| {
        stream.index == index && stream.kind == StreamKind::Audio && stream.codec == "pcm_s16le"
    });
    if !same_pcm {
        return Err(unavailable(
            "The linear normalization profile requires an original PCM s16le audio stream",
        ));
    }
    let fields = probe
        .stream_details
        .get(&index)
        .ok_or_else(|| unavailable("Missing source audio format"))?;
    let rate = fields["sample_rate"]
        .as_str()
        .and_then(|rate| rate.parse::<u32>().ok());
    let channels = fields["channels"].as_u64();
    if channels != Some(1) && channels != Some(2) {
        return Err(unavailable(
            "This PCM normalization profile admits mono and stereo",
        ));
    }
    rate.filter(|rate| matches!(rate, 44100 | 48000))
        .ok_or_else(|| unavailable("PCM normalization requires 44.1 or 48 kHz"))
}

impl Engine {
    pub async fn inspect_normalization(
        &self,
        input: &Asset,
        requests: &[TrackRequest],
        cancel: CancellationToken,
    ) -> Result<(Vec<Track>, files::SourceStamp)> {
        if crate::admission::frozen_demuxer(&input.probe.format)? != "matroska" {
            return Err(unavailable(
                "PCM normalization requires a registered Matroska source",
            ));
        }
        validate_requests(requests)?;
        for request in requests {
            rate(&input.probe, request.stream_index)?;
        }
        let path = Path::new(&input.identity.path);
        let stamp = files::SourceStamp::capture_resolved(path)?;
        let mut tracks = Vec::with_capacity(requests.len());
        for request in requests {
            stamp.revalidate()?;
            let held = files::SourceStamp::capture_open_resolved(path, stamp.try_clone_file()?)?;
            tracks.push(
                self.measure_normalization_track(input, held, *request, cancel.clone())
                    .await?,
            );
        }
        stamp.revalidate()?;
        Ok((tracks, stamp))
    }

    pub fn normalization_plan_at(
        &self,
        input: Asset,
        output: &Path,
        tracks: Vec<Track>,
        creator: &str,
        now: u64,
    ) -> Result<Plan> {
        let mut plan =
            self.review_stream_copy(input, output, Default::default(), creator, now, |streams| {
                let mut resolution = mux::resolve(streams, &CleanIntent::preserving_all())?;
                resolution.action = CleanAction::Remux;
                resolution.reasons.push(
                    "Apply independently measured linear two-pass loudness to the selected audio"
                        .into(),
                );
                Ok(resolution)
            })?;
        plan.audio_normalization = tracks;
        plan.verification_scope = SCOPE.into();
        plan.argv_template = invocation(&plan, OutputProfile::Matroska)?;
        plan.hash = plan_digest(&plan)?;
        self.validate_plan(&plan)?;
        Ok(plan)
    }

    pub(super) async fn verify_legacy_normalization_writer(
        &self,
        plan: &Plan,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if plan.audio_normalization.is_empty()
            || plan.argv_template != normalization_arguments(plan, OutputProfile::Matroska, false)?
        {
            return Ok(());
        }

        let ticket = self.process_budget.acquire(cancel).await?;
        let result = nw_platform::process::run_with_output_limits(
            Path::new(&self.ffmpeg.path),
            &["-version".into()],
            Duration::from_secs(5),
            16 * 1024,
            4096,
            cancel.clone(),
        )
        .await;
        let result = ticket.finish(result)?;
        let banner = std::str::from_utf8(&result.stdout).map_err(|_| legacy_review_required())?;
        let format = format!("Lavf{}", writer_version(banner, "libavformat")?);
        let codec = format!("Lavc{} pcm_s16le", writer_version(banner, "libavcodec")?);
        let tags = expected_container_tags(&plan.source, &plan.resolution);
        if tags
            .get("encoder")
            .is_some_and(|encoder| encoder != &format)
        {
            return Err(legacy_review_required());
        }
        for track in &plan.audio_normalization {
            let position = output_position(plan, track.request.stream_index)?;
            if plan.resolution.streams[position].tags.get("encoder") != Some(&codec) {
                return Err(legacy_review_required());
            }
        }
        Ok(())
    }

    pub(super) async fn verify_normalization(
        &self,
        plan: &Plan,
        observed: &MediaProbe,
        identity: &FileIdentity,
        cancel: CancellationToken,
    ) -> Result<Vec<String>> {
        let path = Path::new(&identity.path);
        let source = files::SourceStamp::capture_resolved(path)?;
        let asset = Asset {
            source_object: Some(source.object_identity()?),
            display_name: String::new(),
            id: plan.source.id.clone(),
            creator: plan.creator.clone(),
            identity: identity.clone(),
            probe: observed.clone(),
        };
        let mut results = Vec::with_capacity(plan.audio_normalization.len());
        for track in &plan.audio_normalization {
            let position = output_position(plan, track.request.stream_index)?;
            let index = observed.streams[position].index;
            let held = files::SourceStamp::capture_open_resolved(path, source.try_clone_file()?)?;
            let fresh = self
                .measure_loudness(&asset, held, index, cancel.clone())
                .await?;
            let target = track.request.settings;
            let accepted = fresh
                .integrated_centi_lufs
                .is_some_and(|actual| actual.abs_diff(target.integrated_centi_lufs) <= 40)
                && fresh
                    .true_peak_centi_dbtp
                    .is_some_and(|actual| actual <= target.true_peak_centi_dbtp)
                && fresh.range_centi_lu <= target.range_centi_lu;
            if !accepted {
                return Err(DomainError::new(
                    "VERIFICATION_FAILED",
                    "Independent output loudness did not meet the reviewed target and peak limit",
                ));
            }
            results.push(format!(
                "Output audio {index} measured {} centi-LUFS and {} centi-dBTP",
                fresh.integrated_centi_lufs.expect("verified loudness"),
                fresh.true_peak_centi_dbtp.expect("verified peak")
            ));
        }
        blocking(move || source.revalidate()).await?;
        Ok(results)
    }
}

fn legacy_review_required() -> DomainError {
    DomainError::new(
        "INVALID_PLAN",
        "Review a fresh PCM normalization plan to preserve the frozen encoder tags",
    )
}

fn writer_version(banner: &str, library: &str) -> Result<String> {
    let mut matches = banner.lines().filter_map(|line| {
        line.strip_prefix(library).filter(|suffix| {
            suffix
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_whitespace)
        })
    });
    let (compiled, linked) = matches
        .next()
        .and_then(|line| line.split_once('/'))
        .ok_or_else(legacy_review_required)?;
    let normalize = |version: &str| {
        version
            .chars()
            .filter(|character| !character.is_ascii_whitespace())
            .collect::<String>()
    };
    let compiled = normalize(compiled);
    if matches.next().is_some()
        || compiled != normalize(linked)
        || compiled.split('.').count() != 3
        || compiled
            .split('.')
            .any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(legacy_review_required());
    }
    Ok(compiled)
}

fn output_position(plan: &Plan, stream_index: u32) -> Result<usize> {
    plan.resolution
        .streams
        .iter()
        .position(|stream| stream.index == stream_index)
        .ok_or_else(|| unavailable("Normalized audio must be retained by the reviewed stream map"))
}

pub(super) fn invocation(plan: &Plan, profile: OutputProfile) -> Result<Vec<String>> {
    let args = normalization_arguments(plan, profile, true)?;
    Ok(apply_matroska_encoder(
        args,
        &plan.source,
        &plan.resolution,
        profile,
    ))
}

pub(super) fn rebuild_invocation(plan: &Plan, profile: OutputProfile) -> Result<Vec<String>> {
    let legacy = normalization_arguments(plan, profile, false)?;
    if plan.argv_template == legacy {
        return Ok(legacy);
    }
    invocation(plan, profile)
}

fn normalization_arguments(
    plan: &Plan,
    profile: OutputProfile,
    preserve_encoder: bool,
) -> Result<Vec<String>> {
    if profile != OutputProfile::Matroska
        || crate::admission::frozen_demuxer(&plan.source.probe.format)? != "matroska"
        || plan.resolution.action != CleanAction::Remux
        || plan.resolution.streams != plan.source.probe.streams
    {
        return Err(unavailable(
            "PCM normalization requires an original Matroska source and a new .mkv output",
        ));
    }
    let mut args = lower_remux(&plan.source, &plan.resolution, profile)?;
    let output = args
        .len()
        .checked_sub(3)
        .expect("Shared copy output clause");
    let mut audio = Vec::new();
    for track in &plan.audio_normalization {
        let position = output_position(plan, track.request.stream_index)?;
        let rate = rate(&plan.source.probe, track.request.stream_index)?;
        let graph = track.second_pass(rate)?;
        audio.extend([
            format!("-c:{position}"),
            "pcm_s16le".into(),
            format!("-filter:{position}"),
            graph,
        ]);
        if preserve_encoder {
            let encoder = plan.resolution.streams[position].tags.get("encoder");
            if encoder.is_some_and(|value| {
                value.is_empty() || value.len() > MAX_ENCODER_TAG_BYTES || value.contains('\0')
            }) {
                return Err(unavailable(
                    "The selected PCM stream encoder tag cannot be retained",
                ));
            }
            // FFmpeg generates a new stream encoder field during PCM encoding.
            audio.extend([
                format!("-metadata:s:{position}"),
                format!("encoder={}", encoder.map_or("", String::as_str)),
            ]);
        }
    }
    args.splice(output..output, audio);
    Ok(args)
}
