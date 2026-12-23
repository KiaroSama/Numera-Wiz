//! Principal-scoped saved asset view settings and atomic replay acceptance.
use super::*;
use nw_domain::projects::{EntityId, asset_presets as model};

impl Service {
    fn asset_preset_record(&self, context: &Context) -> Result<(String, model::State)> {
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|profile| !profile.allows_command(model::LIST))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The current profile cannot read saved asset views",
            ));
        }
        let key = named("asset-view-presets", &context.principal)?;
        let state = self.store.get(&key)?.unwrap_or_default();
        Ok((key, state))
    }

    pub(super) fn read_asset_presets(&self, context: &Context) -> Result<model::Catalog> {
        self.asset_preset_record(context)?.1.catalog()
    }

    pub(super) fn change_asset_preset(
        &self,
        context: &Context,
        request: &Request,
        params: Value,
    ) -> Result<Response> {
        let (expected, change) = match request.command.id.as_str() {
            model::SAVE => {
                let model::Save {
                    expected_revision,
                    name,
                    options,
                } = commands::parse(params)?;
                let id = EntityId::parse(Uuid::new_v4().to_string())?;
                (
                    expected_revision,
                    model::Change::Save {
                        preset: model::Preset { id, name, options },
                    },
                )
            }
            model::RENAME => {
                let model::Rename {
                    expected_revision,
                    preset_id,
                    name,
                } = commands::parse(params)?;
                (expected_revision, model::Change::Rename { preset_id, name })
            }
            model::REMOVE => {
                let model::Remove {
                    expected_revision,
                    preset_id,
                } = commands::parse(params)?;
                (expected_revision, model::Change::Remove { preset_id })
            }
            _ => unreachable!("Only typed saved asset view mutations use this handler"),
        };
        let (key, state) = self.asset_preset_record(context)?;
        let (state, catalog) = state.change(expected, change)?;
        self.store.commit_with_clock(
            &context.principal,
            request,
            || self.clock.now(),
            value(&catalog)?,
            &[(key, value(&state)?)],
        )
    }
}
