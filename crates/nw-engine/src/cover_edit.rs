//! Execute an explicit trailing cover removal or replacement through the remux verifier.
use super::{Engine, cover_add, output_profile::OutputProfile, plan_digest};
use nw_domain::{
    Result,
    cover_add::Target,
    cover_edit::{Edit, target},
    records::{Asset, Plan},
};
use nw_platform::files;
use std::path::Path;
use tokio_util::sync::CancellationToken;

const SCOPE: &str = "Remove only the reviewed trailing cover and preserve all original timed streams, fonts, tags and chapters. For replacement, verify the exact registered encoded image bytes and new cover tags.";
const MP4_SCOPE: &str = "Remove only the reviewed trailing MP4 cover and preserve the original timed streams, codec parameters, packet payloads and clocks, dispositions and supported tags. Verify the exact registered encoded bytes of any replacement attached picture.";

pub(super) fn profile(source: &Asset, output: &Path) -> Result<OutputProfile> {
    match target(source, &files::path_text(output)?)? {
        Target::Matroska => OutputProfile::from_output(output),
        Target::Mp4 { .. } => Ok(OutputProfile::IsoMp4Cover),
    }
}

pub(super) fn scope(profile: OutputProfile) -> &'static str {
    if profile == OutputProfile::IsoMp4Cover {
        MP4_SCOPE
    } else {
        SCOPE
    }
}

impl Engine {
    pub fn cover_edit_plan_at(
        &self,
        source: Asset,
        output: &Path,
        edit: Edit,
        creator: &str,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<Plan> {
        let output_name = files::path_text(output)?;
        let resolution = edit.resolve(&source, &output_name)?;
        let override_profile = match target(&source, &output_name)? {
            Target::Matroska => None,
            Target::Mp4 { .. } => {
                cover_add::mp4::review_source(
                    &source,
                    Some(cover_add::mp4::original_format(&source)?),
                    cancel,
                )?;
                Some(OutputProfile::IsoMp4Cover)
            }
        };
        let _image_stamp = edit.replacement().map(cover_add::hold_image).transpose()?;
        let mut plan =
            self.review_resolved_output(source, output, Default::default(), creator, now, |_| {
                Ok((resolution, override_profile))
            })?;
        let profile = profile(&plan.source, Path::new(&plan.output))?;
        plan.cover_edit = Some(edit);
        plan.verification_scope = scope(profile).into();
        plan.argv_template = cover_add::invocation(&plan, profile)?;
        plan.hash = plan_digest(&plan)?;
        self.validate_plan(&plan)?;
        Ok(plan)
    }
}
