//! Move one authorized owner request through its command groups without cloning it.
use super::*;

mod project_commands;
mod registered_media;
mod retained_work;
mod session_tools;

pub(super) struct DispatchInput<'a> {
    pub(super) context: Context,
    pub(super) request: Request,
    pub(super) cancellation: CancellationToken,
    pub(super) guard: Option<std::sync::MutexGuard<'a, ()>>,
    pub(super) policy: Option<AccessProfile>,
    pub(super) now: u64,
    pub(super) runtime: tokio::runtime::Handle,
    pub(super) params: Value,
}

#[cfg(test)]
#[path = "command_routes/routes_coverage_tests.rs"]
mod routes_coverage_tests;

#[cfg(test)]
#[path = "command_routes/v13_routes_tests.rs"]
mod v13_routes_tests;
