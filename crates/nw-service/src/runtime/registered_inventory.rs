//! Owner authorization and immutable delivery for the registered media inventory.
use super::*;
use nw_domain::reports::registered_inventory;

impl Service {
    pub(super) fn registered_inventory(
        &self,
        context: &Context,
        input: registered_inventory::Input,
        cancellation: &CancellationToken,
    ) -> Result<Value> {
        let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(&context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(registered_inventory::COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The media report is outside the current command grant",
            ));
        }
        let asset: Asset = self
            .store
            .get(&named("asset", &input.asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &asset.id, &asset.creator)?;
        let registered = Path::new(&asset.identity.path);
        if self.path(context, registered, false)? != registered {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The registered media location resolved to a different path",
            ));
        }
        let report = registered_inventory::render(&asset)?;
        if cancellation.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Media report cancelled before delivery",
            ));
        }
        value(&report)
    }
}
