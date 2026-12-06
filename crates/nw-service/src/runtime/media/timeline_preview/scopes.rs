use super::*;
use nw_domain::scopes::{
    ScopeRequest, ScopeResult, SignalProfile, StatisticsRequest, StatisticsResult,
};

impl Service {
    pub(in crate::runtime) fn timeline_signal_statistics(
        &self,
        context: &Context,
        request: &Request,
        input: StatisticsRequest,
        cancel: CancellationToken,
    ) -> Result<StatisticsResult> {
        let project = &request
            .project
            .as_ref()
            .ok_or_else(|| {
                DomainError::new(
                    "VALIDATION_ERROR",
                    "Signal statistics require a project context",
                )
            })?
            .id;
        let data = self.timeline_frame_data(
            context,
            project,
            TimelineFrameInput {
                sequence_id: input.sequence_id.clone(),
                revision: input.revision,
                at: input.at,
            },
            FrameOutput::Statistics,
            cancel,
            #[cfg(test)]
            || {},
        )?;
        let unavailable = || {
            DomainError::new(
                "FRAME_UNAVAILABLE",
                "Signal statistics capture metadata is missing",
            )
        };
        let encoded = data.encoded.ok_or_else(unavailable)?;
        Ok(StatisticsResult {
            project_id: data.project_id,
            selection: input,
            interval: encoded.observation.interval,
            origin: encoded.observation.origin,
            original_source_pts: encoded.observation.original_source_pts,
            signal_profile: SignalProfile::MonitorRgb8ToBt709Limited,
            component_sha256: encoded.component_sha256,
            graph_sha256: encoded.graph_sha256,
            monitor_rgba_sha256: encoded.monitor_rgba_sha256.ok_or_else(unavailable)?,
            statistics: encoded.statistics.ok_or_else(unavailable)?,
        })
    }

    pub(in crate::runtime) fn timeline_scope(
        &self,
        context: &Context,
        request: &Request,
        input: ScopeRequest,
        cancel: CancellationToken,
    ) -> Result<ScopeResult> {
        let project = &request
            .project
            .as_ref()
            .ok_or_else(|| {
                DomainError::new(
                    "VALIDATION_ERROR",
                    "Signal scopes require a project context",
                )
            })?
            .id;
        let data = self.timeline_frame_data(
            context,
            project,
            TimelineFrameInput {
                sequence_id: input.sequence_id.clone(),
                revision: input.revision,
                at: input.at,
            },
            FrameOutput::Scope(input.kind),
            cancel,
            #[cfg(test)]
            || {},
        )?;
        let encoded = data.encoded.ok_or_else(|| {
            DomainError::new("FRAME_UNAVAILABLE", "Signal scope metadata is missing")
        })?;
        let monitor_rgba_sha256 = encoded.monitor_rgba_sha256.ok_or_else(|| {
            DomainError::new(
                "FRAME_UNAVAILABLE",
                "Signal scope input identity is missing",
            )
        })?;
        let (width, height) = input.kind.dimensions();
        let signal_profile = input.kind.signal_profile();
        Ok(ScopeResult {
            project_id: data.project_id,
            selection: input,
            interval: encoded.observation.interval,
            origin: encoded.observation.origin,
            original_source_pts: encoded.observation.original_source_pts,
            signal_profile,
            component_sha256: encoded.component_sha256,
            graph_sha256: encoded.graph_sha256,
            monitor_rgba_sha256,
            rgba_sha256: nw_domain::projects::hash(&data.bytes),
            width,
            height,
            rgba_base64: STANDARD.encode(data.bytes),
        })
    }
}
