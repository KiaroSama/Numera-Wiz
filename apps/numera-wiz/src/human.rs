//! Ordinary composable CLI commands lower to the existing canonical request port.
mod asset_presets;
#[cfg(test)]
mod bin_rename_tests;
#[cfg(test)]
mod case_helpers;
#[cfg(test)]
mod contract_cases;
mod delivery;
mod events;
mod maintenance;
mod media_options;
mod media_requests;
mod preparation;
mod preview_export;
mod projects;
mod timeline;
mod viewport;
mod workflow_options;
use anyhow::Result;
use clap::{Args, Subcommand};
#[cfg(test)]
use delivery::inline_destination;
pub use delivery::run;
pub use events::Events;
pub use maintenance::Maintenance;
pub use media_options::*;
use nw_domain::{
    DomainError,
    commands::{self, Request, Response},
    mux::CleanIntent,
};
pub use preparation::prepare;
pub use projects::{Bins, Clips, History, Markers, Projects, Sequences, Tracks};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
pub use timeline::Timeline;
pub use workflow_options::*;

#[derive(Args)]
pub struct MutationIdentity {
    /// Retain this principal-bound scope when retrying the operation.
    #[arg(long)]
    replay_scope: String,
    /// Reuse this exact key and parameters after a lost response.
    #[arg(long)]
    idempotency_key: String,
    #[arg(long)]
    request_id: Option<String>,
}
impl MutationIdentity {
    fn apply(self, request: &mut Request) -> Result<()> {
        request.request_id = match self.request_id {
            Some(id) => id,
            None => {
                let bytes = serde_json::to_vec(&(
                    &request.command.id,
                    &self.replay_scope,
                    &self.idempotency_key,
                ))?;
                format!("cli-{}", hex::encode(Sha256::digest(bytes)))
            }
        };
        request.replay_scope = Some(self.replay_scope);
        request.idempotency_key = Some(self.idempotency_key);
        Ok(())
    }
}
#[derive(Args)]
pub struct Page {
    #[arg(long, default_value_t = 128)]
    limit: u32,
    #[arg(long)]
    cursor: Option<String>,
    #[arg(long, conflicts_with = "cursor")]
    replace_snapshot: Option<String>,
}
impl Page {
    pub(crate) fn params(self) -> Value {
        json!({"limit":self.limit,"cursor":self.cursor,"replace_snapshot":self.replace_snapshot})
    }
}
#[derive(Args)]
pub struct ProbePolicy {
    #[arg(long, conflicts_with = "disable_probe_timeout")]
    probe_timeout_seconds: Option<u32>,
    #[arg(long)]
    disable_probe_timeout: bool,
}
impl ProbePolicy {
    fn apply(self, params: &mut Value) -> Result<()> {
        let policy = match (self.probe_timeout_seconds, self.disable_probe_timeout) {
            (Some(seconds), false) => {
                Some(nw_domain::execution::DeadlinePolicy::Finite { seconds })
            }
            (None, true) => Some(nw_domain::execution::DeadlinePolicy::Disabled),
            (None, false) => None,
            _ => {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Choose one explicit probe timeout policy",
                )
                .into());
            }
        };
        if let Some(policy) = policy {
            policy.duration()?;
            params["probe_timeout"] = serde_json::to_value(policy)?;
        }
        Ok(())
    }
}
mod effects_options;
pub use effects_options::Effects;
mod gpu_options;
pub use gpu_options::Gpu;
pub enum Command {
    Effects(Effects),
    Gpu(Gpu),
    Projects(Projects),
    Bins(Bins),
    Sequences(Sequences),
    Timeline(Timeline),
    Clips(Clips),
    Tracks(Tracks),
    Markers(Markers),
    History(History),
    Shortcuts(Shortcuts),
    Events(Events),
    Media(Media),
    Previews(Previews),
    Chapters(Chapters),
    Interchange(Interchange),
    Metadata(Metadata),
    VideoSignaling(VideoSignaling),
    Disposition(Disposition),
    Assets(Assets),
    Streams(Streams),
    Plans(Plans),
    Jobs(Jobs),
    Batches(Batches),
    Logs(Logs),
    Maintenance(Maintenance),
    Discovery(Option<Discovery>),
    Op {
        command_id: String,
        params: Option<String>,
        file: Option<PathBuf>,
    },
}
fn native_path(path: &Path) -> Result<String> {
    Ok(nw_platform::files::path_text(&std::path::absolute(path)?)?)
}
fn document(path: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take((commands::MAX_COMMAND_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > commands::MAX_COMMAND_BYTES {
        return Err(DomainError::new("RESOURCE_LIMIT", "CLI document exceeds 1 MiB").into());
    }
    Ok(commands::decode_json(&bytes)?)
}
fn intent(path: &Path) -> Result<Value> {
    let value: CleanIntent = commands::parse(document(path)?)?;
    Ok(serde_json::to_value(value)?)
}
fn query(id: &str, params: Value) -> Request {
    let mut request = Request::query(id, params);
    request.request_id = format!("cli-{}", uuid::Uuid::new_v4());
    request
}
#[cfg(test)]
#[path = "human/preparation_mcp_coverage_tests.rs"]
mod preparation_mcp_coverage_tests;
#[cfg(test)]
#[path = "human/scene_notes_checks.rs"]
mod scene_notes_checks;
#[cfg(test)]
mod tests {
    #[test]
    fn durable_cli_retry_keeps_identity_and_never_allocates_a_fresh_scope() {
        super::contract_cases::durable_cli_retry_keeps_identity_and_never_allocates_a_fresh_scope();
    }
}
