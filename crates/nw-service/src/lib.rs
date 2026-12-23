//! Shared development dispatch. No adapter owns a second selector implementation.
use nw_domain::{
    DomainError,
    commands::{self, Empty, IdInput, Request, ResolveInput, Response},
    projects::effects::DOCUMENTED_UNAVAILABLE_EFFECTS,
};
mod runtime;
pub use runtime::{
    ArtifactFrameGrant, ArtifactTransfer, BrowserProgramMonitorCapture, BrowserProgramTransfer,
    BrowserSegmentDelivery, Context, NativePreviewTrack, NativePreviewTransfer, Service,
};

pub use nw_domain::commands::ACTIVE_COMMANDS;
pub use nw_engine::BrowserMp4Part;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Principal {
    DiscoveryAgent,
    LocalUser,
}
#[derive(Debug, Clone, Default)]
pub struct CommandService;
impl CommandService {
    pub fn dispatch(&self, principal: Principal, request: Request) -> Response {
        let id = request.request_id.clone();
        let result = (|| {
            request.validate()?;
            if !ACTIVE_COMMANDS.contains(&request.command.id.as_str()) {
                return Err(DomainError::new(
                    "CAPABILITY_UNAVAILABLE",
                    "This operation awaits the protected owner/store/runtime integration gate; it is not offered as an implemented tool",
                ));
            }
            if principal == Principal::DiscoveryAgent
                && !["commands.list", "commands.schema"].contains(&request.command.id.as_str())
            {
                return Err(DomainError::new(
                    "PERMISSION_DENIED",
                    "Default agent profile is discovery-only; operating profiles remain under implementation",
                ));
            }
            if request.replay_scope.is_some() || request.idempotency_key.is_some() {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "These pure query commands do not accept durable-mutation identity",
                ));
            }
            match request.command.id.as_str() {
                "commands.list" => {
                    let _: Empty = commands::parse(request.params)?;
                    let registry = commands::active_registry();
                    let entries: Vec<_> = registry
                        .iter()
                        .map(commands::Descriptor::catalog_entry)
                        .collect();
                    Ok(serde_json::json!({
                        "commands": entries,
                        "documented_unavailable_effects": DOCUMENTED_UNAVAILABLE_EFFECTS,
                        "registry_fingerprint": commands::registry_fingerprint(),
                        "release": "development_only",
                        "full_release": "blocked"
                    }))
                }
                "commands.schema" => {
                    let params: IdInput = commands::parse(request.params)?;
                    if !ACTIVE_COMMANDS.contains(&params.id.as_str()) {
                        return Err(DomainError::new(
                            "CAPABILITY_UNAVAILABLE",
                            "Command is not implemented by this development dispatch",
                        ));
                    }
                    Ok(serde_json::to_value(commands::descriptor(&params.id))
                        .expect("descriptor serializes"))
                }
                "streams.clean.resolve" => {
                    let params: ResolveInput = commands::parse(request.params)?;
                    serde_json::to_value(nw_domain::mux::resolve(&params.streams, &params.intent)?)
                        .map_err(|e| DomainError::new("SERIALIZATION_FAILED", e.to_string()))
                }
                _ => Err(DomainError::new("UNKNOWN_COMMAND", "No handler")),
            }
        })();
        match result {
            Ok(value) => Response::success(&id, value),
            Err(error) => Response::error(&id, error),
        }
        .bounded()
    }
}
#[cfg(test)]
mod input_conformance;
#[cfg(test)]
#[path = "../../../test-support/schema_validation.rs"]
mod schema_validation;
#[cfg(test)]
fn project_schema_batch(suite: u16, expected: &[u16]) -> schema_validation::Batch {
    let schemas = schema_validation::COMMANDS
        .iter()
        .map(|id| {
            let response = CommandService.dispatch(
                Principal::DiscoveryAgent,
                Request::query("commands.schema", serde_json::json!({"id":id})),
            );
            assert!(
                response.ok && response.error.is_none(),
                "SCHEMA_DISCOVERY_SUCCESS"
            );
            assert!(
                serde_json::to_vec(&response)
                    .expect("SCHEMA_DISCOVERY_SERIALIZE")
                    .len()
                    <= commands::MAX_RESULT_BYTES,
                "SCHEMA_DISCOVERY_BOUND"
            );
            response
                .result
                .expect("SCHEMA_DISCOVERY_DESCRIPTOR")
                .get("result_schema")
                .expect("SCHEMA_DISCOVERY_DOCUMENT")
                .clone()
        })
        .collect();
    schema_validation::Batch::new(suite, expected, schemas)
}
#[cfg(test)]
mod schema_authorization;
#[cfg(test)]
mod schema_catalog;
#[cfg(test)]
mod schema_discovery;
#[cfg(test)]
mod schema_shapes;
#[cfg(test)]
mod tests {
    pub(super) fn catalog_fields(descriptor: &serde_json::Value) -> serde_json::Value {
        let mut fields = descriptor.as_object().expect("complete descriptor").clone();
        assert!(fields.remove("params_schema").is_some());
        fields.remove("result_schema");
        serde_json::Value::Object(fields)
    }

    #[test]
    fn discovery_agent_never_inherits_local_user_authority() {
        super::schema_discovery::discovery_agent_never_inherits_local_user_authority();
    }

    #[test]
    fn inert_future_operations_are_not_advertised() {
        super::schema_discovery::inert_future_operations_are_not_advertised();
    }
}
