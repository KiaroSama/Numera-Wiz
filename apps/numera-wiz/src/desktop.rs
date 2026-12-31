//! Start the Tauri v2 desktop shell or reject headless CLI-only builds cleanly.
use crate::client::NativeClient;
use anyhow::Result;

#[cfg(all(test, feature = "desktop"))]
pub(crate) mod credentials;

#[cfg(not(feature = "desktop"))]
pub(super) async fn run(_client: NativeClient) -> Result<()> {
    Err(nw_domain::DomainError::new(
        "CAPABILITY_UNAVAILABLE",
        "This CI artifact is headless. Use commands/request/bridge/doctor, or select the desktop artifact.",
    )
    .into())
}

#[cfg(feature = "desktop")]
pub(super) async fn run(client: NativeClient) -> Result<()> {
    crate::desktop_tauri::run(client).await
}
