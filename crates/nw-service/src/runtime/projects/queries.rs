//! One absolute-lifetime MVCC ticket serves bounded, authenticated project projections.
use super::*;
use nw_domain::projects::{self as domain, *};
use nw_store::projects::ProjectReadSnapshot;
use std::collections::BTreeMap;
#[cfg(test)]
#[path = "queries/bin_rename.rs"]
mod bin_rename;
#[path = "queries/pressure.rs"]
mod pressure;
#[path = "queries/projection.rs"]
mod projection;
use projection::Query;
#[cfg(test)]
#[path = "queries/tests.rs"]
mod tests;
#[cfg(test)]
pub(super) use tests::{exercise_real_snapshot_lifetime, input_contract_parser_controls};

struct QueryBinding {
    params: String,
    preset: Option<domain::asset_presets::Options>,
    bytes: usize,
}

pub(super) struct ProjectTicket {
    principal: String,
    profile: Option<String>,
    policy_revision: u64,
    project_id: String,
    project_revision: Revision,
    marker_snapshot: bool,
    read: ProjectReadSnapshot,
    created: Instant,
    expires_at: String,
    secret: String,
    query_bindings: BTreeMap<String, QueryBinding>,
    generation_bytes: u64,
}
impl ProjectTicket {
    pub(super) fn expired(&self) -> bool {
        self.created.elapsed() >= LEASE
    }
    #[cfg(test)]
    pub(super) fn binding_count(&self) -> usize {
        self.query_bindings.len()
    }
    pub(super) fn principal(&self) -> &str {
        &self.principal
    }
    pub(super) fn owned_by(&self, context: &Context) -> bool {
        self.principal == context.principal && self.profile == context.profile
    }
    pub(super) fn bytes(&self) -> usize {
        8192 + self.read.header_raw().len() * 2
            + self
                .query_bindings
                .values()
                .map(|binding| binding.bytes)
                .sum::<usize>()
    }
    fn mac(&self, payload: &str) -> String {
        nw_store::projects::cursor_mac(self.secret.as_bytes(), payload.as_bytes())
    }
    fn cursor(&self, id: &str, query: &str, key: &str, count: usize) -> String {
        let payload = format!("{id}:{query}:{}:{count}", hex::encode(key.as_bytes()));
        format!("{payload}:{}", self.mac(&payload))
    }
}
impl Service {
    pub(in crate::runtime) fn project_query(
        &self,
        context: &Context,
        request: &Request,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        let reference = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Project query context required"))?;
        let mut query = Query::parse(request)?;
        let current = self.read_project(context, &reference.id, ObjectAction::Read)?;
        let policy = self.policy(context)?;
        if policy
            .as_ref()
            .is_some_and(|profile| !profile.allows_command(&request.command.id))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Project query is outside the current profile allowlist",
            ));
        }
        if policy.as_ref().is_some_and(|profile| {
            !profile.allows_object(
                ObjectKind::Project,
                current.header().id.as_str(),
                &current.header().creator,
                ObjectAction::Read,
            )
        }) {
            return Err(DomainError::object_not_found());
        }
        if query.preset_id.is_some()
            && policy
                .as_ref()
                .is_some_and(|profile| !profile.allows_command(domain::asset_presets::LIST))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The current profile cannot read saved asset views",
            ));
        }
        // A fresh query must resolve an active preset. A continuation uses the
        // immutable options already admitted and charged to its live ticket.
        let preset = match (&query.preset_id, &query.cursor) {
            (Some(id), None) => Some(
                self.read_asset_presets(context)?
                    .presets
                    .into_iter()
                    .find(|preset| &preset.id == id)
                    .ok_or_else(DomainError::object_not_found)?
                    .options,
            ),
            _ => None,
        };
        let policy_revision = policy.as_ref().map_or(0, |profile| profile.revision);
        let mut cache = self
            .snapshots
            .try_lock()
            .map_err(|_| domain::limit("Snapshot service is busy; retry the query"))?;
        cache.expire();
        let binding = domain::hash(query.binding.as_bytes());
        if let Some(cursor) = query.cursor.clone() {
            let parts: Vec<_> = cursor.split(':').collect();
            if parts.len() != 5 {
                return Err(expired());
            }
            let id = parts[0];
            let ticket = cache.projects.get(id).ok_or_else(expired)?;
            let captured = ticket.query_bindings.get(&binding).ok_or_else(expired)?;
            let payload = parts[..4].join(":");
            if ticket.principal != context.principal
                || ticket.profile != context.profile
                || ticket.policy_revision != policy_revision
                || ticket.project_id != reference.id
                || ticket.marker_snapshot != query.marker_snapshot
                || parts[1] != binding
                || captured.params != query.binding
                || ticket.mac(&payload) != parts[4]
                || query.revision.is_some_and(|r| r != ticket.project_revision)
            {
                return Err(expired());
            }
            let key = String::from_utf8(hex::decode(parts[2]).map_err(|_| expired())?)
                .map_err(|_| expired())?;
            let count = parts[3].parse::<usize>().map_err(|_| expired())?;
            if count > MAX_ENTITIES {
                return Err(expired());
            }
            if let Some(options) = &captured.preset {
                query.use_preset(options.clone());
            }
            let mut result = query.render(ticket, id, &binding, Some(&key), count)?;
            self.project_writer_projection(&reference.id, &query.projection, &mut result);
            let response = super::super::project_authorization::query_result(
                policy.as_ref(),
                current.header(),
                result,
                &request.request_id,
                MAX_PAGE_BYTES,
            )?;
            let created = ticket.created;
            #[cfg(test)]
            let created = if self.catalog_test_phase(CatalogPhase::ProjectCursor) {
                Instant::now() - LEASE
            } else {
                created
            };
            if ticket.expired() {
                return Err(expired());
            }
            self.recheck_project_query(
                context,
                request,
                current.header(),
                policy_revision,
                created,
                cancel,
            )?;
            return Ok(response);
        }
        let mut bytes = query.binding.len();
        if let Some(options) = &preset {
            bytes += serde_json::to_vec(options)
                .map_err(|error| domain::invalid(error.to_string()))?
                .len();
            query.use_preset(options.clone());
        }
        let captured = QueryBinding {
            params: query.binding.clone(),
            preset,
            bytes,
        };
        let desired = query.revision.unwrap_or(current.header().revision);
        if query.marker_snapshot && desired != current.header().revision {
            return Err(DomainError::new(
                "REVISION_NOT_RETAINED",
                "Refresh the project before opening its marker snapshot",
            ));
        }
        // Credit the eligible retirement while its cursor and MVCC read remain live.
        let replacement = query.replacement.as_deref().and_then(|id| {
            cache
                .projects
                .get(id)
                .filter(|ticket| {
                    ticket.owned_by(context)
                        && ticket.project_id == reference.id
                        && (!query.marker_snapshot || ticket.marker_snapshot)
                })
                .map(|ticket| (id, ticket.bytes()))
        });
        let retiree = replacement.map(|(id, _)| id);
        let retired_count = usize::from(retiree.is_some());
        let retained_bytes = cache.bytes() - replacement.map_or(0, |(_, bytes)| bytes);
        let existing = cache
            .projects
            .iter()
            .find(|(id, ticket)| {
                Some(id.as_str()) != retiree
                    && ticket.owned_by(context)
                    && ticket.policy_revision == policy_revision
                    && ticket.project_id == reference.id
                    && ticket.project_revision == desired
                    && ticket.marker_snapshot == query.marker_snapshot
                    && (!query.marker_snapshot || ticket.query_bindings.contains_key(&binding))
            })
            .map(|(id, _)| id.clone());
        if let Some(id) = existing {
            if retained_bytes + captured.bytes + MAX_PAGE_BYTES > MAX_GLOBAL_BYTES {
                return Err(domain::limit("Global snapshot metadata budget reached"));
            }
            let ticket = cache.projects.get_mut(&id).ok_or_else(expired)?;
            if ticket.query_bindings.len() >= 8 && !ticket.query_bindings.contains_key(&binding) {
                return Err(domain::limit(
                    "One project snapshot supports at most eight query bindings",
                ));
            }
            let mut result = query.render(ticket, &id, &binding, None, 0)?;
            self.project_writer_projection(&reference.id, &query.projection, &mut result);
            let response = super::super::project_authorization::query_result(
                policy.as_ref(),
                current.header(),
                result,
                &request.request_id,
                MAX_PAGE_BYTES,
            )?;
            let created = ticket.created;
            #[cfg(test)]
            let created = if self.catalog_test_phase(CatalogPhase::ProjectReused) {
                Instant::now() - LEASE
            } else {
                created
            };
            if ticket.expired() {
                return Err(expired());
            }
            self.recheck_project_query(
                context,
                request,
                current.header(),
                policy_revision,
                created,
                cancel,
            )?;
            ticket.query_bindings.insert(binding, captured);
            if let Some(retiree) = retiree {
                cache.projects.remove(retiree);
            }
            return Ok(response);
        }
        if desired != current.header().revision {
            return Err(DomainError::new(
                "REVISION_NOT_RETAINED",
                "Requested project revision has no live captured ticket",
            ));
        }
        if cache.count() - retired_count >= MAX_SNAPSHOTS
            || cache.principal_count(&context.principal) - retired_count >= MAX_PER_PRINCIPAL
        {
            return Err(domain::limit(
                "Active snapshot lease quota reached; replace or reuse a captured project snapshot",
            ));
        }
        let id = Uuid::new_v4().to_string();
        let ticket = ProjectTicket {
            principal: context.principal.clone(),
            profile: context.profile.clone(),
            policy_revision,
            project_id: reference.id.clone(),
            project_revision: desired,
            marker_snapshot: query.marker_snapshot,
            read: current,
            created: Instant::now(),
            expires_at: self
                .clock
                .now()?
                .checked_add(30)
                .ok_or_else(expired)?
                .to_string(),
            secret: Uuid::new_v4().to_string(),
            query_bindings: BTreeMap::from([(binding.clone(), captured)]),
            generation_bytes: self.store.project_generation_bytes()?,
        };
        if retained_bytes + ticket.bytes() + MAX_PAGE_BYTES > MAX_GLOBAL_BYTES {
            return Err(domain::limit(
                "Global snapshot serialization/metadata budget reached",
            ));
        }
        let mut result = query.render(&ticket, &id, &binding, None, 0)?;
        self.project_writer_projection(&reference.id, &query.projection, &mut result);
        let response = super::super::project_authorization::query_result(
            policy.as_ref(),
            ticket.read.header(),
            result,
            &request.request_id,
            MAX_PAGE_BYTES,
        )?;
        let created = ticket.created;
        #[cfg(test)]
        let created = if self.catalog_test_phase(CatalogPhase::ProjectFresh) {
            Instant::now() - LEASE
        } else {
            created
        };
        if ticket.expired() {
            return Err(expired());
        }
        self.recheck_project_query(
            context,
            request,
            ticket.read.header(),
            policy_revision,
            created,
            cancel,
        )?;
        if let Some(retiree) = retiree {
            cache.projects.remove(retiree);
        }
        cache.projects.insert(id, ticket);
        Ok(response)
    }
    fn project_writer_projection(&self, project: &str, projection: &str, result: &mut Value) {
        if projection != "summary" {
            return;
        }
        let owned = self
            .project_writers
            .lock()
            .is_ok_and(|writers| writers.contains_key(project));
        let status = if owned {
            "this_owner"
        } else {
            match ProjectId::parse(project)
                .and_then(|id| nw_platform::project_lease::ProjectWriterLease::acquire(&id))
            {
                Ok(lease) => {
                    drop(lease);
                    "available"
                }
                Err(error) if error.code == "PROJECT_WRITER_BUSY" => "other_owner_read_only",
                Err(_) => "writer_lease_unavailable_read_only",
            }
        };
        result["writer_status"] = json!(status);
        result["read_only"] =
            json!(status.ends_with("read_only") || result["compatibility"] != "supported");
    }
    fn recheck_project_query(
        &self,
        context: &Context,
        request: &Request,
        header: &ProjectHeader,
        policy_revision: u64,
        created: Instant,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Project query cancelled"));
        }
        let policy = self.policy(context)?;
        if policy.as_ref().map_or(0, |p| p.revision) != policy_revision
            || policy
                .as_ref()
                .is_some_and(|p| !p.allows_command(&request.command.id))
        {
            return Err(expired());
        }
        if policy.as_ref().is_some_and(|profile| {
            !profile.allows_object(
                ObjectKind::Project,
                header.id.as_str(),
                &header.creator,
                ObjectAction::Read,
            )
        }) {
            return Err(DomainError::object_not_found());
        }
        if cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Project query cancelled"));
        }
        if created.elapsed() >= LEASE {
            return Err(expired());
        }
        Ok(())
    }
    pub(in crate::runtime) fn start_snapshot_reaper(service: &Arc<Self>) {
        let weak = Arc::downgrade(service);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let Some(service) = weak.upgrade() else {
                    break;
                };
                if let Ok(mut snapshots) = service.snapshots.try_lock() {
                    snapshots.expire();
                }
                if let Err(error) = service.project_snapshot_pressure(0) {
                    tracing::debug!(code=%error.code, "Project snapshot pressure observation unavailable");
                }
                // The upgraded owner is dropped before sleeping; an idle query lease cannot keep it alive.
            }
        });
    }
}
