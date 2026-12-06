//! Fence legacy publication against its exact accepted output.
use super::*;
use nw_domain::plans::ReviewedReplacement;

/// A one-shot receipt for an exact reviewed replacement committed by the store.
#[must_use]
pub struct ReviewedReplacementFence {
    publication: Publication,
    plan_sha256: String,
    target: ReviewedReplacement,
}

pub(super) fn invalid_replacement_fence() -> DomainError {
    DomainError::new(
        "PUBLICATION_UNCONFIRMED",
        "Reviewed replacement fence differs from the accepted plan or staging proof",
    )
}

impl ReviewedReplacementFence {
    pub fn require(
        self,
        publication: &Publication,
        plan_sha256: &str,
        target: &ReviewedReplacement,
    ) -> Result<()> {
        if self.publication != *publication
            || self.plan_sha256 != plan_sha256
            || self.target != *target
        {
            return Err(invalid_replacement_fence());
        }
        Ok(())
    }
}

pub(super) fn validate_reviewed_fence(
    job: &Job,
    publication: &Publication,
    plan_sha256: &str,
    target: &ReviewedReplacement,
) -> Result<()> {
    let intent = job
        .owned_staging
        .as_ref()
        .ok_or_else(invalid_replacement_fence)?;
    let staging = Path::new(&intent.directory);
    let output = Path::new(&publication.output);
    let valid_workspace = staging
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(".numera-job-"))
        .is_some_and(|id| Uuid::parse_str(id).is_ok());
    if job.plan.hash != plan_sha256
        || job.plan.reviewed_output_replacement() != Some(target)
        || job.id != publication.job_id
        || intent.job_id != job.id
        || publication.published
        || publication.read_purpose_version != 1
        || publication.verified.is_empty()
        || staging.parent() != output.parent()
        || !valid_workspace
        || Path::new(&intent.payload) != staging.join("payload.mkv")
        || !crate::media_execution::valid_publication_proof_path(
            Path::new(&publication.proof),
            staging,
        )
    {
        return Err(invalid_replacement_fence());
    }
    Ok(())
}

impl Store {
    pub fn publication_fence(&self, publication: &Publication) -> Result<()> {
        self.commit_legacy_publication(publication, None)
    }

    pub fn reviewed_replacement_fence(
        &self,
        publication: &Publication,
        plan_sha256: &str,
        target: &ReviewedReplacement,
    ) -> Result<ReviewedReplacementFence> {
        self.commit_legacy_publication(publication, Some((plan_sha256, target)))?;
        Ok(ReviewedReplacementFence {
            publication: publication.clone(),
            plan_sha256: plan_sha256.to_owned(),
            target: target.clone(),
        })
    }

    fn commit_legacy_publication(
        &self,
        publication: &Publication,
        replacement: Option<(&str, &ReviewedReplacement)>,
    ) -> Result<()> {
        let write = self.db.begin_write().map_err(storage)?;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            if replacement.is_none()
                && crate::media_execution::publication_fence(
                    &mut table,
                    self.root_id(),
                    publication,
                )?
            {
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
            match replacement {
                Some((plan_sha256, target)) => {
                    validate_reviewed_fence(&job, publication, plan_sha256, target)?;
                }
                None if job.plan.reviewed_output_replacement().is_some() => {
                    return Err(invalid_replacement_fence());
                }
                None => {}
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
