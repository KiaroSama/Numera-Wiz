use super::*;
use nw_domain::contact_sheet::{COMMAND, Export, Input};

impl Service {
    pub(in crate::runtime) fn measure_source_contact_sheet(
        &self,
        context: &Context,
        input: Input,
        cancel: CancellationToken,
    ) -> Result<Export> {
        nw_domain::projects::validate_id(&input.asset_id)?;
        let key = named("asset", &input.asset_id)?;
        let (asset, record_hash) = self
            .store
            .registered_asset_record(&key)?
            .ok_or_else(DomainError::object_not_found)?;
        let source = self.hold_analysis_asset(context, &asset)?;
        let scratch = self.root.join("runtime").join("contact-sheet");
        let (sheet, source) = tokio::runtime::Handle::current().block_on(
            self.engine()?
                .source_contact_sheet(&asset, source, input, scratch, cancel.clone()),
        )?;
        let _delivery = lock_media_mutation(&self.mutation, &cancel, || Ok(()))?;
        self.revalidate_analysis_access(context, &[&asset], COMMAND, &cancel)?;
        let registered_path = Path::new(&asset.identity.path);
        if self.path(context, registered_path, false)? != registered_path
            || self.store.project_fact_hash(&key)? != record_hash
        {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The registered contact sheet source authority changed",
            ));
        }
        source.revalidate()?;
        Ok(sheet)
    }
}
