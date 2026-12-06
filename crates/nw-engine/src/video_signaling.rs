use super::{Engine, Result, lower_remux, plan_digest};
mod inspection;
pub(super) mod sar;
use crate::output_profile::OutputProfile;
use inspection::inspect;
use nw_domain::{
    DomainError,
    mux::{self, CleanAction, CleanIntent},
    records::{Asset, MediaProbe, Plan},
    video_signaling::{Patch, declared_range},
};
use nw_platform::files::{SourceStamp, io_error};
use std::{fs::File, path::Path};
use tokio_util::sync::CancellationToken;

pub(super) const SCOPE: &str = "Signal only: one Matroska AVC track's declared and coded range changes. All packet payloads and clocks, other codec parameters, chapters, tags and native decoded sample values must match.";

fn failed(message: &str) -> DomainError {
    DomainError::new("VERIFICATION_FAILED", message)
}

impl Engine {
    pub fn video_signaling_plan_at(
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
                    "Update the selected AVC range signal and verify identical native sample values"
                        .into(),
                ];
                Ok(resolution)
            },
        )?;
        plan.video_signaling = Some(patch);
        plan.verification_scope = SCOPE.into();
        plan.argv_template =
            invocation(&plan, OutputProfile::from_output(Path::new(&plan.output))?)?;
        plan.hash = plan_digest(&plan)?;
        self.validate_plan(&plan)?;
        Ok(plan)
    }
}

pub(super) fn invocation(plan: &Plan, profile: OutputProfile) -> Result<Vec<String>> {
    let patch = plan
        .video_signaling
        .ok_or_else(|| DomainError::new("INVALID_PLAN", "Missing range signaling patch"))?;
    let (stream_index, range) = patch.target();
    if profile != OutputProfile::Matroska {
        return Err(DomainError::new(
            "VIDEO_SIGNALING_UNSUPPORTED",
            "Verified range signaling requires a new Matroska destination",
        ));
    }
    let previous = declared_range(&plan.source.probe, stream_index)?;
    if previous == range {
        return Err(DomainError::new(
            "VIDEO_SIGNALING_UNCHANGED",
            "The selected stream already declares the requested range",
        ));
    }
    let index = plan
        .resolution
        .streams
        .iter()
        .position(|stream| stream.index == stream_index)
        .ok_or_else(|| DomainError::new("INVALID_PLAN", "Range stream is missing from the map"))?;
    let mut args = lower_remux(&plan.source, &plan.resolution, profile)?;
    let output_flags = args.len() - 3;
    args.splice(
        output_flags..output_flags,
        [
            format!("-color_range:{index}"),
            range.probe_value().into(),
            format!("-bsf:{index}"),
            format!("h264_metadata=video_full_range_flag={}", range.h264_flag()),
        ],
    );
    Ok(args)
}

pub(super) async fn verify(
    engine: &Engine,
    plan: &Plan,
    source: &SourceStamp,
    output: &File,
    observed: &MediaProbe,
    cancel: CancellationToken,
) -> Result<&'static str> {
    let (index, range) = plan
        .video_signaling
        .ok_or_else(|| failed("Missing reviewed video range"))?
        .target();
    let output_index = plan
        .resolution
        .streams
        .iter()
        .zip(&observed.streams)
        .find(|(stream, _)| stream.index == index)
        .map(|(_, stream)| stream.index)
        .ok_or_else(|| failed("Missing output range stream"))?;
    let original_range = declared_range(&plan.source.probe, index)?;
    if declared_range(observed, output_index)? != range {
        return Err(failed(
            "The selected video does not declare the requested Matroska range",
        ));
    }
    let deadline = plan.execution_limits.clone().unwrap_or_default().operation;
    let original = inspect(engine, source.try_clone_file()?, index, deadline, &cancel).await?;
    let staged = inspect(
        engine,
        output.try_clone().map_err(io_error)?,
        output_index,
        deadline,
        &cancel,
    )
    .await?;
    if original.0 != original_range || staged.0 != range || original.1 != staged.1 {
        return Err(failed(
            "Independent AVC range flags or ordered native decoded sample hashes did not verify",
        ));
    }
    Ok(
        "The selected AVC decoder configuration and Matroska range now agree. Ordered native YUV sample SHA-256 matched without color conversion.",
    )
}
