//! Native path and media namespace authority for the owner runtime.
use super::{Context, Service, named};
use nw_domain::{
    DomainError, Result,
    access::AccessProfile,
    records::{Asset, Plan},
};
use nw_platform::files;
use std::path::{Path, PathBuf};

pub(super) fn staging_path(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        [".numera-job-", ".numera-proof-", ".numera-owned-"]
            .iter()
            .any(|prefix| name.starts_with(*prefix))
    })
}
fn staging_denied() -> DomainError {
    DomainError::new(
        "PATH_DENIED",
        "Engine-owned staging and proof namespaces are not ordinary media paths",
    )
}

impl Service {
    pub(super) fn asset_output_parent(
        &self,
        source: &Path,
        profile: Option<&AccessProfile>,
    ) -> Result<PathBuf> {
        if let Some(profile) = profile {
            return profile
                .write_roots
                .first()
                .map(PathBuf::from)
                .ok_or_else(|| {
                    DomainError::new("PATH_DENIED", "Select an output grant before planning")
                });
        }
        if source.starts_with(self.root.join("assets")) {
            return Ok(self.root.join("exports"));
        }
        source
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| DomainError::new("PATH_DENIED", "Source parent unavailable"))
    }

    pub(super) fn path(&self, context: &Context, path: &Path, write: bool) -> Result<PathBuf> {
        self.path_with_purpose(context, path, write, None)
    }
    pub(super) fn authorize_replacement_output(
        &self,
        context: &Context,
        path: &Path,
    ) -> Result<PathBuf> {
        if staging_path(path) {
            return Err(staging_denied());
        }
        let canonical = files::output_candidate(path)?;
        self.check_media_namespace(&canonical, true)?;
        self.root_authority(context, &canonical, true)?;
        self.root_authority(context, &canonical, false)?;
        Ok(canonical)
    }

    pub(super) fn plan_output_path(&self, context: &Context, plan: &Plan) -> Result<PathBuf> {
        let rights = nw_domain::plans::validate_requirements(plan)?;
        let path = Path::new(&plan.output);
        let Some(target) = &rights.output_create.reviewed_replacement else {
            self.path(context, path, true)?;
            return files::revalidate_output(&plan.output);
        };
        let canonical = self.authorize_replacement_output(context, path)?;
        if canonical != path {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Reviewed output path moved",
            ));
        }
        let parent = nw_engine::output_parent_stamp(plan)?;
        nw_platform::publication::revalidate_replacement_object(&parent, path, &target.object)?;
        Ok(canonical)
    }

    pub(super) fn plan_source_path(&self, context: &Context, plan: &Plan) -> Result<PathBuf> {
        let rights = nw_domain::plans::validate_requirements(plan)?;
        if rights.data_root != self.store.root_id() {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Reviewed requirements belong to another data root",
            ));
        }
        let managed = Path::new(&plan.source.identity.path).starts_with(self.root.join("assets"));
        match &rights.source_read.purpose {
            nw_domain::plans::SourcePurpose::NativeFile if managed => {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Managed input needs its creator-bound read purpose",
                ));
            }
            nw_domain::plans::SourcePurpose::CreatorBoundManaged { principal } => {
                if !managed || principal != &context.principal {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "This creator-bound input requires a newly reviewed plan",
                    ));
                }
                if context.profile.is_some() {
                    self.managed_read(context, Path::new(&plan.source.identity.path))?;
                }
            }
            nw_domain::plans::SourcePurpose::RetainedFolderCompanion { source } => {
                let snapshot = self.read_folder(context, &source.snapshot_id)?;
                let entry = snapshot.entries.get(source.index as usize);
                if managed
                    || snapshot.creator != plan.source.creator
                    || !entry.is_some_and(|entry| {
                        entry.outcome == nw_domain::ingest::FolderEntryOutcome::CompanionInventoried
                            && entry.identity.as_ref() == Some(&plan.source.identity)
                            && entry.source_object == plan.source.source_object
                    })
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Plan source differs from the retained folder companion",
                    ));
                }
            }
            _ => {}
        }
        self.root_authority(context, Path::new(&plan.source.identity.path), false)?;
        let path = self.path_with_purpose(
            context,
            Path::new(&plan.source.identity.path),
            false,
            Some(&plan.source.identity),
        )?;
        if let Some(object) = &plan.source.source_object {
            files::revalidate_source_object(&path, object)?;
        }
        for source in plan.external_sources() {
            let recorded: Asset = self
                .store
                .get(&named("asset", &source.id)?)?
                .ok_or_else(DomainError::object_not_found)?;
            self.object(context, &recorded.id, &recorded.creator)?;
            if recorded.id != source.id
                || recorded.identity != source.identity
                || recorded.source_object != source.source_object
            {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "External source differs from its registered identity",
                ));
            }
            let chosen = self.path(context, Path::new(&source.identity.path), false)?;
            if chosen != Path::new(&source.identity.path) {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "External source canonical path changed",
                ));
            }
            let object = source.source_object.as_ref().ok_or_else(|| {
                DomainError::new("INVALID_PLAN", "External source native identity is absent")
            })?;
            files::revalidate_source_object(&chosen, object)?;
        }
        Ok(path)
    }
    pub(super) fn root_authority(
        &self,
        context: &Context,
        canonical: &Path,
        write: bool,
    ) -> Result<()> {
        if let Some(profile) = self.policy(context)? {
            let roots = if write {
                &profile.write_roots
            } else {
                &profile.read_roots
            };
            if !roots
                .iter()
                .any(|root| canonical.starts_with(Path::new(root)))
            {
                return Err(DomainError::new(
                    "PATH_DENIED",
                    "Current profile has no grant for this native path",
                ));
            }
        }
        Ok(())
    }
    pub(super) fn check_media_namespace(&self, canonical: &Path, write: bool) -> Result<()> {
        if staging_path(canonical) {
            return Err(staging_denied());
        }
        if ["state", "runtime", "logs", "ingest"]
            .iter()
            .any(|name| canonical.starts_with(self.root.join(name)))
            || (write && canonical.starts_with(self.root.join("assets")))
        {
            return Err(DomainError::new(
                "PATH_DENIED",
                "Protected owner namespaces and managed objects are not media output targets",
            ));
        }
        if write
            && !canonical.starts_with(self.root.join("exports"))
            && (canonical.starts_with(&self.application_code_root)
                || self.engine.get().is_some_and(|configured| {
                    configured
                        .code_roots
                        .iter()
                        .any(|root| canonical.starts_with(root))
                }))
        {
            return Err(DomainError::new(
                "PATH_DENIED",
                "Application and component folders cannot receive media exports. Choose another destination.",
            ));
        }
        Ok(())
    }
    fn path_with_purpose(
        &self,
        context: &Context,
        path: &Path,
        write: bool,
        purpose: Option<&nw_domain::records::FileIdentity>,
    ) -> Result<PathBuf> {
        if staging_path(path) {
            return Err(staging_denied());
        }
        let canonical = if write {
            files::output_path(path)?
        } else {
            files::source_path(path)?
        };
        self.check_media_namespace(&canonical, write)?;
        if purpose.is_some_and(|identity| write || canonical != Path::new(&identity.path)) {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Captured input purpose does not match its canonical dependency",
            ));
        }
        if !write
            && purpose.is_none()
            && context.profile.is_some()
            && canonical.starts_with(self.root.join("assets"))
        {
            self.managed_read(context, &canonical)?;
        }
        self.root_authority(context, &canonical, write)?;
        Ok(canonical)
    }
}
