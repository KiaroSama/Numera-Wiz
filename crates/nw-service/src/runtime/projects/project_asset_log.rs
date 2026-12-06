//! Logging annotations use current project, asset and read-root authority.
use super::*;

impl Service {
    pub(in crate::runtime) fn project_asset_log(
        &self,
        context: &Context,
        request: &Request,
        input: asset_log::InspectInput,
    ) -> Result<asset_log::Observation> {
        let reference = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Project context required"))?;
        let read = self.read_project(context, &reference.id, ObjectAction::Read)?;
        if read.header().revision != input.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project asset log revision changed",
            ));
        }
        self.authorized_logging_asset(context, &input.asset_id)?;
        let root = read.entity(&read.header().root_bin_id)?;
        let fields: asset_log::RootField = root.payload("bin")?;
        fields.validate()?;
        Ok(asset_log::Observation {
            project_id: read.header().id.clone(),
            revision: input.revision,
            fields: fields
                .items
                .get(&input.asset_id)
                .cloned()
                .unwrap_or_default(),
            asset_id: input.asset_id,
        })
    }

    pub(super) fn authorized_logging_asset(
        &self,
        context: &Context,
        id: &EntityId,
    ) -> Result<(String, String)> {
        let key = named("asset", id.as_str())?;
        let (asset, digest) = self
            .store
            .registered_asset_record(&key)?
            .ok_or_else(DomainError::object_not_found)?;
        if asset.id != id.as_str() {
            return Err(DomainError::object_not_found());
        }
        self.object(context, &asset.id, &asset.creator)?;
        self.path(context, Path::new(&asset.identity.path), false)?;
        Ok((key, digest))
    }
}
