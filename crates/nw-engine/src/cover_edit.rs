//! Execute an explicit trailing cover removal or replacement through the remux verifier.
use super::{Engine, cover_add, output_profile::OutputProfile, plan_digest};
use nw_domain::{
    Result,
    cover_edit::Edit,
    records::{Asset, Plan},
};
use nw_platform::files;
use std::path::Path;

pub(super) const SCOPE: &str = "Remove only the reviewed trailing cover and preserve all original timed streams, fonts, tags and chapters. For replacement, verify the exact registered encoded image bytes and new cover tags.";

impl Engine {
    pub fn cover_edit_plan_at(
        &self,
        source: Asset,
        output: &Path,
        edit: Edit,
        creator: &str,
        now: u64,
    ) -> Result<Plan> {
        let resolution = edit.resolve(&source, &files::path_text(output)?)?;
        let _image_stamp = edit.replacement().map(cover_add::hold_image).transpose()?;
        let mut plan =
            self.review_stream_copy(source, output, Default::default(), creator, now, |_| {
                Ok(resolution)
            })?;
        plan.cover_edit = Some(edit);
        plan.verification_scope = SCOPE.into();
        plan.argv_template =
            cover_add::invocation(&plan, OutputProfile::from_output(Path::new(&plan.output))?)?;
        plan.hash = plan_digest(&plan)?;
        self.validate_plan(&plan)?;
        Ok(plan)
    }
}
