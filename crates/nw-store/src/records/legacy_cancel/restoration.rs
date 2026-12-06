//! Verify the exact outcome across protected restored-generation snapshots.
use super::*;

impl Marker {
    fn validate_key(&self, key: &str) -> Result<()> {
        if key != format!("cancel/{}", self.binding.job_id) {
            return Err(invalid("Restored Legacy cancellation key differs"));
        }
        Ok(())
    }

    fn validate_pending(
        &self,
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
    ) -> Result<()> {
        self.validate_key(key)?;
        self.binding
            .validate_pending(table, &self.publication_key())?;
        require_journal_slot(table, &self.binding)
    }

    fn publication_key(&self) -> String {
        format!("publication/{}", self.binding.job_id)
    }

    fn validate_active(
        &self,
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
    ) -> Result<()> {
        self.validate_key(key)?;
        let publication_key = self.publication_key();
        let job = self.binding.retained_job(table, &publication_key)?;
        if matches!(
            job.state,
            JobState::Queued | JobState::Publishing | JobState::Succeeded
        ) || table
            .get(publication_key.as_str())
            .map_err(storage)?
            .is_some()
        {
            return Err(invalid(
                "Restored cancellation conflicts with Legacy job or publication state",
            ));
        }
        let link = self
            .receipt
            .as_ref()
            .ok_or_else(|| invalid("Restored cancellation has no receipt link"))?;
        let hash = link
            .key
            .strip_prefix("receipt/")
            .ok_or_else(|| invalid("Restored cancellation receipt key is invalid"))?;
        nw_domain::media_execution::hash(hash)?;
        nw_domain::media_execution::hash(&link.digest)?;
        let row = table
            .get(link.key.as_str())
            .map_err(storage)?
            .ok_or_else(|| invalid("Restored cancellation receipt is missing"))?;
        let receipt: Receipt = decode(row.value())?;
        if receipt.digest != link.digest
            || !receipt.response.ok
            || receipt.response.error.is_some()
            || receipt
                .response
                .receipt_id
                .as_ref()
                .is_none_or(|id| Uuid::parse_str(id).is_err())
            || !receipt
                .response
                .result
                .as_ref()
                .is_some_and(|result| link.confirms_result(&job.id, result))
        {
            return Err(invalid("Restored Legacy cancellation receipt differs"));
        }
        Ok(())
    }
}

pub(crate) fn validate_changed(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    raw: &[u8],
) -> Result<()> {
    match decode_fact(raw)? {
        Fact::Historical => Ok(()),
        Fact::Reserved(marker) => marker.validate_pending(table, key),
        Fact::Active(marker) => marker.validate_active(table, key),
    }
}

pub(crate) fn validate_transition(
    before: &impl ReadableTable<&'static str, &'static [u8]>,
    current: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    old: &[u8],
    new: &[u8],
) -> Result<()> {
    let (Fact::Reserved(old), Fact::Active(new)) = (decode_fact(old)?, decode_fact(new)?) else {
        return Err(invalid("A committed Legacy cancellation fact is immutable"));
    };
    if old.binding != new.binding {
        return Err(invalid("Restored cancellation changed its reserved job"));
    }
    old.validate_pending(before, key)?;
    new.validate_active(current, key)
}

pub(crate) fn validate_removed(
    before: &impl ReadableTable<&'static str, &'static [u8]>,
    current: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    raw: &[u8],
) -> Result<()> {
    let Fact::Reserved(marker) = decode_fact(raw)? else {
        return Err(invalid(
            "A committed Legacy cancellation fact cannot be removed",
        ));
    };
    marker.validate_pending(before, key)?;
    let publication_key = marker.publication_key();
    match current.get(publication_key.as_str()).map_err(storage)? {
        Some(row) => {
            let Row::Fenced(publication) = legacy_reservation::decode_row(row.value())? else {
                return Err(invalid(
                    "Restored unused cancellation is still bound to a pending publication",
                ));
            };
            marker
                .binding
                .validate_fenced(current, &publication_key, &publication)
        }
        None => marker
            .binding
            .validate_retirement(current, &publication_key),
    }
}

pub(crate) fn validate_publication_removal(
    before: &impl ReadableTable<&'static str, &'static [u8]>,
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    reservation: &Reservation,
) -> Result<()> {
    match find(table, &reservation.job_id)? {
        Some(Fact::Active(marker)) if marker.binding == *reservation => {
            let Some(Fact::Reserved(old)) = find(before, &reservation.job_id)? else {
                return Err(invalid(
                    "Removed publication has no preceding cancellation reservation",
                ));
            };
            let cancel_key = format!("cancel/{}", reservation.job_id);
            if old.binding != *reservation {
                return Err(invalid(
                    "Removed publication belongs to a different cancellation reservation",
                ));
            }
            old.validate_pending(before, &cancel_key)?;
            marker.validate_active(table, &cancel_key)
        }
        Some(Fact::Reserved(_)) | Some(Fact::Active(_)) => Err(invalid(
            "Restored cancellation differs from its removed publication reservation",
        )),
        None | Some(Fact::Historical) => reservation.validate_retirement(table, key),
    }
}
