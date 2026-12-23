//! Lower reviewed stream maps and check the observed container layout.
use super::{admission, matroska_encoder, output_profile::OutputProfile, track_append};
use nw_domain::{
    DomainError, Result,
    mux::{self, Stream, StreamKind},
    records::{Asset, MediaProbe, Plan},
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub(super) fn admit_matroska(output: &Path, streams: &[Stream]) -> Result<()> {
    let extension = output.extension().and_then(|value| value.to_str());
    if extension.is_some_and(|value| value.eq_ignore_ascii_case("mka")) {
        if streams.is_empty()
            || streams
                .iter()
                .any(|stream| stream.kind != StreamKind::Audio)
        {
            return Err(DomainError::new(
                "INCOMPATIBLE_PRESERVATION",
                "A Matroska audio .mka output requires an audio-only stream selection",
            ));
        }
    } else if !extension.is_some_and(|value| value.eq_ignore_ascii_case("mkv")) {
        return Err(DomainError::new(
            "CONTAINER_UNQUALIFIED",
            "The Matroska profile admits .mkv and audio-only .mka output",
        ));
    }
    for stream in streams {
        let admitted = match stream.kind {
            StreamKind::Video => {
                !stream.attached_picture()
                    && [
                        "h264",
                        "hevc",
                        "av1",
                        "vp8",
                        "vp9",
                        "mpeg4",
                        "mpeg2video",
                        "ffv1",
                        "mjpeg",
                    ]
                    .contains(&stream.codec.as_str())
            }
            StreamKind::Audio => [
                "aac",
                "mp3",
                "flac",
                "opus",
                "vorbis",
                "ac3",
                "eac3",
                "dts",
                "pcm_s16le",
                "pcm_s24le",
                "pcm_s32le",
                "pcm_f32le",
            ]
            .contains(&stream.codec.as_str()),
            StreamKind::Subtitle => [
                "subrip",
                "ass",
                "ssa",
                "webvtt",
                "hdmv_pgs_subtitle",
                "dvd_subtitle",
            ]
            .contains(&stream.codec.as_str()),
            StreamKind::Attachment => {
                stream.tags.contains_key("filename") && stream.tags.contains_key("mimetype")
            }
            StreamKind::Data | StreamKind::Unknown => false,
        };
        if !admitted {
            return Err(DomainError::new(
                "INCOMPATIBLE_PRESERVATION",
                format!(
                    "Retained source stream {} ({:?}/{}) has no admitted Matroska copy route",
                    stream.index, stream.kind, stream.codec
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn lower_remux(
    asset: &Asset,
    resolution: &mux::CleanResolution,
    profile: OutputProfile,
) -> Result<Vec<String>> {
    // Specialized routes retain their independently reviewed argument profiles.
    lower_legacy_remux(asset, resolution, profile, &[])
}

pub(super) fn lower_with_additions(
    asset: &Asset,
    resolution: &mux::CleanResolution,
    profile: OutputProfile,
    additions: &[nw_domain::track_append::AddedInput],
) -> Result<Vec<String>> {
    let args = remux_arguments(asset, resolution, profile, additions, true)?;
    Ok(apply_matroska_encoder(args, asset, resolution, profile))
}

pub(super) fn apply_matroska_encoder(
    args: Vec<String>,
    asset: &Asset,
    resolution: &mux::CleanResolution,
    profile: OutputProfile,
) -> Vec<String> {
    match matroska_encoder::Recipe::select(asset, resolution, profile) {
        Some(recipe) => recipe.lower(args),
        None => with_frozen_matroska_encoder(args, asset, resolution, profile),
    }
}

pub(super) fn rebuild_generic_remux(plan: &Plan, profile: OutputProfile) -> Result<Vec<String>> {
    let previous = remux_arguments(
        &plan.source,
        &plan.resolution,
        profile,
        &plan.added_tracks,
        true,
    )?;
    if plan.argv_template == previous {
        return Ok(previous);
    }
    let current = with_frozen_matroska_encoder(previous, &plan.source, &plan.resolution, profile);
    if plan.argv_template == current {
        return Ok(current);
    }
    if let Some(recipe) = matroska_encoder::Recipe::select(&plan.source, &plan.resolution, profile)
    {
        let marked = recipe.lower(current);
        if plan.argv_template == marked {
            return Ok(marked);
        }
    }
    lower_legacy_remux(&plan.source, &plan.resolution, profile, &plan.added_tracks)
}

fn with_frozen_matroska_encoder(
    mut args: Vec<String>,
    asset: &Asset,
    resolution: &mux::CleanResolution,
    profile: OutputProfile,
) -> Vec<String> {
    if profile == OutputProfile::Matroska
        && expected_container_tags(asset, resolution)
            .get("encoder")
            .is_some_and(|value| value == "Lavf")
    {
        // FFprobe reads MuxingApp as encoder. FFmpeg emits Lavf in bitexact mode.
        let muxer = args.len() - 3;
        args.splice(muxer..muxer, ["-fflags".into(), "+bitexact".into()]);
    }
    args
}

fn lower_legacy_remux(
    asset: &Asset,
    resolution: &mux::CleanResolution,
    profile: OutputProfile,
    additions: &[nw_domain::track_append::AddedInput],
) -> Result<Vec<String>> {
    remux_arguments(asset, resolution, profile, additions, false)
}

fn remux_arguments(
    asset: &Asset,
    resolution: &mux::CleanResolution,
    profile: OutputProfile,
    additions: &[nw_domain::track_append::AddedInput],
    timestamp_on_output: bool,
) -> Result<Vec<String>> {
    const KEEP_TIMESTAMPS: [&str; 2] = ["-avoid_negative_ts", "disabled"];
    let demuxer = admission::frozen_demuxer(&asset.probe.format)?;
    let mut args = [
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-progress",
        "pipe:1",
        "-stats_period",
        "0.2",
        "-v",
        "error",
        "-max_alloc",
        "67108864",
        "-y",
        "-copyts",
    ]
    .map(String::from)
    .to_vec();
    if !timestamp_on_output {
        args.extend(KEEP_TIMESTAMPS.map(String::from));
    }
    args.extend(admission::options(demuxer));
    args.extend(["-i".into(), "fd:".into()]);
    for (index, added) in additions.iter().enumerate() {
        let demuxer = admission::frozen_demuxer(&added.source.probe.format)?;
        args.extend(
            [
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                demuxer,
                "-f",
                demuxer,
            ]
            .map(str::to_owned),
        );
        if demuxer == "mov" {
            args.extend(["-enable_drefs", "0", "-use_absolute_path", "0"].map(str::to_owned));
        }
        args.extend(["-i".into(), track_append::placeholder(index)]);
    }
    if resolution.chapter_import.is_some() {
        args.extend(
            [
                "-protocol_whitelist",
                "file",
                "-f",
                "ffmetadata",
                "-i",
                "@chapter_sidecar@",
            ]
            .map(String::from),
        );
    }
    let mapped =
        nw_domain::track_append::output_layout(resolution, additions).map(|(slot, stream)| {
            let input = if slot == 0 {
                asset
            } else {
                &additions[slot - 1].source
            };
            (slot, input, stream)
        });
    for (slot, _, stream) in mapped.clone() {
        args.extend(["-map".into(), format!("{slot}:{}", stream.index)]);
    }
    args.extend([
        "-c".into(),
        "copy".into(),
        "-map_metadata".into(),
        if resolution.preservation.global_tags {
            "0".into()
        } else {
            "-1".into()
        },
        "-map_chapters".into(),
        if resolution.chapter_import.is_some() {
            (additions.len() + 1).to_string()
        } else if resolution.preservation.chapters {
            "0".into()
        } else {
            "-1".into()
        },
    ]);
    if let Some(import) = &resolution.chapter_import {
        for (key, value) in &import.global_tags {
            args.extend(["-metadata".into(), format!("{key}={value}")]);
        }
    }
    if let Some(patch) = &resolution.metadata_patch
        && matches!(patch.target, nw_domain::metadata::Target::Global {})
    {
        for (key, value) in &patch.set {
            args.extend(["-metadata".into(), format!("{key}={value}")]);
        }
        for key in &patch.remove {
            args.extend(["-metadata".into(), format!("{key}=")]);
        }
    }
    for (index, (slot, asset, stream)) in mapped.enumerate() {
        let demuxer = admission::frozen_demuxer(&asset.probe.format)?;
        args.extend([
            format!("-map_metadata:s:{index}"),
            if resolution.preservation.stream_tags {
                format!("{slot}:s:{}", stream.index)
            } else {
                "-1".into()
            },
        ]);
        let original = asset
            .probe
            .streams
            .iter()
            .find(|s| s.index == stream.index)
            .ok_or_else(|| DomainError::new("INVALID_PLAN", "Missing source stream"))?;
        let movie_name_alias = demuxer == "mov"
            && !original.tags.contains_key("name")
            && original.tags.contains_key("title")
            && asset
                .probe
                .stream_details
                .get(&original.index)
                .is_some_and(|row| {
                    row["tags"].get("name").is_some() && row["tags"].get("title").is_none()
                });
        if movie_name_alias {
            args.extend([format!("-metadata:s:{index}"), "name=".into()]);
        }
        for tag in original
            .tags
            .keys()
            .chain(stream.tags.keys())
            .collect::<BTreeSet<_>>()
        {
            if original.tags.get(tag) != stream.tags.get(tag)
                || !resolution.preservation.stream_tags
                || (movie_name_alias && tag.as_str() == "title")
            {
                args.extend([
                    format!("-metadata:s:{index}"),
                    format!("{tag}={}", stream.tags.get(tag).map_or("", String::as_str)),
                ]);
            }
        }
        args.extend([
            format!("-disposition:{index}"),
            if stream.dispositions.is_empty() {
                "0".into()
            } else {
                stream
                    .dispositions
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("+")
            },
        ]);
    }
    if profile == OutputProfile::IsoMp4AvcAppend {
        let timescale = nw_domain::track_append::avc_mp4_source_timescale(asset)?;
        args.extend([
            "-use_editlist".into(),
            "1".into(),
            "-video_track_timescale".into(),
            timescale.to_string(),
        ]);
    }
    if timestamp_on_output {
        args.extend(KEEP_TIMESTAMPS.map(String::from));
    }
    args.extend([
        "-f".into(),
        profile.muxer().into(),
        "@owned_staging@".into(),
    ]);
    Ok(args)
}
pub(super) fn verify_structure(plan: &Plan, actual: &MediaProbe) -> Result<()> {
    let profile = if plan.cover_add.is_some() {
        crate::cover_add::profile(&plan.source, Path::new(&plan.output))?
    } else if plan.cover_edit.is_some() {
        crate::cover_edit::profile(&plan.source, Path::new(&plan.output))?
    } else {
        track_append::reviewed_profile(plan)?
    };
    let expected = nw_domain::track_append::output_layout(&plan.resolution, &plan.added_tracks);
    let original_count = expected.clone().count();
    let attachment = plan.cover_to_attach();
    if actual.streams.len() != original_count + usize::from(attachment.is_some()) {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            "Output stream count differs from the frozen outcome manifest",
        ));
    }
    for ((input_slot, expected), observed) in expected.zip(&actual.streams) {
        if expected.kind != observed.kind
            || expected.codec != observed.codec
            || expected.dispositions != observed.dispositions
        {
            return Err(DomainError::new(
                "VERIFICATION_FAILED",
                format!(
                    "Output stream {} kind/codec/disposition mismatch",
                    observed.index
                ),
            ));
        }
        let primary_time = if input_slot == 0 {
            None
        } else {
            plan.source
                .probe
                .global_tags
                .get("creation_time")
                .map(String::as_str)
        };
        let reencoded_ffv1_caption = input_slot == 0
            && observed.index == 0
            && plan.subtitle_burn.as_ref().is_some_and(|burn| {
                burn.quality == nw_domain::subtitle_burn::Quality::LosslessFfv1
            });
        if reencoded_ffv1_caption
            && observed
                .tags
                .get("encoder")
                .is_some_and(|value| is_ffv1_lavc_encoder(value))
        {
            let mut normalized = observed.clone();
            match expected.tags.get("encoder") {
                Some(frozen) => {
                    normalized.tags.insert("encoder".into(), frozen.clone());
                }
                None => {
                    normalized.tags.remove("encoder");
                }
            }
            verify_output_stream_tags(expected, &normalized, profile, primary_time)?;
        } else {
            verify_output_stream_tags(expected, observed, profile, primary_time)?;
        }
    }
    if matches!(
        profile,
        OutputProfile::IsoMp4Cover | OutputProfile::IsoMp4AvcAppend
    ) {
        crate::cover_add::mp4::verify_original(&plan.source.probe, actual)?;
    }
    if let Some(cover) = attachment {
        let mut expected_cover = cover.stream(original_count as u32);
        if profile == OutputProfile::IsoMp4Cover {
            expected_cover.tags.clear();
        }
        if actual.streams.get(original_count) != Some(&expected_cover) {
            return Err(DomainError::new(
                "VERIFICATION_FAILED",
                "The added cover does not match the reviewed attachment stream and tags",
            ));
        }
    }
    if !plan.resolution.preservation.chapters
        && actual.chapters.as_array().is_some_and(|v| !v.is_empty())
    {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            "Chapter removal was not honored",
        ));
    }
    if let Some(import) = &plan.resolution.chapter_import {
        import
            .match_observed(&nw_domain::chapters::probe_chapters(actual)?)
            .map_err(|error| DomainError::new("VERIFICATION_FAILED", error.message))?;
    } else if plan.resolution.preservation.chapters && actual.chapters != plan.source.probe.chapters
    {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            "Preserved chapters differ from the frozen source snapshot",
        ));
    }
    let expected = expected_container_tags(&plan.source, &plan.resolution);
    verify_tags(
        &expected,
        &actual.global_tags,
        "Container",
        TagScope::Container,
        profile,
    )?;
    Ok(())
}

pub(super) fn expected_container_tags(
    source: &Asset,
    resolution: &mux::CleanResolution,
) -> BTreeMap<String, String> {
    let mut expected = if resolution.preservation.global_tags {
        source.probe.global_tags.clone()
    } else {
        BTreeMap::new()
    };
    if let Some(patch) = &resolution.metadata_patch
        && matches!(patch.target, nw_domain::metadata::Target::Global {})
    {
        patch.apply(&mut expected);
    }
    if let Some(import) = &resolution.chapter_import {
        expected.extend(import.global_tags.clone());
    }
    expected
}

pub(super) fn verify_output_stream_tags(
    expected: &Stream,
    observed: &Stream,
    profile: OutputProfile,
    primary_time: Option<&str>,
) -> Result<()> {
    let mut actual_tags = Cow::Borrowed(&observed.tags);
    // FFmpeg copies the movie creation time into every MP4 track header.
    if profile == OutputProfile::IsoMp4AvcAppend
        && expected.kind == StreamKind::Audio
        && !expected.tags.contains_key("creation_time")
        && primary_time.is_some_and(|time| {
            observed.tags.get("creation_time").map(String::as_str) == Some(time)
        })
    {
        actual_tags.to_mut().remove("creation_time");
    }
    verify_tags(
        &expected.tags,
        &actual_tags,
        &format!("Output stream {}", observed.index),
        TagScope::Stream,
        profile,
    )
}

pub(super) enum TagScope {
    Container,
    Stream,
}

pub(super) fn verify_tags(
    expected: &BTreeMap<String, String>,
    actual: &BTreeMap<String, String>,
    target: &str,
    scope: TagScope,
    profile: OutputProfile,
) -> Result<()> {
    let matroska_stream = profile == OutputProfile::Matroska && matches!(scope, TagScope::Stream);
    let generated_writer = matches!(scope, TagScope::Container);
    // Matroska regenerates stream duration tags from the verified packet clock.
    let regenerated_duration = |key: &str| matroska_stream && key == "duration";
    for (key, value) in expected {
        let undefined_stream_language =
            matroska_stream && key == "language" && value == "und" && !actual.contains_key(key);
        if !regenerated_duration(key)
            && !undefined_stream_language
            && actual.get(key) != Some(value)
        {
            return Err(DomainError::new(
                "VERIFICATION_FAILED",
                format!("{target} tag {key} did not match its frozen value"),
            ));
        }
    }
    for key in actual.keys() {
        if !expected.contains_key(key)
            && !regenerated_duration(key)
            && !(generated_writer && key == "encoder")
        {
            return Err(DomainError::new(
                "VERIFICATION_FAILED",
                format!("{target} unexpectedly retained or introduced tag {key}"),
            ));
        }
    }
    Ok(())
}

pub(super) fn is_ffv1_lavc_encoder(value: &str) -> bool {
    value == "Lavc ffv1"
        || value
            .strip_prefix("Lavc")
            .and_then(|rest| rest.strip_suffix(" ffv1"))
            .is_some_and(|ver| {
                !ver.is_empty()
                    && ver.split('.').count() == 3
                    && ver
                        .split('.')
                        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            })
}
