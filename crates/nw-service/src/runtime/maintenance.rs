//! Owner maintenance uses canonical commands, scopes and durable receipts.
use super::*;
pub(super) enum Admission<'a> {
    Ordinary {
        _lease: std::sync::RwLockReadGuard<'a, ()>,
    },
    Maintenance {
        _lease: std::sync::RwLockWriteGuard<'a, ()>,
    },
}
fn busy() -> DomainError {
    DomainError::new(
        "OWNER_BUSY",
        "Maintenance requires ordinary commands, credentials, transfers and intake to drain",
    )
}
impl Service {
    pub(super) fn ordinary_admission(&self) -> Result<Admission<'_>> {
        let lease = self.maintenance.try_read().map_err(|_| busy())?;
        if self.store.pending_migration()?.is_some() || self.store.pending_media_maintenance()? {
            return Err(busy());
        }
        if self.engine_recovery_pending() {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "Restore the configured FFmpeg and ffprobe components and retry owner maintenance",
            ));
        }
        Ok(Admission::Ordinary { _lease: lease })
    }
    pub(super) fn command_admission(&self, id: &str) -> Result<Admission<'_>> {
        if (id.starts_with("maintenance.promotion.")
            || id.starts_with("maintenance.initialization.")
            || id.starts_with("maintenance.media_v2."))
            && !id.ends_with(".inspect")
            || [
                "maintenance.plan",
                "maintenance.migrate",
                "maintenance.promotion.plan",
            ]
            .contains(&id)
        {
            self.maintenance
                .try_write()
                .map(|lease| Admission::Maintenance { _lease: lease })
                .map_err(|_| busy())
        } else if (id.starts_with("maintenance.") && id.ends_with(".inspect"))
            || ["commands.list", "commands.schema"].contains(&id)
        {
            self.maintenance
                .try_read()
                .map(|lease| Admission::Ordinary { _lease: lease })
                .map_err(|_| busy())
        } else {
            self.ordinary_admission()
        }
    }
    fn maintenance_build(&self, cancel: &CancellationToken) -> Result<String> {
        files::identity(&std::env::current_exe().map_err(files::io_error)?, cancel)
            .map(|value| value.sha256)
    }
    pub(super) fn maintenance_command(
        self: &Arc<Self>,
        context: &Context,
        request: &Request,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        if self.policy(context)?.is_some() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Generation maintenance requires native owner authority",
            ));
        }
        if request.command.id == "maintenance.inspect" {
            let input: IdInput = commands::parse(request.params.clone())?;
            return Ok(Response::success(
                &request.request_id,
                self.store.inspect_migration(&input.id)?,
            ));
        }
        if request.command.id.ends_with(".inspect") {
            let input: IdInput = commands::parse(request.params.clone())?;
            let result = match request.command.id.as_str() {
                "maintenance.promotion.inspect" => {
                    value(&self.store.inspect_media_promotion(&input.id)?)?
                }
                "maintenance.initialization.inspect" => {
                    value(&self.store.inspect_media_initialization(&input.id)?)?
                }
                "maintenance.promotion.restore.inspect"
                | "maintenance.initialization.restore.inspect"
                | "maintenance.media_v2.restore.inspect" => {
                    let retained = self.store.inspect_media_restoration(&input.id)?;
                    if (retained.schema_version == 2)
                        != (request.command.id == "maintenance.media_v2.restore.inspect")
                    {
                        return Err(DomainError::object_not_found());
                    }
                    let mut record = value(&retained)?;
                    record["status"] = json!(self.store.media_restoration_status(&input.id)?);
                    record
                }
                _ => {
                    return Err(DomainError::new(
                        "UNKNOWN_COMMAND",
                        "No maintenance inspection handler",
                    ));
                }
            };
            return Ok(Response::success(&request.request_id, result));
        }
        // The admission write guard excludes new work. Work already accepted by
        // the sole scheduler must finish, or be explicitly cancelled, before review.
        if self.pending.load(Ordering::Acquire) != 0 || self.transfers.available_permits() != 2 {
            return Err(busy());
        }
        let build = self.maintenance_build(cancel)?;
        self.snapshots
            .lock()
            .map_err(|_| lock_error())?
            .clear_project_reads();
        match request.command.id.as_str() {
            "maintenance.media_v2.plan" => {
                let input: nw_domain::maintenance::media_v2::EnablementReviewV2 =
                    commands::parse(request.params.clone())?;
                let plan = self.store.review_media_v2(
                    &self.root_lease,
                    input.kind,
                    &build,
                    || self.clock.now(),
                    cancel,
                )?;
                Ok(Response::success(&request.request_id, plan))
            }
            "maintenance.media_v2.accept" => self.store.accept_media_v2(
                &self.root_lease,
                &context.principal,
                request,
                &build,
                || self.clock.now(),
                cancel,
            ),
            "maintenance.media_v2.restore.plan" => {
                let input: IdInput = commands::parse(request.params.clone())?;
                let plan = self.store.prepare_mixed_restoration(
                    &self.root_lease,
                    &input.id,
                    &build,
                    || self.clock.now(),
                )?;
                Ok(Response::success(&request.request_id, plan))
            }
            "maintenance.media_v2.restore.accept" => self.store.accept_mixed_restoration(
                &self.root_lease,
                &context.principal,
                request,
                &build,
                || self.clock.now(),
            ),
            "maintenance.plan" => {
                let _: Empty = commands::parse(request.params.clone())?;
                let plan =
                    self.store
                        .prepare_migration(&self.root_lease, &build, self.clock.now()?)?;
                Ok(Response::success(&request.request_id, plan))
            }
            "maintenance.promotion.plan" => {
                let _: Empty = commands::parse(request.params.clone())?;
                self.snapshots
                    .lock()
                    .map_err(|_| lock_error())?
                    .clear_project_reads();
                let plan = self
                    .store
                    .prepare_media_promotion(&self.root_lease, &build, || self.clock.now())?;
                if cancel.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Promotion review cancelled before publication",
                    ));
                }
                Ok(Response::success(&request.request_id, plan))
            }
            "maintenance.migrate" => self.store.migrate_generation(
                &self.root_lease,
                &context.principal,
                request,
                &build,
                || self.clock.now(),
                cancel,
            ),
            "maintenance.promotion.accept" => self.store.accept_media_promotion(
                &self.root_lease,
                &context.principal,
                request,
                &build,
                || self.clock.now(),
                cancel,
            ),
            "maintenance.initialization.plan" => {
                let _: Empty = commands::parse(request.params.clone())?;
                Ok(Response::success(
                    &request.request_id,
                    self.store
                        .prepare_media_initialization(&self.root_lease, &build, || {
                            self.clock.now()
                        })?,
                ))
            }
            "maintenance.initialization.accept" => self.store.accept_media_initialization(
                &self.root_lease,
                &context.principal,
                request,
                &build,
                || self.clock.now(),
                cancel,
            ),
            "maintenance.promotion.restore.plan" | "maintenance.initialization.restore.plan" => {
                let input: IdInput = commands::parse(request.params.clone())?;
                Ok(Response::success(
                    &request.request_id,
                    self.store.prepare_media_restoration(
                        &self.root_lease,
                        &input.id,
                        request
                            .command
                            .id
                            .starts_with("maintenance.initialization."),
                        &build,
                        || self.clock.now(),
                    )?,
                ))
            }
            "maintenance.promotion.restore.accept"
            | "maintenance.initialization.restore.accept" => self.store.accept_media_restoration(
                &self.root_lease,
                &context.principal,
                request,
                request
                    .command
                    .id
                    .starts_with("maintenance.initialization."),
                &build,
                || self.clock.now(),
            ),
            _ => Err(DomainError::new(
                "UNKNOWN_COMMAND",
                "No maintenance handler",
            )),
        }
    }
}

#[cfg(test)]
mod test_cases;

#[cfg(test)]
mod tests {
    #[test]
    fn actual_service_admission_receipts_owner_lock_and_selected_generation_survive_restart() {
        std::thread::Builder::new()
            .name("maintenance-restart".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(Box::pin(
                        super::test_cases::actual_service_admission_receipts_owner_lock_and_selected_generation_survive_restart(),
                    ));
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
