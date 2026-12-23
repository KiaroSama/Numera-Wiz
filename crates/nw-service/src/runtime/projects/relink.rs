//! Verify relink candidates with the same held-source authority as project placement.
use super::*;

impl Service {
    pub(in crate::runtime) fn project_relink_review(
        &self,
        context: &Context,
        request: &Request,
        input: domain::relink::ReviewInput,
        cancel: &CancellationToken,
    ) -> Result<domain::relink::Review> {
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Relink review requires a project"))?;
        let _permit = self
            .batch_preflights
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                domain::limit("Relink source preflight capacity is busy; retry this request")
            })?;
        let (binding, source) =
            self.relink_candidate(context, &project.id, ObjectAction::Read, &input, cancel)?;
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        let result = domain::relink::review(&read, &input, &binding, &source.record_hash)?;
        drop(read);
        let guard = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|profile| !profile.allows_command(domain::relink::REVIEW))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Relink review authority was revoked during preflight",
            ));
        }
        if cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Relink review cancelled"));
        }
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        if current.header().revision != input.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "The project changed during relink review",
            ));
        }
        self.object(context, &source.asset.id, &source.asset.creator)?;
        let path = Path::new(&source.asset.identity.path);
        if self.path(context, path, false)? != path {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Candidate path changed during relink review",
            ));
        }
        let (_, record_hash) = self
            .store
            .registered_asset_record(&named("asset", &source.asset.id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        if record_hash != source.record_hash {
            return Err(DomainError::new(
                "STALE_RELINK_REVIEW",
                "The candidate record changed during relink review",
            ));
        }
        source.stamp.revalidate()?;
        drop(guard);
        Ok(result)
    }

    pub(super) fn relink_candidate(
        &self,
        context: &Context,
        project: &str,
        action: ObjectAction,
        input: &domain::relink::ReviewInput,
        cancel: &CancellationToken,
    ) -> Result<(SourceBinding, HeldSource)> {
        input.validate()?;
        let read = self.read_project(context, project, action)?;
        if read.header().revision != input.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "The project changed before candidate preflight",
            ));
        }
        let stream_index = domain::relink::stream_index(&read, &input.source_id)?;
        drop(read);
        self.registered_project_source(context, &input.candidate_asset_id, stream_index, cancel)
    }
}
