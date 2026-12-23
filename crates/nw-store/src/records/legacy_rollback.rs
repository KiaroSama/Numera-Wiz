//! Bind a Linux prelink rollback to its original Legacy publication row.
use super::*;

const INTENT: &str = "reviewed_rollback_intent";

pub(crate) fn reject_restored_rollback(raw: &[u8]) -> Result<()> {
    let value: Value = decode(raw)?;
    if value.get(INTENT).is_some() {
        return Err(DomainError::new(
            "RESTORATION_REFUSED",
            "Restoration cannot import or change a reviewed rollback intent",
        ));
    }
    Ok(())
}

pub(super) fn publishable(raw: &[u8]) -> Result<Publication> {
    let value: Value = decode(raw)?;
    if value.get(INTENT).is_some() {
        return Err(DomainError::new(
            "PUBLICATION_UNCONFIRMED",
            "A reviewed rollback intent cannot become a successful publication",
        ));
    }
    serde_json::from_value(value).map_err(storage)
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::records::legacy_fence::{invalid_replacement_fence, validate_reviewed_fence};
    use nw_domain::{plans::ReviewedReplacement, records::NativeObjectIdentity};

    #[derive(PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Intent {
        version: u8,
        root: String,
        plan_sha256: String,
        target: ReviewedReplacement,
        staged: NativeObjectIdentity,
    }

    #[derive(Serialize, Deserialize)]
    struct Row {
        #[serde(flatten)]
        publication: Publication,
        reviewed_rollback_intent: Option<Intent>,
    }

    fn row(
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        publication: &Publication,
    ) -> Result<Row> {
        let journal = table
            .get(format!("publication/{}", publication.job_id).as_str())
            .map_err(storage)?
            .ok_or_else(invalid_replacement_fence)?;
        let shape: Value = decode(journal.value())?;
        if shape.get(INTENT).is_some_and(Value::is_null) {
            return Err(invalid_replacement_fence());
        }
        let retained: Row = serde_json::from_value(shape).map_err(storage)?;
        if retained.publication != *publication {
            return Err(invalid_replacement_fence());
        }
        Ok(retained)
    }

    fn pending_job(
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        root_id: &str,
        publication: &Publication,
        plan_sha256: &str,
        target: &ReviewedReplacement,
    ) -> Result<Job> {
        let stored = table
            .get(format!("job/{}", publication.job_id).as_str())
            .map_err(storage)?
            .ok_or_else(invalid_replacement_fence)?;
        let job = decode_job(stored.value())?;
        validate_reviewed_fence(&job, publication, plan_sha256, target)?;
        if job.state != JobState::Publishing
            || job.artifact.is_some()
            || job.verification.is_some()
            || nw_domain::plans::validate_requirements(&job.plan)?.data_root != root_id
        {
            return Err(invalid_replacement_fence());
        }
        Ok(job)
    }

    impl Intent {
        fn bound(
            root: &str,
            plan_sha256: &str,
            target: &ReviewedReplacement,
            staged: &NativeObjectIdentity,
        ) -> Result<Self> {
            if staged == &target.object
                || staged.kind != target.object.kind
                || staged.volume != target.object.volume
                || staged.schema_version != target.object.schema_version
            {
                return Err(invalid_replacement_fence());
            }
            Ok(Self {
                version: 1,
                root: root.to_owned(),
                plan_sha256: plan_sha256.to_owned(),
                target: target.clone(),
                staged: staged.clone(),
            })
        }
    }

    impl Store {
        /// Record a proved before-link intent before moving the exact predecessor back.
        pub fn begin_reviewed_replacement_rollback(
            &self,
            publication: &Publication,
            plan_sha256: &str,
            target: &ReviewedReplacement,
            staged: &NativeObjectIdentity,
        ) -> Result<()> {
            let write = self.db.begin_write().map_err(storage)?;
            {
                let mut table = write.open_table(RECORDS).map_err(storage)?;
                pending_job(&table, self.root_id(), publication, plan_sha256, target)?;
                let mut retained = row(&table, publication)?;
                let intent = Intent::bound(self.root_id(), plan_sha256, target, staged)?;
                if let Some(previous) = retained.reviewed_rollback_intent {
                    return if previous == intent {
                        Ok(())
                    } else {
                        Err(invalid_replacement_fence())
                    };
                }
                retained.reviewed_rollback_intent = Some(intent);
                table
                    .insert(
                        format!("publication/{}", publication.job_id).as_str(),
                        encode(&retained)?.as_slice(),
                    )
                    .map_err(storage)?;
            }
            write.commit().map_err(storage)
        }

        /// Read the staged object bound by the exact authenticated pending journal.
        pub fn reviewed_replacement_rollback_stage(
            &self,
            publication: &Publication,
            plan_sha256: &str,
            target: &ReviewedReplacement,
        ) -> Result<Option<NativeObjectIdentity>> {
            let read = self.db.begin_read().map_err(storage)?;
            let table = read.open_table(RECORDS).map_err(storage)?;
            let Some(intent) = row(&table, publication)?.reviewed_rollback_intent else {
                return Ok(None);
            };
            pending_job(&table, self.root_id(), publication, plan_sha256, target)?;
            if intent != Intent::bound(self.root_id(), plan_sha256, target, &intent.staged)? {
                return Err(invalid_replacement_fence());
            }
            Ok(Some(intent.staged))
        }

        /// Compare the held observed result with the durable prelink intent.
        pub fn settle_reviewed_replacement_rollback(
            &self,
            publication: &Publication,
            plan_sha256: &str,
            target: &ReviewedReplacement,
            staged: &NativeObjectIdentity,
        ) -> Result<()> {
            let write = self.db.begin_write().map_err(storage)?;
            {
                let mut table = write.open_table(RECORDS).map_err(storage)?;
                let mut job =
                    pending_job(&table, self.root_id(), publication, plan_sha256, target)?;
                if row(&table, publication)?.reviewed_rollback_intent
                    != Some(Intent::bound(self.root_id(), plan_sha256, target, staged)?)
                {
                    return Err(invalid_replacement_fence());
                }
                job.state = JobState::Interrupted;
                job.error = Some(DomainError::new(
                    "REVIEWED_REPLACEMENT_ROLLED_BACK",
                    "The reviewed output was restored and no replacement artifact was installed",
                ));
                legacy_reservation::retire(&mut table, self.root_id(), &job)?;
                table
                    .insert(
                        format!("job/{}", publication.job_id).as_str(),
                        encode(&job)?.as_slice(),
                    )
                    .map_err(storage)?;
            }
            write.commit().map_err(storage)
        }
    }
}
