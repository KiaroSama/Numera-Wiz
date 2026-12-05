//! Prepare one selected file using normal intake and retain its lease until project acceptance.
use super::*;
use nw_domain::{
    execution::{CleanupLimits, DeadlinePolicy},
    projects::import_place as model,
};

pub(super) struct PreparedImport {
    pub(super) asset: Asset,
    stamp: files::SourceStamp,
    upload_id: Option<String>,
    deadline: DeadlinePolicy,
}

impl Service {
    fn admit_project_import(&self, context: &Context, deadline: DeadlinePolicy) -> Result<()> {
        if self.policy(context)?.as_ref().is_some_and(|profile| {
            !profile.allows_command("assets.register") || !profile.allows_asset(&context.principal)
        }) {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Import and place requires current asset registration authority",
            ));
        }
        self.admit_probe_timeout(context, deadline)
    }

    pub(super) fn prepare_project_import(
        &self,
        context: &Context,
        input: model::Input,
        cancel: &CancellationToken,
    ) -> Result<(ProjectEditIntent, PreparedImport)> {
        input.validate()?;
        let deadline = input
            .media
            .probe_timeout
            .unwrap_or(CleanupLimits::default().probe);
        self.admit_project_import(context, deadline)?;
        let upload = input
            .media
            .upload_id
            .as_ref()
            .map(|id| self.resolve_upload_reference(context, id))
            .transpose()?;
        let path = if let Some((identity, _)) = &upload {
            self.path(context, Path::new(&identity.path), false)?
        } else {
            let path = input
                .media
                .path
                .as_deref()
                .ok_or_else(|| domain::invalid("Missing native file"))?;
            self.path(context, Path::new(path), false)?
        };
        let upload_id = input.media.upload_id.clone();
        let stamp = files::SourceStamp::capture_resolved(&path)?;
        #[cfg(test)]
        self.preflight_started();
        let (mut asset, stamp) = tokio::runtime::Handle::current().block_on(
            self.engine()?.register_held_with_policy(
                stamp,
                context.principal.clone(),
                deadline,
                model::MAX_MEDIA_BYTES,
                cancel.clone(),
            ),
        )?;
        if let Some((identity, name)) = upload {
            if asset.identity != identity {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Uploaded bytes differ from the verified intake",
                ));
            }
            asset.display_name = name;
        }
        if Path::new(&asset.identity.path) != path.as_path() {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The admitted import path changed during probe",
            ));
        }
        let mut binding = registered_binding(&asset, input.stream_index)?;
        validate_asset_relative_place_window(&asset, input.stream_index, &input.source_range)?;
        record_placement_clock(
            &mut binding,
            &asset,
            &input.source_range,
            Some(PlaceSourceClock::AssetRelative),
        )?;
        let intent = ProjectEditIntent::Place(Box::new(input.placement(asset.id.clone())), binding);
        Ok((
            intent,
            PreparedImport {
                asset,
                stamp,
                upload_id,
                deadline,
            },
        ))
    }

    pub(super) fn revalidate_project_import(
        &self,
        context: &Context,
        selected: &PreparedImport,
    ) -> Result<()> {
        self.admit_project_import(context, selected.deadline)?;
        let path = Path::new(&selected.asset.identity.path);
        self.root_authority(context, path, false)?;
        if self.path(context, path, false)? != path {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Imported path changed before acceptance",
            ));
        }
        if let Some(id) = &selected.upload_id {
            let (current, name) = self.resolve_upload_reference(context, id)?;
            if current != selected.asset.identity || name != selected.asset.display_name {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Verified upload changed before acceptance",
                ));
            }
        }
        selected.stamp.revalidate()
    }
}
