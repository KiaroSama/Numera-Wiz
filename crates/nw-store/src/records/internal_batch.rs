//! Internal records share quota checks and the selected transaction lane.
use super::*;
use std::time::Instant;

impl Store {
    /// Begin committing an owner credential only before its request deadline.
    pub fn put_credential_before(
        &self,
        key: &str,
        value: &impl Serialize,
        expires: Instant,
    ) -> Result<()> {
        if !key.starts_with("credential/") {
            return Err(DomainError::new(
                "INVALID_RECORD",
                "Timed credential writes require a credential record key",
            ));
        }
        self.write_internal_batch(
            &[(key.into(), serde_json::to_value(value).map_err(storage)?)],
            1,
            Some(expires),
        )
    }

    pub(super) fn write_internal_batch(
        &self,
        records: &[(String, Value)],
        limit: usize,
        expires: Option<Instant>,
    ) -> Result<()> {
        if records.len() > limit {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Transaction record budget exceeded",
            ));
        }
        let check_deadline = || {
            if expires.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(DomainError::new(
                    "REQUEST_TIMEOUT",
                    "Bounded request deadline exceeded",
                ));
            }
            Ok(())
        };
        let write = if records
            .iter()
            .all(|(key, _)| key.starts_with("credential/"))
        {
            self.db.begin_control_write()
        } else {
            self.db.begin_write()
        }
        .map_err(storage)?;
        check_deadline()?;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            for (key, value) in records {
                valid_key(key)?;
                record_quota(&table, key)?;
                table
                    .insert(key.as_str(), encode(value)?.as_slice())
                    .map_err(storage)?;
            }
        }
        // Expiry drops the uncommitted transaction. An admitted commit must settle.
        check_deadline()?;
        write.commit().map_err(storage)
    }
}
