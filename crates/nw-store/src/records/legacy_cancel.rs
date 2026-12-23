//! Reserve the first authorized Legacy cancellation without creating a receipt early.
mod restoration;

use super::legacy_reservation::{self, Reservation, Row};
use super::*;
pub(crate) use restoration::{
    validate_changed, validate_publication_removal, validate_removed, validate_transition,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    key: String,
    digest: String,
    batch_id: Option<String>,
}

impl Link {
    fn confirms_result(&self, id: &str, result: &Value) -> bool {
        let names_cancelled_job = |body: &Value| {
            body["job_id"].as_str() == Some(id) && body["cancel_requested"].as_bool() == Some(true)
        };
        match &self.batch_id {
            None => names_cancelled_job(result),
            Some(batch) => {
                result["batch_id"].as_str() == Some(batch.as_str())
                    && result["members"].as_array().is_some_and(|members| {
                        let mut matches = members
                            .iter()
                            .filter(|item| item["job_id"].as_str() == Some(id));
                        members.len() <= nw_domain::batches::MAX_BATCH_ITEMS
                            && matches.next().is_some_and(names_cancelled_job)
                            && matches.next().is_none()
                    })
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    legacy_cancel_version: u8,
    binding: Reservation,
    receipt: Option<Link>,
}

enum Fact {
    Historical,
    Reserved(Marker),
    Active(Marker),
}

#[derive(Clone, Copy)]
pub(super) struct ReceiptContext<'a> {
    pub(super) key: &'a str,
    pub(super) digest: &'a str,
}

fn invalid(message: &str) -> DomainError {
    DomainError::new("INVALID_RECORD", message)
}

fn decode_fact(raw: &[u8]) -> Result<Fact> {
    if let Ok(value) = decode::<bool>(raw) {
        return if value {
            Ok(Fact::Historical)
        } else {
            Err(invalid("A historical cancellation fact cannot be false"))
        };
    }
    let marker: Marker = decode(raw)?;
    if marker.legacy_cancel_version != 1 {
        return Err(invalid("Unknown Legacy cancellation marker version"));
    }
    if marker.receipt.is_some() {
        Ok(Fact::Active(marker))
    } else {
        Ok(Fact::Reserved(marker))
    }
}

fn find(table: &impl ReadableTable<&'static str, &'static [u8]>, id: &str) -> Result<Option<Fact>> {
    table
        .get(format!("cancel/{id}").as_str())
        .map_err(storage)?
        .map(|row| decode_fact(row.value()))
        .transpose()
}

fn require_journal_slot(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    binding: &Reservation,
) -> Result<()> {
    let row = table
        .get(format!("publication/{}", binding.job_id).as_str())
        .map_err(storage)?
        .ok_or_else(|| invalid("Reserved Legacy cancellation has no paid publication record"))?;
    if !matches!(legacy_reservation::decode_row(row.value())?, Row::Reserved(found) if found == *binding)
    {
        return Err(invalid(
            "Reserved Legacy cancellation has a different publication record",
        ));
    }
    Ok(())
}

fn check_job(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    marker: &Marker,
    root: &str,
    job: &Job,
) -> Result<()> {
    if marker.binding != Reservation::for_job(root, job) {
        return Err(invalid(
            "Legacy cancellation marker belongs to a different job",
        ));
    }
    if marker.receipt.is_none() {
        require_journal_slot(table, &marker.binding)?;
    }
    Ok(())
}

pub(super) fn pending_count(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
) -> Result<usize> {
    let mut count = 0;
    for row in table.range("cancel/"..).map_err(storage)? {
        let (key, raw) = row.map_err(storage)?;
        if !key.value().starts_with("cancel/") {
            break;
        }
        if matches!(decode_fact(raw.value())?, Fact::Reserved(_)) {
            count += 1;
        }
    }
    Ok(count)
}

pub(super) fn reserve(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    root: &str,
    job: &Job,
) -> Result<()> {
    let key = format!("cancel/{}", job.id);
    if table.get(key.as_str()).map_err(storage)?.is_some() {
        return Err(DomainError::new(
            "OBJECT_CONFLICT",
            "Legacy cancellation marker already exists",
        ));
    }
    record_quota(table, &key)?;
    let marker = Marker {
        legacy_cancel_version: 1,
        binding: Reservation::for_job(root, job),
        receipt: None,
    };
    require_journal_slot(table, &marker.binding)?;
    table
        .insert(key.as_str(), encode(&marker)?.as_slice())
        .map_err(storage)?;
    Ok(())
}

pub(super) fn is_active(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    root: &str,
    job: &Job,
) -> Result<bool> {
    match find(table, &job.id)? {
        Some(Fact::Historical) => Ok(true),
        Some(Fact::Reserved(marker)) => {
            check_job(table, &marker, root, job)?;
            Ok(false)
        }
        Some(Fact::Active(marker)) => {
            check_job(table, &marker, root, job)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

pub(super) fn retire_pending(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    root: &str,
    job: &Job,
) -> Result<()> {
    if let Some(Fact::Reserved(marker)) = find(table, &job.id)? {
        check_job(table, &marker, root, job)?;
        table
            .remove(format!("cancel/{}", job.id).as_str())
            .map_err(storage)?;
    }
    Ok(())
}

pub(super) fn accept(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    root: &str,
    job: &Job,
    receipt: ReceiptContext<'_>,
    batch_id: Option<&str>,
    result: &Value,
) -> Result<()> {
    let key = format!("cancel/{}", job.id);
    match find(table, &job.id)? {
        Some(Fact::Reserved(mut marker)) => {
            check_job(table, &marker, root, job)?;
            let link = Link {
                key: receipt.key.into(),
                digest: receipt.digest.into(),
                batch_id: batch_id.map(str::to_owned),
            };
            if !link.confirms_result(&job.id, result) {
                return Err(invalid(
                    "Cancellation receipt result differs from its reserved job",
                ));
            }
            marker.receipt = Some(link);
            table
                .insert(key.as_str(), encode(&marker)?.as_slice())
                .map_err(storage)?;
            // The committed cancellation now forbids the exact unpublished fence.
            table
                .remove(format!("publication/{}", job.id).as_str())
                .map_err(storage)?;
        }
        Some(Fact::Active(marker)) => check_job(table, &marker, root, job)?,
        Some(Fact::Historical) => {}
        None => {
            record_quota(table, &key)?;
            table
                .insert(key.as_str(), b"true".as_slice())
                .map_err(storage)?;
        }
    }
    Ok(())
}

impl Store {
    pub fn cancel_legacy_job_with_clock(
        &self,
        principal: &str,
        request: &Request,
        id: &str,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Response> {
        if request.command.id != "jobs.cancel" {
            return Err(DomainError::new(
                "INVALID_ACCEPTANCE",
                "Expected a Legacy cancellation request",
            ));
        }
        self.commit_with_receipt_context(principal, request, clock, |table, _now, receipt| {
            let input: nw_domain::commands::IdInput =
                nw_domain::commands::parse(request.params.clone())?;
            if input.id != id {
                return Err(invalid("Legacy cancellation target differs"));
            }
            let key = format!("job/{id}");
            let mut job = {
                let raw = table
                    .get(key.as_str())
                    .map_err(storage)?
                    .ok_or_else(DomainError::object_not_found)?;
                decode_job(raw.value())?
            };
            if job.id != id {
                return Err(invalid("Legacy cancellation key and job identity differ"));
            }
            if job.state == JobState::Publishing {
                return Err(DomainError::new(
                    "CANCELLATION_TOO_LATE",
                    "The durable publication fence has committed",
                ));
            }
            let requested = !job.state.terminal();
            let queued = job.state == JobState::Queued;
            let state = if queued {
                JobState::Cancelled
            } else {
                job.state.clone()
            };
            let result =
                serde_json::json!({"job_id":job.id,"state":state,"cancel_requested":requested});
            if requested {
                accept(table, self.root_id(), &job, receipt, None, &result)?;
            }
            if queued {
                job.state = state;
                table
                    .insert(key.as_str(), encode(&job)?.as_slice())
                    .map_err(storage)?;
            }
            Ok(result)
        })
    }
}
