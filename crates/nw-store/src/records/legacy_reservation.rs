//! Allocate a Legacy journal key without asserting publication or verified bytes.
use super::*;
use nw_domain::media_execution::{MAX_QUEUE, MEDIA_OUTPUT_ARTIFACT, MediaJobState, StoredJob};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reservation {
    legacy_publication_reservation: u8,
    root_id: String,
    pub(super) job_id: String,
    plan_hash: String,
    output: String,
}

pub(crate) enum Row {
    Reserved(Reservation),
    Fenced(Publication),
}

fn invalid(message: &str) -> DomainError {
    DomainError::new("INVALID_RECORD", message)
}

pub(crate) fn decode_row(raw: &[u8]) -> Result<Row> {
    let shape: Value = decode(raw)?;
    if shape.get("legacy_publication_reservation").is_some() {
        let reservation: Reservation = decode(raw)?;
        if reservation.legacy_publication_reservation != 1 {
            return Err(invalid("Unknown Legacy publication reservation version"));
        }
        Ok(Row::Reserved(reservation))
    } else {
        decode(raw).map(Row::Fenced)
    }
}

impl Reservation {
    pub(super) fn for_job(root: &str, job: &Job) -> Self {
        Self {
            legacy_publication_reservation: 1,
            root_id: root.into(),
            job_id: job.id.clone(),
            plan_hash: job.plan.hash.clone(),
            output: job.plan.output.clone(),
        }
    }

    fn matches_publication(&self, publication: &Publication) -> bool {
        publication.read_purpose_version == 1
            && publication.job_id == self.job_id
            && publication.output == self.output
            && publication.identity.path == self.output
            && !publication.verified.is_empty()
    }

    pub(super) fn retained_job(
        &self,
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
    ) -> Result<Job> {
        let root = table
            .get("meta/root")
            .map_err(storage)?
            .ok_or_else(|| invalid("Missing root for retained publication capacity"))?;
        let job = table
            .get(format!("job/{}", self.job_id).as_str())
            .map_err(storage)?
            .ok_or_else(|| invalid("Missing job for retained publication capacity"))?;
        let job = decode_job(job.value())?;
        let auth = table
            .get(format!("job-auth/{}", self.job_id).as_str())
            .map_err(storage)?
            .ok_or_else(|| invalid("Missing accepted authorization for publication capacity"))?;
        let auth: ExecutionAuthorization = decode(auth.value())?;
        if key != format!("publication/{}", job.id)
            || self.root_id.as_bytes() != root.value()
            || *self != Self::for_job(&self.root_id, &job)
            || auth.principal != job.creator
        {
            return Err(invalid(
                "Retained Legacy publication capacity identity differs",
            ));
        }
        Ok(job)
    }

    pub(crate) fn validate_pending(
        &self,
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
    ) -> Result<()> {
        if !legacy_can_publish(&self.retained_job(table, key)?.state) {
            return Err(invalid(
                "Publication capacity requires a pre-fence Legacy job",
            ));
        }
        Ok(())
    }

    pub(crate) fn validate_fenced(
        &self,
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
        publication: &Publication,
    ) -> Result<()> {
        let job = self.retained_job(table, key)?;
        let valid_state = if publication.published {
            job.state == JobState::Succeeded
                && job.artifact.as_ref() == Some(&publication.identity)
                && job.verification.as_deref() == Some(publication.verified.as_str())
        } else {
            matches!(
                job.state,
                JobState::Publishing | JobState::Interrupted | JobState::Failed
            )
        };
        if !valid_state || !self.matches_publication(publication) {
            return Err(invalid(
                "Restored Legacy journal differs from its reservation and job",
            ));
        }
        Ok(())
    }

    pub(crate) fn validate_retirement(
        &self,
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
    ) -> Result<()> {
        let state = self.retained_job(table, key)?.state;
        if !state.terminal() || state == JobState::Succeeded {
            return Err(invalid(
                "Unused publication capacity requires a nonpublishing terminal job",
            ));
        }
        Ok(())
    }
}

fn legacy_can_publish(state: &JobState) -> bool {
    matches!(
        state,
        JobState::Queued | JobState::Running | JobState::Verifying
    )
}

pub(super) fn reserve(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    root: &str,
    job: &Job,
) -> Result<()> {
    let key = format!("publication/{}", job.id);
    if table.get(key.as_str()).map_err(storage)?.is_some() {
        return Err(DomainError::new(
            "OBJECT_CONFLICT",
            "Legacy publication key already exists",
        ));
    }
    record_quota(table, &key)?;
    table
        .insert(
            key.as_str(),
            encode(&Reservation::for_job(root, job))?.as_slice(),
        )
        .map_err(storage)?;
    Ok(())
}

pub(super) fn authorize_fence(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    root: &str,
    job: &Job,
    publication: &Publication,
    key: &str,
) -> Result<()> {
    let Some(row) = table.get(key).map_err(storage)? else {
        return record_quota(table, key);
    };
    if let Row::Reserved(reservation) = decode_row(row.value())?
        && reservation == Reservation::for_job(root, job)
        && reservation.matches_publication(publication)
        && !publication.published
    {
        return Ok(());
    }
    Err(DomainError::new(
        "VERIFICATION_FAILED",
        "Occupied Legacy publication key does not reserve this fence",
    ))
}

pub(crate) fn retire(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    root: &str,
    job: &Job,
) -> Result<()> {
    if !job.state.terminal() || job.state == JobState::Succeeded {
        return Ok(());
    }
    legacy_cancel::retire_pending(table, root, job)?;
    let key = format!("publication/{}", job.id);
    let owns_unused_slot = table
        .get(key.as_str())
        .map_err(storage)?
        .is_some_and(|row| {
            matches!(decode_row(row.value()), Ok(Row::Reserved(reservation))
                if reservation == Reservation::for_job(root, job))
        });
    if owns_unused_slot {
        table.remove(key.as_str()).map_err(storage)?;
    }
    Ok(())
}

fn media_can_publish(state: MediaJobState) -> bool {
    matches!(
        state,
        MediaJobState::Queued
            | MediaJobState::Preparing
            | MediaJobState::Running
            | MediaJobState::Verifying
    )
}

// Run after the Legacy jobs and their rows have been written, before the same
// transaction creates its accepting receipt and advances the clock.
pub(super) fn preserve_earlier_headroom(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    root: &str,
) -> Result<()> {
    let clock_rows = u64::from(table.get("meta/clock").map_err(storage)?.is_none());
    let rows_with_receipt = table.len().map_err(storage)?.saturating_add(1 + clock_rows);
    let record_room = GENERATION_RECORD_LIMIT
        .checked_sub(rows_with_receipt)
        .ok_or_else(|| {
            DomainError::new("RESOURCE_LIMIT", "Generation record headroom exhausted")
        })?;
    let mut journal_count = 0;
    for entry in table.range("publication/"..).map_err(storage)? {
        let (key, _) = entry.map_err(storage)?;
        if !key.value().starts_with("publication/") {
            break;
        }
        journal_count += 1;
    }
    let journal_room = PUBLICATION_RECORD_LIMIT.saturating_sub(journal_count);
    let available = record_room.min(journal_room as u64);
    if available >= MAX_QUEUE as u64 {
        return Ok(());
    }

    let mut needed = 0;
    crate::media_execution::visit_pending_jobs(table, |id, job| {
        if job.id() != id {
            return Err(invalid("Pending job key and identity differ"));
        }
        let key = match job {
            StoredJob::Legacy(job)
                if legacy_can_publish(&job.state)
                    && !legacy_cancel::is_active(table, root, &job)? =>
            {
                format!("publication/{id}")
            }
            StoredJob::MediaV1(job)
                if media_can_publish(job.state)
                    && table
                        .get(format!("cancel/{id}").as_str())
                        .map_err(storage)?
                        .is_none() =>
            {
                format!("publication/{id}/{MEDIA_OUTPUT_ARTIFACT}")
            }
            StoredJob::MediaV2(job) if media_can_publish(job.state) => {
                format!("publication/{id}/{MEDIA_OUTPUT_ARTIFACT}")
            }
            _ => return Ok(()),
        };
        if table.get(key.as_str()).map_err(storage)?.is_none() {
            needed += 1;
            if needed > available {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Earlier accepted jobs still need publication journal headroom",
                ));
            }
        }
        Ok(())
    })
}
