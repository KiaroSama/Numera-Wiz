//! The owner admits configured audio selection and persists its reviewed copy plan.
use super::*;
use nw_domain::config_import::{PlanInput, audio_policy::ConfiguredAudioMode};

impl Service {
    fn require_configured_audio_review(&self, context: &Context) -> Result<()> {
        if let Some(policy) = self.policy(context)? {
            for command in ["jobs.plan", "streams.clean", "media.analyze.audio_tracks"] {
                if !policy.allows_command(command) {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        format!("Configured audio review requires current {command} access"),
                    ));
                }
            }
        }
        Ok(())
    }

    pub(super) fn review_configured_audio(
        &self,
        context: &Context,
        request_id: &str,
        input: PlanInput,
        mode: ConfiguredAudioMode,
        cancel: CancellationToken,
    ) -> Result<Response> {
        self.require_configured_audio_review(context)?;
        let (declared, output) = input.job_document.configured_audio_paths()?;
        let key = named("asset", &input.asset_id)?;
        let (asset, record_sha256) = self
            .store
            .registered_asset_record(&key)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &asset.id, &asset.creator)?;
        let path = self.path(context, declared, false)?;
        if path != Path::new(&asset.identity.path) {
            return Err(DomainError::new(
                "JOB_SOURCE_MISMATCH",
                "The configuration input must match its registered original",
            )
            .field("job_document.settings.input_path"));
        }
        let output = self.path(context, output, true)?;
        let stamp = files::SourceStamp::capture_resolved(&path)?;
        let object = asset.source_object.as_ref().ok_or_else(|| {
            DomainError::new(
                "INPUT_DENIED",
                "The registered original needs a native identity",
            )
        })?;
        stamp.require_object(object)?;
        let _capacity = self.batch_preflights.try_acquire().map_err(|_| {
            DomainError::new(
                "RESOURCE_LIMIT",
                "Configured audio analysis capacity is busy",
            )
        })?;
        #[cfg(test)]
        self.preflight_started();
        let (ordinals, stamp) = tokio::runtime::Handle::current().block_on(
            self.engine()?
                .configured_audio_ordinals(&asset, stamp, mode, cancel.clone()),
        )?;
        let length =
            asset.identity.bytes.parse::<u64>().map_err(|_| {
                DomainError::new("INVALID_IDENTITY", "Original source size is invalid")
            })?;
        if stamp.identity_with_limit(&cancel, length)? != asset.identity {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered source changed before copy planning",
            ));
        }
        let intent = input
            .job_document
            .configured_audio_intent(&asset.probe.streams, ordinals)?;

        let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        self.require_configured_audio_review(context)?;
        let (_, latest_sha256) = self
            .store
            .registered_asset_record(&key)?
            .ok_or_else(DomainError::object_not_found)?;
        if latest_sha256 != record_sha256 || self.path(context, declared, false)? != path {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered original changed during configured audio planning",
            ));
        }
        stamp.revalidate()?;
        let now = self.clock.now()?;
        let plan = self.prepare_captured_copy(
            context,
            asset,
            &files::path_text(&output)?,
            Default::default(),
            |engine, asset, output| {
                engine.clean_plan_with_file_times_at(
                    asset,
                    output,
                    &intent,
                    nw_domain::file_times::FileTimeRequest::default(),
                    &context.principal,
                    now,
                )
            },
        )?;
        stamp.revalidate()?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Configured audio review cancelled before acceptance",
            ));
        }
        let response =
            Response::success(request_id, value(&self.plan_review(context, &plan)?)?).bounded();
        if response.ok {
            self.store.put(&named("plan", &plan.id)?, &plan)?;
        }
        Ok(response)
    }
}
