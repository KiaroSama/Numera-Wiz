//! Authorize and render bounded reports from one registered media probe.
use super::*;
use nw_domain::{reports::registered_inventory, video_signaling::inspect};

impl Service {
    pub(super) fn registered_inventory(
        &self,
        context: &Context,
        input: registered_inventory::Input,
        cancellation: &CancellationToken,
    ) -> Result<Value> {
        self.registered_probe(
            context,
            &input.asset_id,
            registered_inventory::COMMAND,
            cancellation,
            |asset| value(&registered_inventory::render(asset, input.format)?),
        )
    }

    pub(super) fn declared_video_signaling(
        &self,
        context: &Context,
        input: inspect::Input,
        cancellation: &CancellationToken,
    ) -> Result<Value> {
        self.registered_probe(
            context,
            &input.asset_id,
            inspect::COMMAND,
            cancellation,
            |asset| value(&inspect::read(asset, input.stream_index)?),
        )
    }

    fn registered_probe(
        &self,
        context: &Context,
        asset_id: &str,
        command: &str,
        cancellation: &CancellationToken,
        render: impl FnOnce(&Asset) -> Result<Value>,
    ) -> Result<Value> {
        let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(command))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The media report is outside the current command grant",
            ));
        }
        let asset: Asset = self
            .store
            .get(&named("asset", asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &asset.id, &asset.creator)?;
        let registered = Path::new(&asset.identity.path);
        if self.path(context, registered, false)? != registered {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The registered media location resolved to a different path",
            ));
        }
        let report = render(&asset)?;
        if cancellation.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Media report cancelled before delivery",
            ));
        }
        Ok(report)
    }
}
