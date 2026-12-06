//! Capture and revalidate the authorized playback mix for a read-only peak review.
use super::*;
use crate::runtime::media::browser_segment::{
    PROGRAM_STAGE_BYTES, capture_fingerprint, lock_media_mutation, program_time_left,
    stage_program_originals,
};
use nw_domain::{
    media::{AudioLayout, OccurrenceSource, capture_mixed},
    projects::{
        TrackKind,
        mix_peak::{COMMAND, Input, MAX_ORIGINALS, Review, SAMPLE_RATE},
    },
};
use nw_engine::MixedProcessLimits;
use std::collections::BTreeSet;

impl Service {
    pub(in crate::runtime) fn project_mix_peak(
        &self,
        context: &Context,
        request: &Request,
        input: &Input,
        cancel: &CancellationToken,
    ) -> Result<Review> {
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| nw_domain::projects::invalid("Mix peak review requires a project"))?;
        input.validate()?;
        let _permit = self
            .batch_preflights
            .clone()
            .try_acquire_owned()
            .map_err(|_| nw_domain::projects::limit("Mix peak review capacity is busy"))?;
        let started = Instant::now();
        let budget = Duration::from_secs(25);
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        let mut capture = capture_mixed(&read, &input.sequence_id, input.revision, input.range)?;
        let fingerprint = capture_fingerprint(&capture)?;
        drop(read);
        if capture.settings.sample_rate != SAMPLE_RATE
            || !matches!(capture.settings.audio_layout, AudioLayout::Stereo)
        {
            return Err(DomainError::new(
                "UNSUPPORTED_MIX_PEAK",
                "Mix peak review requires a 48 kHz stereo sequence",
            ));
        }
        capture
            .tracks
            .retain(|track| track.kind == TrackKind::Audio);
        let clips = || capture.tracks.iter().flat_map(|track| &track.clips);
        let assets = clips()
            .filter_map(|clip| match &clip.source {
                OccurrenceSource::Registered { asset_id, .. } => Some(asset_id.as_str()),
                OccurrenceSource::SolidColor { .. } => None,
            })
            .collect::<BTreeSet<_>>();
        if assets.len() > MAX_ORIGINALS {
            return Err(nw_domain::projects::limit(
                "Mix peak review admits at most two registered audio originals",
            ));
        }
        let originals = self.bind_mixed_inputs(context, clips(), cancel)?;
        for binding in &originals.bindings {
            let original = &originals.originals[&binding.asset_id].asset;
            let pcm = original
                .probe
                .streams
                .iter()
                .any(|s| s.index == binding.stream_index && s.codec == "pcm_s16le");
            let stereo = original
                .probe
                .stream_details
                .get(&binding.stream_index)
                .is_some_and(|details| {
                    details["sample_rate"] == "48000" && details["channels"] == 2
                });
            if !pcm || !stereo {
                return Err(DomainError::new(
                    "UNSUPPORTED_MIX_PEAK",
                    "Mix peak review admits original 48 kHz stereo PCM s16le",
                ));
            }
        }
        let path =
            nw_platform::security::private_directory(&self.root.join("runtime").join("mix-peak"))?;
        self.store
            .require_media_space(&path, PROGRAM_STAGE_BYTES * assets.len() as u64)?;
        let workspace = files::DirectoryStamp::capture_resolved(&path)?;
        let engine = self.engine()?;
        let result = tokio::runtime::Handle::current().block_on(async {
            let (assets, staged) =
                stage_program_originals(engine, &originals, &workspace, started, budget, cancel)
                    .await?;
            engine
                .review_mix_peak(
                    &capture,
                    &originals.bindings,
                    &assets,
                    staged,
                    input,
                    MixedProcessLimits {
                        workspace: &workspace,
                        max_bytes: 16 * 1024,
                        deadline: program_time_left(started, budget)?,
                        cancel: cancel.clone(),
                    },
                )
                .await
        })?;
        let _gate = lock_media_mutation(&self.mutation, cancel, || {
            program_time_left(started, budget).map(|_| ())
        })?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Mix peak review was cancelled",
            ));
        }
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|profile| !profile.allows_command(COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Mix peak review authority changed during measurement",
            ));
        }
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        let facts = capture_mixed(&current, &input.sequence_id, input.revision, input.range)?;
        if capture_fingerprint(&facts)? != fingerprint {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project changed during mix peak review",
            ));
        }
        drop(current);
        originals.revalidate(self, context)?;
        program_time_left(started, budget)?;
        Ok(result)
    }
}
