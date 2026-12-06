//! Match MediaV1 restoration deltas against the original accepted job.
use super::{job_key, media_job, payload, valid_publication_proof_path};
use crate::{check_record_decode_size, decode, storage};
use nw_domain::{
    DomainError, Result,
    access::{ExecutionAuthorization, Publication},
    media_execution::{
        self as domain, MEDIA_OUTPUT_ARTIFACT, MediaArtifactState, MediaJobState, MediaJobV1,
        StoredJobKind,
    },
};
use redb::ReadableTable;
use std::path::Path;

fn refused(message: &str) -> DomainError {
    DomainError::new("RESTORATION_REFUSED", message)
}

fn publication_key(id: &str) -> String {
    format!("publication/{id}/{MEDIA_OUTPUT_ARTIFACT}")
}

fn accepted_job(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<MediaJobV1> {
    let job = media_job(table, id)?;
    let accepted = payload(table, id)?;
    let plan = job.validate_payload(&accepted)?;
    let stored_plan = table
        .get(format!("plan/{}", job.plan_id).as_str())
        .map_err(storage)?
        .ok_or_else(|| refused("MediaV1 job provenance differs"))?;
    let stored_plan =
        domain::decode_plan(std::str::from_utf8(stored_plan.value()).map_err(storage)?)?;
    let auth = table
        .get(format!("job-auth/{id}").as_str())
        .map_err(storage)?
        .ok_or_else(|| refused("MediaV1 job provenance differs"))?;
    let auth: ExecutionAuthorization = decode(auth.value())?;
    let root = table
        .get("meta/root")
        .map_err(storage)?
        .ok_or_else(|| refused("MediaV1 job provenance differs"))?;
    if job.id != id
        || stored_plan.id != plan.id
        || stored_plan.hash != plan.hash
        || auth.principal != job.creator
        || root.value() != plan.payload.root_id.as_bytes()
    {
        return Err(refused("MediaV1 job provenance differs"));
    }
    Ok(job)
}

pub(crate) fn retained_job_kind(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<StoredJobKind> {
    let row = table
        .get(job_key(id)?.as_str())
        .map_err(storage)?
        .ok_or_else(|| refused("Publication has no retained job"))?;
    check_record_decode_size(row.value())?;
    domain::stored_job_kind(row.value())
}

fn check_publication(job: &MediaJobV1, key: &str, publication: &Publication) -> Result<()> {
    let outcome_matches = if publication.published {
        job.state == MediaJobState::Succeeded && job.artifact.state == MediaArtifactState::Published
    } else {
        matches!(
            job.state,
            MediaJobState::Publishing | MediaJobState::Interrupted
        ) && job.artifact.state == MediaArtifactState::Publishing
    };
    if !outcome_matches
        || key != publication_key(&job.id)
        || publication.read_purpose_version != 1
        || publication.job_id != job.id
        || publication.output != job.output.output
        || publication.identity.path != publication.output
        || job.owned_staging.as_ref().is_none_or(|staging| {
            staging.job_id != job.id
                || !valid_publication_proof_path(
                    Path::new(&publication.proof),
                    Path::new(&staging.directory),
                )
        })
        || job.artifact.identity.as_ref() != Some(&publication.identity)
        || job.artifact.verification.as_deref() != Some(publication.verified.as_str())
        || publication.verified.is_empty()
        || domain::exact(&publication.identity.bytes)?
            > domain::exact(&job.resources.maximum_output_bytes)?
    {
        return Err(refused(
            "MediaV1 publication differs from its accepted artifact",
        ));
    }
    domain::hash(&publication.identity.sha256)
}

fn check_fence(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    job: &MediaJobV1,
) -> Result<()> {
    let key = publication_key(&job.id);
    if let Some(row) = table.get(key.as_str()).map_err(storage)? {
        return check_publication(job, &key, &decode(row.value())?);
    }
    if matches!(
        job.state,
        MediaJobState::Publishing | MediaJobState::Succeeded
    ) || matches!(
        job.artifact.state,
        MediaArtifactState::Publishing | MediaArtifactState::Published
    ) {
        return Err(refused("MediaV1 job lost its retained publication"));
    }
    Ok(())
}

pub(crate) fn validate_publication(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    publication: &Publication,
) -> Result<()> {
    check_publication(&accepted_job(table, &publication.job_id)?, key, publication)
}

pub(crate) fn validate_job(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<()> {
    check_fence(table, &accepted_job(table, id)?)
}

// Restoration can skip intermediate commits, but it cannot reverse a durable lifecycle edge.
fn reachable(old: MediaJobState, new: MediaJobState) -> bool {
    use MediaJobState::*;
    match old {
        Queued => true,
        Preparing => new != Queued,
        Running => !matches!(new, Queued | Preparing),
        Verifying => !matches!(new, Queued | Preparing | Running),
        Cancelling => matches!(new, Cancelling | Cancelled | Failed | Interrupted),
        Publishing => matches!(new, Publishing | Succeeded | Interrupted),
        Succeeded | Failed | Cancelled | Interrupted => false,
    }
}

fn advanced_job(
    before: &impl ReadableTable<&'static str, &'static [u8]>,
    current: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<MediaJobV1> {
    let old = accepted_job(before, id)?;
    let new = accepted_job(current, id)?;
    if !reachable(old.state, new.state)
        || domain::exact(&new.revision)? <= domain::exact(&old.revision)?
        || old.creator != new.creator
        || old.plan_id != new.plan_id
        || old.plan_hash != new.plan_hash
        || old.payload_sha256 != new.payload_sha256
        || old.accepted_at != new.accepted_at
        || old.queue_ticket != new.queue_ticket
        || old.output != new.output
        || old.resources != new.resources
    {
        return Err(refused(
            "Restored MediaV1 job changed its acceptance or regressed",
        ));
    }
    check_fence(before, &old)?;
    check_fence(current, &new)?;
    Ok(new)
}

pub(crate) fn validate_job_transition(
    before: &impl ReadableTable<&'static str, &'static [u8]>,
    current: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
    old: &[u8],
    new: &[u8],
) -> Result<bool> {
    check_record_decode_size(old)?;
    check_record_decode_size(new)?;
    match (domain::stored_job_kind(old)?, domain::stored_job_kind(new)?) {
        (StoredJobKind::Legacy, StoredJobKind::Legacy) => Ok(false),
        (StoredJobKind::MediaV1, StoredJobKind::MediaV1) => {
            advanced_job(before, current, id)?;
            Ok(true)
        }
        _ => Err(refused(
            "Restored job envelope changed or exceeds the MediaV1 floor",
        )),
    }
}

pub(crate) fn validate_queue_removal(
    before: &impl ReadableTable<&'static str, &'static [u8]>,
    current: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<()> {
    // accepted_job validates the old active ticket and the current terminal absence.
    if !advanced_job(before, current, id)?.state.terminal() {
        return Err(refused("Active MediaV1 job lost its accepted queue fact"));
    }
    Ok(())
}

#[cfg(test)]
mod cases;

#[cfg(test)]
pub(crate) use cases::exercise_media_v1_continuity;
