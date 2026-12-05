//! Fence legacy publication against its exact accepted output.
use super::*;

impl Store {
    pub fn publication_fence(&self, publication: &Publication) -> Result<()> {
        let write = self.db.begin_write().map_err(storage)?;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            if crate::media_execution::publication_fence(&mut table, self.root_id(), publication)? {
                drop(table);
                return write.commit().map_err(storage);
            }
            let id = &publication.job_id;
            let key = format!("job/{id}");
            let mut job: Job = {
                let value = table
                    .get(key.as_str())
                    .map_err(storage)?
                    .ok_or_else(DomainError::object_not_found)?;
                decode_job(value.value())?
            };
            if job.plan.schema_version == 2
                && nw_domain::plans::validate_requirements(&job.plan)?.data_root != self.root_id()
            {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Publication plan belongs to another data root",
                ));
            }
            if job.state != JobState::Verifying {
                return Err(DomainError::new(
                    "STALE_JOB_STATE",
                    "Publication requires verified execution",
                ));
            }
            if legacy_cancel::is_active(&table, self.root_id(), &job)? {
                return Err(DomainError::new(
                    "CANCELLED",
                    "Cancellation committed before publication fence",
                ));
            }
            let authorization: ExecutionAuthorization = {
                let value = table
                    .get(format!("job-auth/{id}").as_str())
                    .map_err(storage)?
                    .ok_or_else(|| {
                        DomainError::new("PERMISSION_DENIED", "Execution authorization missing")
                    })?;
                decode(value.value())?
            };
            if let Some(name) = &authorization.profile {
                let profile: AccessProfile = {
                    let value = table
                        .get(format!("profile/{name}").as_str())
                        .map_err(storage)?
                        .ok_or_else(|| {
                            DomainError::new("PERMISSION_DENIED", "Execution profile missing")
                        })?;
                    decode(value.value())?
                };
                execution_policy(&profile, &authorization, &job)?;
            }
            if publication.output != job.plan.output || publication.identity.path != job.plan.output
            {
                return Err(DomainError::new(
                    "VERIFICATION_FAILED",
                    "Publication paths differ from the accepted output",
                ));
            }
            let fence = format!("publication/{id}");
            legacy_reservation::authorize_fence(&table, self.root_id(), &job, publication, &fence)?;
            legacy_cancel::retire_pending(&mut table, self.root_id(), &job)?;
            job.state = JobState::Publishing;
            table
                .insert(key.as_str(), encode(&job)?.as_slice())
                .map_err(storage)?;
            table
                .insert(fence.as_str(), encode(publication)?.as_slice())
                .map_err(storage)?;
        }
        write.commit().map_err(storage)
    }
}
