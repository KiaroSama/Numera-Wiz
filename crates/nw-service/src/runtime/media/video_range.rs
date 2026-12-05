use super::*;
use nw_domain::video_signaling::estimate::{COMMAND, Input, Report};

impl Service {
    pub(in crate::runtime) fn source_range_estimate(
        &self,
        context: &Context,
        input: Input,
        cancel: CancellationToken,
    ) -> Result<Report> {
        input.validate()?;
        let (asset, source) = self.analysis_source(context, &input.asset_id)?;
        let result = tokio::runtime::Handle::current().block_on(
            self.engine()?
                .estimate_source_range(&asset, source, &input, cancel.clone()),
        )?;
        self.complete_analysis(context, &[&asset], COMMAND, &cancel)?;
        Ok(result)
    }
}
