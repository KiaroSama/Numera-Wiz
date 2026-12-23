//! Frozen strict-copy layouts and privately staged extra inputs.
mod donor_preflight;

use super::{
    Engine, Result, blocking, io_error, lower_with_additions, plan_digest, registered_object,
};
use nw_domain::{
    DomainError,
    execution::DeadlinePolicy,
    mux::{self, CleanAction, CleanIntent},
    records::{Asset, FileIdentity, NativeObjectIdentity, Plan},
    track_append::{
        AddedInput, avc_mp4_source_timescale, freeze_font_attachment_tail,
        validate_frozen_output_layout, validate_sources,
    },
};
use nw_platform::files;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

use crate::{cover_add, output_profile::OutputProfile};

pub(super) const AVC_SCOPE: &str = "Same-family MP4 H.264 High picture and one reviewed AAC-LC input. Both original packet payloads, exact clocks, flags, codec parameters and exposed side data must match. Reviewed global and stream tags, dispositions and original video track time base must match before publishing.";

fn avc_mp4_candidate(primary: &Asset, output: &Path) -> bool {
    output
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| {
            ["mp4", "m4v"]
                .iter()
                .any(|ext| value.eq_ignore_ascii_case(ext))
        })
        && primary
            .probe
            .streams
            .iter()
            .any(|track| track.codec == "h264")
}

pub(super) fn reviewed_profile(plan: &Plan) -> Result<OutputProfile> {
    let output = Path::new(&plan.output);
    if !plan.added_tracks.is_empty() && avc_mp4_candidate(&plan.source, output) {
        return Ok(OutputProfile::IsoMp4AvcAppend);
    }
    OutputProfile::from_output(output)
}

pub(super) fn placeholder(index: usize) -> String {
    format!("@added_track_input_{index}@")
}

impl Engine {
    pub fn append_tracks_plan_at(
        &self,
        primary: Asset,
        additions: Vec<AddedInput>,
        output: &Path,
        creator: &str,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<Plan> {
        validate_sources(&primary, &additions, &files::path_text(output)?)?;
        if avc_mp4_candidate(&primary, output) {
            let profile = OutputProfile::IsoMp4AvcAppend;
            avc_mp4_source_timescale(&primary)?;
            admit_avc_output(output)?;
            cover_add::mp4::review_source(&primary, None, cancel).map_err(map_avc_cover_error)?;
            let plan = self.review_resolved_output(
                primary,
                output,
                Default::default(),
                creator,
                now,
                |streams| {
                    Ok((
                        resolve_with_additions(streams, &CleanIntent::preserving_all())?,
                        Some(profile),
                    ))
                },
            )?;
            return self.finish_additions(plan, additions, profile);
        }
        self.replace_tracks_plan_at(
            primary,
            additions,
            output,
            &CleanIntent::preserving_all(),
            creator,
            now,
        )
    }

    pub fn replace_tracks_plan_at(
        &self,
        primary: Asset,
        additions: Vec<AddedInput>,
        output: &Path,
        intent: &CleanIntent,
        creator: &str,
        now: u64,
    ) -> Result<Plan> {
        if additions.is_empty() {
            return self.clean_plan_at(primary, output, intent, creator, now);
        }
        let plan = self.review_stream_copy(
            primary,
            output,
            Default::default(),
            creator,
            now,
            |streams| resolve_with_additions(streams, intent),
        )?;
        let profile = OutputProfile::from_output(Path::new(&plan.output))?;
        self.finish_additions(plan, additions, profile)
    }

    fn finish_additions(
        &self,
        mut plan: Plan,
        additions: Vec<AddedInput>,
        profile: OutputProfile,
    ) -> Result<Plan> {
        plan.added_tracks = additions;
        if profile == OutputProfile::Matroska {
            freeze_font_attachment_tail(&mut plan.resolution, &plan.added_tracks);
        }
        validate_track_additions(&plan, profile)?;
        plan.verification_scope = scope(profile, true).into();
        plan.argv_template =
            lower_with_additions(&plan.source, &plan.resolution, profile, &plan.added_tracks)?;
        plan.hash = plan_digest(&plan)?;
        self.validate_plan(&plan)?;
        Ok(plan)
    }
}

fn resolve_with_additions(
    streams: &[mux::Stream],
    intent: &CleanIntent,
) -> Result<mux::CleanResolution> {
    let mut resolution = mux::resolve(streams, intent)?;
    resolution.action = CleanAction::Remux;
    resolution
        .reasons
        .push("Append the reviewed external audio and subtitles without conversion".into());
    Ok(resolution)
}

fn admit_avc_output(output: &Path) -> Result<()> {
    if !output
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("mp4"))
    {
        return Err(incompatible(
            "Use a new .mp4 destination for H.264 audio addition",
        ));
    }
    Ok(())
}

pub(super) fn map_avc_cover_error(error: DomainError) -> DomainError {
    if error.code == "COVER_UNSUPPORTED" {
        incompatible("The original H.264 MP4 contains unsupported cover atoms")
    } else {
        error
    }
}

pub(super) fn validate_track_additions(plan: &Plan, profile: OutputProfile) -> Result<()> {
    if plan.added_tracks.is_empty() {
        return Ok(());
    }
    validate_sources(&plan.source, &plan.added_tracks, &plan.output)?;
    if plan.resolution.action != CleanAction::Remux
        || plan.resolution.chapter_import.is_some()
        || plan.resolution.streams.iter().any(|selected| {
            !plan.source.probe.streams.iter().any(|source| {
                selected.index == source.index
                    && selected.kind == source.kind
                    && selected.codec == source.codec
            })
        })
    {
        return Err(incompatible(
            "Strict track addition requires the reviewed original stream codecs",
        ));
    }
    let primary_demuxer = crate::admission::frozen_demuxer(&plan.source.probe.format)?;
    match profile {
        OutputProfile::Matroska if primary_demuxer == "matroska" => {
            validate_frozen_output_layout(&plan.resolution, &plan.added_tracks)?;
            for input in &plan.added_tracks {
                crate::admit_matroska(Path::new(&plan.output), &input.tracks)?;
            }
        }
        OutputProfile::IsoMp4Mpeg4 if primary_demuxer == "mov" => {
            admit_iso_aac(plan, &plan.added_tracks)?;
        }
        OutputProfile::IsoMp4AvcAppend if primary_demuxer == "mov" => {
            admit_avc_output(Path::new(&plan.output))?;
            admit_iso_aac(plan, &plan.added_tracks)?;
        }
        _ => {
            return Err(incompatible(
                "Strict track addition requires an original Matroska output or a qualified MP4 AAC addition",
            ));
        }
    }
    for input in &plan.added_tracks {
        crate::admission::frozen_demuxer(&input.source.probe.format)?;
        let object = registered_object(&input.source)?;
        let stamp = files::SourceStamp::capture_resolved(Path::new(&input.source.identity.path))?;
        stamp.require_object(object)?;
    }
    Ok(())
}

pub(super) fn scope(profile: OutputProfile, has_additions: bool) -> &'static str {
    if profile == OutputProfile::IsoMp4Mpeg4 && has_additions {
        "Same-family MP4 MPEG-4 Part 2 video and one reviewed AAC-LC input. Original packet payloads, clock, flags, codec parameters and exposed side data must match. Frozen stream and primary container tags and dispositions must match before publishing."
    } else {
        profile.scope()
    }
}

fn admit_iso_aac(plan: &Plan, additions: &[AddedInput]) -> Result<()> {
    use nw_domain::mux::StreamKind;

    let [external] = additions else {
        return Err(incompatible(
            "The MP4 profile admits one external .m4a input",
        ));
    };
    let [track] = external.tracks.as_slice() else {
        return Err(incompatible(
            "The MP4 profile admits one appended audio track",
        ));
    };
    let extension = Path::new(&plan.output)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    let external_codec = vec![track.codec.clone()];
    let (audio, subtitles) = match track.kind {
        StreamKind::Audio => (external_codec, Vec::new()),
        StreamKind::Subtitle => (Vec::new(), external_codec),
        _ => {
            return Err(incompatible(
                "Only external audio or subtitle tracks are eligible",
            ));
        }
    };
    let errors = donor_preflight::preflight_track_additions(
        extension.to_owned(),
        audio,
        subtitles,
        Vec::new(),
        Vec::new(),
    )
    .map_err(|error| incompatible(&error))?;
    if !errors.is_empty() {
        return Err(incompatible(
            "The external track codec is incompatible with MP4 packet copy",
        ));
    }

    let external_path = Path::new(&external.source.identity.path);
    let probe = &external.source.probe;
    let details = probe.stream_details.get(&track.index).ok_or_else(|| {
        incompatible("The external audio needs a registered AAC codec descriptor")
    })?;
    // The pinned small FFprobe reports AAC-LC as AV_PROFILE_AAC_LOW (1).
    if !external_path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("m4a"))
        || crate::admission::frozen_demuxer(&probe.format)? != "mov"
        || probe.streams.len() != 1
        || track.kind != StreamKind::Audio
        || track.codec != "aac"
        || details["codec_tag_string"] != "mp4a"
        || !matches!(details["profile"].as_str(), Some("LC" | "1"))
        || crate::preservation::integer(&details["start_pts"])? != Some(0)
        || !matches!(details["sample_rate"].as_str(), Some("44100" | "48000"))
        || !matches!(details["channels"].as_u64(), Some(1 | 2))
    {
        return Err(incompatible(
            "The MP4 profile requires a single compatible AAC-LC track from a self-contained .m4a file",
        ));
    }
    let tags = &track.tags;
    if !tags.get("language").is_some_and(|language| {
        language.len() == 3 && language.bytes().all(|byte| byte.is_ascii_lowercase())
    }) || tags
        .keys()
        .any(|key| !["language", "title", "handler_name", "vendor_id"].contains(&key.as_str()))
        || tags.get("title").is_some_and(String::is_empty)
        || tags
            .get("handler_name")
            .is_some_and(|value| value.len() > 255)
        || tags
            .get("vendor_id")
            .is_some_and(|value| value != "[0][0][0][0]")
        || track.dispositions.len() != 1
        || !track.dispositions.contains("default")
    {
        return Err(incompatible(
            "The external AAC track needs a reproducible MP4 language, labels and default disposition",
        ));
    }
    Ok(())
}

fn incompatible(message: &str) -> DomainError {
    DomainError::new("INCOMPATIBLE_PRESERVATION", message)
}

pub(super) struct StagedInput {
    staged: files::SourceStamp,
    file: tempfile::NamedTempFile,
    source: files::SourceStamp,
}

impl StagedInput {
    pub(super) fn retain_on_drop(&mut self, retain: bool) {
        self.file.disable_cleanup(retain);
    }

    pub fn path(&self) -> &Path {
        self.file.path()
    }

    pub fn revalidate(&self) -> Result<()> {
        self.staged.revalidate()?;
        self.source.revalidate()
    }

    pub fn into_source(self) -> files::SourceStamp {
        self.source
    }
}

pub(super) async fn stage(
    inputs: &[AddedInput],
    parent: PathBuf,
    cancel: CancellationToken,
) -> Result<Vec<StagedInput>> {
    if inputs.is_empty() {
        return Ok(Vec::new());
    }
    let inputs = inputs.to_vec();
    blocking(move || {
        if nw_platform::security::private_directory(&parent)? != parent {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Track input staging changed location",
            ));
        }
        let deadline = DeadlinePolicy::Finite { seconds: 600 };
        inputs
            .iter()
            .map(|input| {
                let source = &input.source;
                let object = registered_object(source)?;
                let file = tempfile::Builder::new()
                    .prefix("track-input-")
                    .tempfile_in(&parent)
                    .map_err(io_error)?;
                let (file, _, source) = files::copy_into_staging_observed(
                    &source.identity,
                    object,
                    file,
                    &cancel,
                    deadline,
                    &mut |_| Ok(()),
                )?;
                let staged = files::SourceStamp::capture_open_resolved(
                    file.path(),
                    file.as_file().try_clone().map_err(io_error)?,
                )?;
                Ok(StagedInput {
                    staged,
                    file,
                    source,
                })
            })
            .collect()
    })
    .await
}

pub(super) fn stage_dependency(
    identity: &FileIdentity,
    object: &NativeObjectIdentity,
    output: &Path,
    cancel: &CancellationToken,
    deadline: DeadlinePolicy,
) -> Result<files::SourceStamp> {
    let parent = output.parent().expect("Owned staging directory");
    let temp = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    let (temp, _, stamp) =
        files::copy_into_staging_observed(identity, object, temp, cancel, deadline, &mut |_| {
            Ok(())
        })?;
    temp.persist_noclobber(output)
        .map_err(|error| io_error(error.error))?;
    stamp.revalidate()?;
    Ok(stamp)
}
