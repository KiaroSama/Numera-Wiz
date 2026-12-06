//! Signal-only SAR editing for a separately reviewed AVC track.
mod verification;

use super::{Engine, Result, lower_remux, plan_digest};
use crate::output_profile::OutputProfile;
use nw_domain::{
    DomainError,
    mux::{self, CleanAction, CleanIntent},
    records::{Asset, Plan},
    video_signaling::sar::{Patch, declared_ratio, display_ratio},
};
use std::path::Path;

pub(crate) use verification::verify;

pub(crate) const SCOPE: &str = "Signal only: change the selected Matroska display ratio and AVC decoder configuration sample aspect ratio. Verify native decoded samples, all original packets and clocks, and unrelated codec fields, tags and chapters. In-band sequence parameter sets are outside this route.";

impl Engine {
    pub fn video_sample_aspect_ratio_plan_at(
        &self,
        source: Asset,
        output: &Path,
        patch: Patch,
        creator: &str,
        now: u64,
    ) -> Result<Plan> {
        let mut plan = self.review_stream_copy(
            source,
            output,
            Default::default(),
            creator,
            now,
            |streams| {
                let mut resolution = mux::resolve(streams, &CleanIntent::preserving_all())?;
                resolution.action = CleanAction::Remux;
                resolution.reasons = vec![
                    "Update the selected AVC sample aspect ratio without changing decoded samples"
                        .into(),
                ];
                Ok(resolution)
            },
        )?;
        plan.video_sample_aspect_ratio = Some(patch);
        plan.verification_scope = SCOPE.into();
        plan.argv_template =
            invocation(&plan, OutputProfile::from_output(Path::new(&plan.output))?)?;
        plan.hash = plan_digest(&plan)?;
        self.validate_plan(&plan)?;
        Ok(plan)
    }
}

pub(crate) fn invocation(plan: &Plan, profile: OutputProfile) -> Result<Vec<String>> {
    let patch = plan
        .video_sample_aspect_ratio
        .ok_or_else(|| DomainError::new("INVALID_PLAN", "Missing sample aspect ratio patch"))?;
    if profile != OutputProfile::Matroska {
        return Err(DomainError::new(
            "VIDEO_SIGNALING_UNSUPPORTED",
            "Verified sample aspect ratio signaling requires a new Matroska destination",
        ));
    }
    let (stream_index, ratio) = patch.target();
    let previous = declared_ratio(&plan.source.probe, stream_index)?;
    if previous == ratio {
        return Err(DomainError::new(
            "VIDEO_SIGNALING_UNCHANGED",
            "The selected stream already declares the requested sample aspect ratio",
        ));
    }
    let display = display_ratio(&plan.source.probe, patch)?;
    let index = output_index(plan, stream_index)?;
    let mut args = lower_remux(&plan.source, &plan.resolution, profile)?;
    let output_flags = args.len() - 3;
    args.splice(
        output_flags..output_flags,
        [
            format!("-aspect:{index}"),
            format!("{}:{}", display.numerator(), display.denominator()),
            format!("-bsf:{index}"),
            format!(
                "h264_metadata=sample_aspect_ratio={}/{}",
                ratio.numerator(),
                ratio.denominator()
            ),
        ],
    );
    Ok(args)
}

fn output_index(plan: &Plan, source_index: u32) -> Result<usize> {
    nw_domain::track_append::output_layout(&plan.resolution, &plan.added_tracks)
        .position(|(slot, stream)| slot == 0 && stream.index == source_index)
        .ok_or_else(|| {
            DomainError::new(
                "INVALID_PLAN",
                "Sample aspect ratio stream is missing from the map",
            )
        })
}
