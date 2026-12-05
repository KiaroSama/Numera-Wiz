//! Authorize, capture and publish one bounded inventory page.
use super::*;

impl Service {
    #[cfg(test)]
    pub(in crate::runtime) fn catalog_test_phase(&self, phase: CatalogPhase) -> bool {
        let hook = {
            let mut slot = self.catalog_hook.lock().unwrap();
            if slot.as_ref().is_some_and(|hook| hook.phase == phase) {
                slot.take()
            } else {
                None
            }
        };
        if let Some(hook) = hook {
            hook.started.send(()).unwrap();
            hook.waiting
                .recv_timeout(Duration::from_secs(10))
                .expect("Catalog test phase was not resumed")
        } else {
            false
        }
    }
    fn catalog_policy(&self, context: &Context) -> Result<Option<AccessProfile>> {
        let policy = self.policy(context)?;
        if policy
            .as_ref()
            .is_some_and(|profile| !profile.allows_command("projects.list"))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Project catalog is outside the current profile allowlist",
            ));
        }
        Ok(policy)
    }
    fn catalog_publication(
        &self,
        context: &Context,
        revision: u64,
        created: Instant,
        cancellation: &CancellationToken,
    ) -> Result<()> {
        if cancellation.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Snapshot query cancelled"));
        }
        let policy = self.catalog_policy(context)?;
        if created.elapsed() >= LEASE
            || policy.as_ref().map_or(0, |profile| profile.revision) != revision
        {
            return Err(expired());
        }
        if cancellation.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Snapshot query cancelled"));
        }
        Ok(())
    }
    fn legacy_publication(
        &self,
        context: &Context,
        revision: u64,
        created: Instant,
        kind: InventoryKind,
        cancellation: &CancellationToken,
    ) -> Result<()> {
        let policy = self.policy(context)?;
        if policy.as_ref().map_or(0, |profile| profile.revision) != revision {
            return Err(expired());
        }
        if policy
            .as_ref()
            .is_some_and(|profile| !profile.allows_command(kind.command()))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Inventory is outside the current profile allowlist",
            ));
        }
        if cancellation.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Snapshot query cancelled"));
        }
        if created.elapsed() >= LEASE {
            return Err(expired());
        }
        Ok(())
    }
    pub(in crate::runtime) fn inventory_page(
        &self,
        context: &Context,
        input: PageInput,
        kind: InventoryKind,
        cancellation: &CancellationToken,
    ) -> Result<Value> {
        if !(1..=512).contains(&input.limit)
            || input
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.len() > 256)
            || input
                .replace_snapshot
                .as_ref()
                .is_some_and(|id| id.len() > 128)
            || (input.cursor.is_some() && input.replace_snapshot.is_some())
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Page limit must be 1..512 and cursor must be bounded",
            ));
        }
        let projects = kind == InventoryKind::Projects;
        let projection = kind.projection();
        #[cfg(test)]
        if projects {
            self.catalog_test_phase(CatalogPhase::Entry);
        }
        #[cfg(test)]
        if kind == InventoryKind::Assets {
            self.catalog_test_phase(CatalogPhase::LegacyAssetsEntry);
        }
        let policy = if projects {
            self.catalog_policy(context)?
        } else {
            self.policy(context)?
        };
        if !projects
            && policy
                .as_ref()
                .is_some_and(|profile| !profile.allows_command(kind.command()))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Inventory is outside the current profile allowlist",
            ));
        }
        let revision = policy.as_ref().map_or(0, |profile| profile.revision);
        if projects && cancellation.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Snapshot query cancelled"));
        }
        let mut cache = self.snapshots.try_lock().map_err(|error| {
            let busy_category = match error {
                std::sync::TryLockError::WouldBlock => "would_block",
                std::sync::TryLockError::Poisoned(_) => "poisoned",
            };
            tracing::debug!(target: crate::runtime::read_model::LOG_TARGET, busy_category, "Snapshot inventory admission unavailable");
            DomainError::new(
                "RESOURCE_LIMIT",
                "Snapshot service is busy; retry the same query",
            )
        })?;
        cache.expire();
        if let Some(cursor) = input.cursor {
            let mut parts = cursor.split(':');
            let id = parts.next().ok_or_else(expired)?;
            let offset = parts
                .next()
                .and_then(|offset| offset.parse::<usize>().ok())
                .ok_or_else(expired)?;
            let snapshot = cache.entries.get(id).ok_or_else(expired)?;
            if snapshot.principal != context.principal
                || snapshot.profile != context.profile
                || snapshot.policy_revision != revision
                || snapshot.projection != projection
                || snapshot.limit != input.limit
                || offset >= snapshot.items.len()
                || snapshot.cursor(id, offset) != cursor
            {
                return Err(expired());
            }
            let page = snapshot.page(id, offset)?;
            if projects {
                let created = snapshot.created;
                #[cfg(test)]
                let created = if self.catalog_test_phase(CatalogPhase::Cursor) {
                    Instant::now() - LEASE
                } else {
                    created
                };
                self.catalog_publication(context, revision, created, cancellation)?;
            } else {
                #[cfg(test)]
                if self.catalog_test_phase(CatalogPhase::LegacyCursor(kind)) {
                    // The owned page no longer borrows the entry. Age the very
                    // same retained ticket after cursor validation/rendering.
                    cache.entries.get_mut(id).unwrap().created = Instant::now() - LEASE;
                }
                let created = cache.entries.get(id).ok_or_else(expired)?.created;
                self.legacy_publication(context, revision, created, kind, cancellation)?;
            }
            return Ok(page);
        }
        if let Some(id) = input.replace_snapshot {
            if cache.entries.get(&id).is_some_and(|snapshot| {
                snapshot.principal == context.principal
                    && snapshot.profile == context.profile
                    && snapshot.projection == projection
            }) {
                cache.entries.remove(&id);
            }
            // Catalog navigation alone may retire any principal/profile-owned project read.
            // Drop the removed ticket immediately, including its real MVCC lease.
            if projects
                && cache
                    .projects
                    .get(&id)
                    .is_some_and(|ticket| ticket.owned_by(context))
            {
                cache.projects.remove(&id);
            }
        }
        let at_capacity = |cache: &Snapshots| {
            cache.count() >= MAX_SNAPSHOTS
                || cache.principal_count(&context.principal) >= MAX_PER_PRINCIPAL
        };
        let quota_error = || {
            DomainError::new(
                "RESOURCE_LIMIT",
                "Active snapshot lease quota reached; reuse a cursor or wait for expiry",
            )
        };
        let count_on_retention = matches!(kind, InventoryKind::Projects | InventoryKind::Artifacts);
        if !count_on_retention && at_capacity(&cache) {
            return Err(quota_error());
        }
        let mut snapshot = Snapshot {
            principal: context.principal.clone(),
            profile: context.profile.clone(),
            policy_revision: revision,
            projection: projection.into(),
            limit: input.limit,
            secret: Uuid::new_v4().to_string(),
            created: Instant::now(),
            expires_at: self
                .clock
                .now()?
                .checked_add(30)
                .ok_or_else(expired)?
                .to_string(),
            items: Vec::new(),
            bytes: 0,
        };
        let check_cancel = || {
            if cancellation.is_cancelled() {
                Err(DomainError::new("CANCELLED", "Snapshot query cancelled"))
            } else {
                Ok(())
            }
        };
        if projects {
            self.store.visit_project_summaries(
                |id, creator| {
                    check_cancel()?;
                    Ok(policy.as_ref().is_none_or(|profile| {
                        profile.allows_object(
                            ObjectKind::Project,
                            id.as_str(),
                            creator,
                            ObjectAction::Read,
                        )
                    }))
                },
                |mut summary, creator| {
                    summary.authorization =
                        Some(value(&crate::runtime::project_authorization::project(
                            policy.as_ref(),
                            crate::runtime::project_authorization::ProjectObservation {
                                id: summary.id.as_str(),
                                creator,
                                revision: summary.revision,
                                supported: matches!(
                                    summary.compatibility,
                                    nw_domain::projects::views::ProjectCompatibility::Supported
                                ),
                                writer_unavailable: false,
                            },
                        ))?);
                    snapshot.push(&summary)
                },
            )?;
        } else if kind == InventoryKind::Batches {
            self.store
                .visit("batch/", |batch: nw_domain::batches::Batch| {
                    check_cancel()?;
                    if batch.schema_version != 1
                        || batch.members.len() > nw_domain::batches::MAX_BATCH_ITEMS
                    {
                        return Err(DomainError::new(
                            "INVALID_BATCH",
                            "Unknown batch summary record",
                        ));
                    }
                    let readable = policy.as_ref().is_none_or(|profile| {
                        profile.allows_object(
                            ObjectKind::Job,
                            &batch.id,
                            &batch.creator,
                            ObjectAction::Read,
                        ) && batch
                            .members
                            .iter()
                            .filter_map(|member| member.job_id.as_ref())
                            .all(|id| {
                                profile.allows_object(
                                    ObjectKind::Job,
                                    id,
                                    &batch.creator,
                                    ObjectAction::Read,
                                )
                            })
                    });
                    if readable {
                        snapshot.push(&nw_domain::batches::BatchSummary {
                            id: batch.id,
                            plan_id: batch.plan_id,
                            total: batch.members.len(),
                            accepted_at: batch.accepted_at,
                        })?;
                    }
                    Ok(())
                })?;
        } else if matches!(kind, InventoryKind::Jobs | InventoryKind::Artifacts) {
            self.store.visit_executions(|execution| {
                check_cancel()?;
                let job = match execution {
                    nw_domain::media_execution::StoredJob::Legacy(job) => *job,
                    nw_domain::media_execution::StoredJob::MediaV1(job) => {
                        if policy.as_ref().is_some_and(|profile| !profile.allows_object(ObjectKind::Job, &job.id, &job.creator, ObjectAction::Read)) {
                            return Ok(());
                        }
                        if kind == InventoryKind::Artifacts {
                            if job.artifact.state == nw_domain::media_execution::MediaArtifactState::Published
                                && let Some(identity) = &job.artifact.identity {
                                let publication: Option<Publication> = self.store.get(&format!("publication/{}/output", job.id))?;
                                if publication.as_ref().is_some_and(|p| p.read_purpose_version == 1 && p.published && p.identity == *identity) {
                                    let id = format!("media-{}-output", job.id);
                                    snapshot.push(&nw_domain::artifacts::ArtifactSummary {
                                        artifact_id: id.clone(), manifest_uri: format!("numera://artifact/{id}/manifest"),
                                        job_id: job.id.clone(), encoded_byte_count: identity.bytes.clone(), sha256: identity.sha256.clone(),
                                    })?;
                                }
                            }
                        } else {
                            snapshot.push(&json!({"envelope_version":1,"payload_kind":"media_job_v1",
                                "id":job.id,"state":job.state,"revision":job.revision,"output_name":format!("media-{}.mkv",job.id),
                                "progress":job.progress,"error_code":job.error.as_ref().map(|e|&e.code)}))?;
                        }
                        return Ok(());
                    }
                    nw_domain::media_execution::StoredJob::MediaV2(job) => {
                        if policy.as_ref().is_some_and(|profile| !profile.allows_object(ObjectKind::Job, &job.id, &job.creator, ObjectAction::Read)) {
                            return Ok(());
                        }
                        if kind == InventoryKind::Artifacts {
                            if let Some(identity) = &job.artifact {
                                let publication: Option<Publication> = self.store.get(&format!("publication/{}/output", job.id))?;
                                if publication.as_ref().is_some_and(|value| value.read_purpose_version == 1 && value.published && value.identity == *identity) {
                                    let id = format!("media-{}-output", job.id);
                                    snapshot.push(&nw_domain::artifacts::ArtifactSummary {
                                        artifact_id: id.clone(), manifest_uri: format!("numera://artifact/{id}/manifest"),
                                        job_id: job.id.clone(), encoded_byte_count: identity.bytes.clone(), sha256: identity.sha256.clone(),
                                    })?;
                                }
                            }
                        } else {
                            snapshot.push(&json!({"envelope_version":2,"payload_kind":"media_job_v2", "id":job.id,"state":job.state,
                                "revision":job.revision,"output_name":format!("media-{}.mkv", job.id),"error_code":job.error.as_ref().map(|error| &error.code)}))?;
                        }
                        return Ok(());
                    }
                };
                if policy.as_ref().is_none_or(|profile| {
                    profile.allows_object(
                        ObjectKind::Job,
                        &job.id,
                        &job.creator,
                        ObjectAction::Read,
                    )
                }) {
                    if kind == InventoryKind::Artifacts {
                        if job.state == JobState::Succeeded
                            && job.owned_staging.is_some()
                            && let Some(identity) = &job.artifact
                        {
                            let publication: Option<Publication> =
                                self.store.get(&named("publication", &job.id)?)?;
                            if !publication.as_ref().is_some_and(|p| {
                                p.read_purpose_version == 1
                                    && p.published
                                    && p.identity == *identity
                            }) {
                                return Ok(());
                            }
                            let id = format!("job-{}", job.id);
                            snapshot.push(&nw_domain::artifacts::ArtifactSummary {
                                artifact_id: id.clone(),
                                manifest_uri: format!("numera://artifact/{id}/manifest"),
                                job_id: job.id.clone(),
                                encoded_byte_count: identity.bytes.clone(),
                                sha256: identity.sha256.clone(),
                            })?;
                        }
                    } else {
                        snapshot.push(&JobSummary::from(&job))?;
                    }
                }
                Ok(())
            })?;
        } else {
            self.store.visit("asset/", |asset: Asset| {
                check_cancel()?;
                if policy
                    .as_ref()
                    .is_none_or(|profile| profile.allows_asset(&asset.creator))
                {
                    snapshot.push(&AssetSummary::from(&asset))?;
                }
                Ok(())
            })?;
        }
        if !projects
            && (snapshot.created.elapsed() >= LEASE
                || self
                    .policy(context)?
                    .as_ref()
                    .map_or(0, |profile| profile.revision)
                    != revision)
        {
            return Err(expired());
        }
        if cache.bytes() + snapshot.bytes + MAX_PAGE_BYTES > MAX_GLOBAL_BYTES {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Global summary snapshot budget reached",
            ));
        }
        let id = Uuid::new_v4().to_string();
        let page = snapshot.page(&id, 0)?;
        #[cfg(test)]
        if kind == InventoryKind::Assets {
            self.catalog_test_phase(CatalogPhase::LegacyAssetsFresh);
        }
        #[cfg(test)]
        if !projects && self.catalog_test_phase(CatalogPhase::LegacyFresh(kind)) {
            snapshot.created = Instant::now() - LEASE;
        }
        if projects {
            #[cfg(test)]
            if self.catalog_test_phase(CatalogPhase::Fresh) {
                snapshot.created = Instant::now() - LEASE;
            }
            self.catalog_publication(context, revision, snapshot.created, cancellation)?;
        }
        if !projects {
            self.legacy_publication(context, revision, snapshot.created, kind, cancellation)?;
        }
        // Empty and single-page inventories need no retained lease or database snapshot.
        if page["next_cursor"].is_string() {
            // The same cache mutex covers admission and insertion; byte checks still ran above.
            if count_on_retention && at_capacity(&cache) {
                return Err(quota_error());
            }
            cache.entries.insert(id, snapshot);
        }
        Ok(page)
    }
}
