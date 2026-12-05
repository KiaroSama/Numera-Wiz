//! Check only admitted, explicit source bindings. Results carry no locations.
use super::{
    package_plan::{ContentBudget, check_held_collection_asset},
    *,
};
use nw_domain::projects::source_availability::{COMMAND, Input, Report, Row, Status};
use std::ffi::OsString;

struct RegisteredFacts {
    key: String,
    record_hash: String,
    location: PathBuf,
}

enum Evidence {
    Available(files::SourceStamp),
    Missing(files::DirectoryStamp, OsString),
    Changed,
}

impl Service {
    pub(in crate::runtime) fn scan_project_source_availability(
        &self,
        context: &Context,
        request: &Request,
        input: Input,
        cancel: &CancellationToken,
    ) -> Result<Report> {
        input.validate()?;
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Source availability requires a project context"))?;
        let policy_revision = self.policy(context)?.map(|policy| policy.revision);
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&read, input.revision)?;
        let project_id = read.header().id.clone();
        let mut bindings = Vec::with_capacity(input.source_ids.len());
        for id in &input.source_ids {
            let entity = read.entity(id)?;
            if entity.kind != "source_binding" {
                return Err(domain::invalid(
                    "Source availability needs project source binding IDs",
                ));
            }
            bindings.push(
                entity
                    .semantics()
                    .and_then(|()| entity.payload::<SourceBinding>("source_binding")),
            );
        }
        drop(read);
        let _capacity = self
            .batch_preflights
            .try_acquire()
            .map_err(|_| domain::limit("Source availability scan capacity is busy"))?;
        let mut budget = ContentBudget::default();
        let mut reviewed = Vec::with_capacity(bindings.len());
        for binding in bindings {
            cancelled(cancel)?;
            reviewed.push(binding.and_then(|binding| {
                self.review_source_binding(context, binding, &mut budget, cancel)
            }));
        }

        let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&current, input.revision)?;
        let policy = self.policy(context)?;
        if policy.as_ref().map(|policy| policy.revision) != policy_revision
            || policy
                .as_ref()
                .is_some_and(|policy| !policy.allows_command(COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Source availability policy changed",
            ));
        }
        let mut items = Vec::with_capacity(reviewed.len());
        for (binding_id, observed) in input.source_ids.iter().zip(reviewed) {
            cancelled(cancel)?;
            let status = match observed.and_then(|(facts, evidence)| {
                self.accept_source_observation(context, &facts, evidence)
            }) {
                Ok(status) => status,
                Err(error) => safe_status(error)?,
            };
            items.push(Row {
                source_binding_id: binding_id.clone(),
                status,
            });
        }
        cancelled(cancel)?;
        Ok(Report {
            project_id,
            selection: input,
            items,
        })
    }

    fn review_source_binding(
        &self,
        context: &Context,
        binding: SourceBinding,
        budget: &mut ContentBudget,
        cancel: &CancellationToken,
    ) -> Result<(RegisteredFacts, Evidence)> {
        let SourceBinding::Registered {
            asset_id,
            content_sha256,
            probe_sha256,
            stream_index,
            media_kind,
            ..
        } = binding
        else {
            return Err(DomainError::new(
                "UNSUPPORTED_SOURCE",
                "Select a registered original",
            ));
        };
        let key = named("asset", &asset_id)?;
        let (asset, record_hash) = self
            .store
            .registered_asset_record(&key)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &asset.id, &asset.creator)?;
        let location = PathBuf::from(&asset.identity.path);
        self.source_availability_path(context, &location)?;
        let evidence = if asset.id != asset_id
            || !matches!(registered_binding(&asset, stream_index),
            Ok(SourceBinding::Registered { content_sha256: content, probe_sha256: probe, media_kind: kind, .. })
            if content == content_sha256 && probe == probe_sha256 && kind == media_kind)
        {
            Evidence::Changed
        } else {
            match inspect_registered_file(&location, asset, record_hash.clone(), budget, cancel) {
                Ok(evidence) => evidence,
                Err(error) if error.code == "SOURCE_CHANGED" => Evidence::Changed,
                Err(error) => return Err(error),
            }
        };
        Ok((
            RegisteredFacts {
                key,
                record_hash,
                location,
            },
            evidence,
        ))
    }

    fn source_availability_path(&self, context: &Context, location: &Path) -> Result<()> {
        self.check_media_namespace(location, false)?;
        self.root_authority(context, location, false)?;
        if context.profile.is_some() && location.starts_with(self.root.join("assets")) {
            self.managed_read(context, location)?;
        }
        Ok(())
    }

    fn accept_source_observation(
        &self,
        context: &Context,
        facts: &RegisteredFacts,
        evidence: Evidence,
    ) -> Result<Status> {
        if self.store.project_fact_hash(&facts.key)? != facts.record_hash {
            return Ok(Status::Unavailable);
        }
        self.source_availability_path(context, &facts.location)?;
        Ok(match evidence {
            Evidence::Available(held) => {
                held.revalidate()?;
                Status::Available
            }
            Evidence::Missing(parent, name) if !parent.child_entry_exists(&name)? => {
                Status::Missing
            }
            Evidence::Missing(..) | Evidence::Changed => Status::Changed,
        })
    }
}

fn inspect_registered_file(
    location: &Path,
    asset: Asset,
    record_hash: String,
    budget: &mut ContentBudget,
    cancel: &CancellationToken,
) -> Result<Evidence> {
    let parent = location
        .parent()
        .ok_or_else(|| domain::invalid("Registered original needs a parent"))?;
    let name = location
        .file_name()
        .ok_or_else(|| domain::invalid("Registered original needs a file name"))?;
    let parent = files::DirectoryStamp::capture_resolved(parent)?;
    if !parent.child_entry_exists(name)? {
        return Ok(Evidence::Missing(parent, name.to_os_string()));
    }
    let stamp = parent.open_child_source(name)?;
    let held = check_held_collection_asset(asset, record_hash, stamp)?;
    budget.verify(&held, cancel)?;
    Ok(Evidence::Available(held.stamp))
}

fn check_revision(read: &ProjectReadSnapshot, revision: Revision) -> Result<()> {
    if read.header().revision != revision {
        return Err(DomainError::new(
            "STALE_REVISION",
            "The source availability project revision changed",
        ));
    }
    Ok(())
}

fn cancelled(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Source availability scan cancelled",
        ));
    }
    Ok(())
}

fn safe_status(error: DomainError) -> Result<Status> {
    Ok(match error.code.as_str() {
        "SOURCE_CHANGED" => Status::Changed,
        "OBJECT_NOT_FOUND"
        | "FILESYSTEM_ERROR"
        | "PERMISSION_DENIED"
        | "PATH_DENIED"
        | "INPUT_DENIED"
        | "TARGET_CHANGED"
        | "NATIVE_IDENTITY_UNAVAILABLE" => Status::Unavailable,
        "UNSUPPORTED_SOURCE" | "UNSUPPORTED_SEMANTIC_NODE" | "PROJECT_READ_ONLY" => {
            Status::Unsupported
        }
        "RESOURCE_LIMIT" => Status::ByteBudget,
        _ => return Err(error),
    })
}
