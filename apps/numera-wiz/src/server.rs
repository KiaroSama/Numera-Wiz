//! One owner process serves private IPC and the explicitly enabled public listener.
const LOG_TARGET: &str = module_path!();
const PUBLIC_LISTENER_CONFLICT: &str = "PUBLIC_LISTENER_CONFLICT";
const PUBLIC_LISTENER_BUSY: &str = "PUBLIC_LISTENER_BUSY";
const PUBLIC_LAUNCHER_HEARTBEAT: Duration = Duration::from_secs(15);
const PUBLIC_LEASE_DURATION: Duration = Duration::from_secs(90);
const PUBLIC_LAUNCHER_STARTUP: Duration = Duration::from_secs(600);
const PUBLIC_LAUNCHER_RETRY: Duration = Duration::from_secs(60);
const PUBLIC_LAUNCHER_BACKOFF: Duration = Duration::from_millis(250);
const PUBLIC_LISTENER_CONFLICT_PREFIX: &str = "A public listener is active at http://127.0.0.1:";
const PUBLIC_LISTENER_CONFLICT_SUFFIX: &str = ". Close its sessions before changing the port";
use crate::client::{LauncherRoute, OwnerRecord, registry_fingerprint};
mod artifacts;
mod browser;
mod http_routes;
mod listener;
mod native_preview;
mod program_preview;
mod response_body;
mod uploads;
use anyhow::{Context as _, Result};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use http_routes::router;
use listener::PublicListener;
use nw_domain::commands;
use nw_service::{Context, Service};
use response_body::ActiveBody;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex as SyncMutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::{
    net::TcpListener,
    sync::{Mutex, OwnedSemaphorePermit, Semaphore},
};
use tokio_util::sync::CancellationToken;

struct Lease {
    principal: String,
    profile: Option<String>,
    public: bool,
    listener_id: Option<uuid::Uuid>,
    launcher_phase: Option<LauncherPhase>,
    expires: Instant,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum LauncherPhase {
    Starting,
    Ready,
}
pub struct Owner {
    service: Arc<Service>,
    record: OwnerRecord,
    leases: Mutex<HashMap<String, Lease>>,
    public: Mutex<Option<PublicListener>>,
    public_active: Arc<AtomicUsize>,
    stop: CancellationToken,
    active: Arc<AtomicUsize>,
    idle_since: SyncMutex<Instant>,
    slots: Arc<Semaphore>,
    pairing: Mutex<HashMap<String, browser::Pairing>>,
}
fn failure(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(json!({"error":{"code":code,"message":message}})),
    )
        .into_response()
}
pub(crate) fn command_counts_as_activity(id: &str) -> bool {
    !matches!(
        id,
        "batches.inspect"
            | "batches.list"
            | "commands.list"
            | "commands.schema"
            | "jobs.inspect"
            | "jobs.list"
    )
}

fn refresh_idle_clocks(
    owner: &SyncMutex<Instant>,
    listener: Option<&SyncMutex<Instant>>,
    completed: Instant,
) {
    for idle in std::iter::once(owner).chain(listener) {
        let mut last = idle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *last = (*last).max(completed);
    }
}

#[derive(Clone)]
pub(crate) struct PublicMcpCompletion {
    owner: Arc<Owner>,
    listener_idle: Arc<SyncMutex<Instant>>,
    deadline: tokio::time::Instant,
    completed: Arc<std::sync::OnceLock<Instant>>,
}

impl PublicMcpCompletion {
    pub(crate) fn record(&self) {
        let completed = tokio::time::Instant::now();
        if completed < self.deadline {
            let _ = self.completed.set(completed.into_std());
        }
    }
}

struct Work {
    active: Arc<AtomicUsize>,
    public: Option<Arc<AtomicUsize>>,
    public_mcp: Option<PublicMcpCompletion>,
    _permit: OwnedSemaphorePermit,
}
impl Drop for Work {
    fn drop(&mut self) {
        if let Some(mcp) = &self.public_mcp
            && let Some(completed) = mcp.completed.get()
        {
            refresh_idle_clocks(
                &mcp.owner.idle_since,
                Some(mcp.listener_idle.as_ref()),
                *completed,
            );
        }
        self.active.fetch_sub(1, Ordering::AcqRel);
        if let Some(public) = &self.public {
            public.fetch_sub(1, Ordering::AcqRel);
        }
    }
}
pub async fn run_owner(
    root: PathBuf,
    components: Option<PathBuf>,
    logging_binding: nw_platform::logging::OwnerLoggingBinding,
) -> Result<()> {
    #[cfg(feature = "embedded-media")]
    let components = match components {
        Some(path) => Some(path),
        None => {
            let root = root.clone();
            Some(
                tokio::task::spawn_blocking(move || {
                    crate::portable_media::installed_for_owner_startup(&root)
                })
                .await??,
            )
        }
    };
    let binaries = components.map(|path| {
        (
            path.join(if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            }),
            path.join(if cfg!(windows) {
                "ffprobe.exe"
            } else {
                "ffprobe"
            }),
        )
    });
    let service = Service::open_application(root.clone(), binaries).await?;
    match service.store.prune_retired_recovery_probes() {
        Ok(0) => {}
        Ok(count) => tracing::info!(pruned_probes = count, "Removed retired recovery probes"),
        Err(error) => {
            tracing::warn!(code = %error.code, "Retired recovery probe cleanup skipped")
        }
    }
    if !logging_binding.bind_keepalive(service.clone()) {
        return Err(nw_domain::DomainError::new(
            "LOG_STORAGE_ERROR",
            "Protected owner log handoff could not be confirmed",
        )
        .into());
    }
    nw_platform::logging::bind_owner(service.store.root_id(), &service.epoch)?;
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let exe = std::env::current_exe()?;
    let build = tokio::task::spawn_blocking(move || {
        nw_platform::files::identity(&exe, &CancellationToken::new()).inspect_err(|error| {
            tracing::error!(stage = "executable_identity", code = %error.code, "Owner startup stage failed");
        })
    })
    .await??
    .sha256;
    let record = OwnerRecord {
        canonical_root: nw_platform::files::path_text(&root)?,
        root_id: service.store.root_id().into(),
        epoch: service.epoch.clone(),
        build,
        release_id: Some(crate::client::shared_build_id()),
        registry: registry_fingerprint(),
        port,
        bearer: format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ),
    };
    let runtime = nw_platform::security::private_directory(&root.join("runtime"))
        .inspect_err(|error| {
            tracing::error!(stage = "runtime_directory", code = %error.code, "Owner startup stage failed");
        })?;
    nw_platform::security::write_private(
        &runtime.join("owner.json"),
        &serde_json::to_vec(&record)?,
        true,
    )
    .inspect_err(|error| {
        tracing::error!(stage = "owner_record_publish", code = %error.code, "Owner startup stage failed");
    })?;
    let owner = Arc::new(Owner {
        service,
        record,
        leases: Mutex::new(HashMap::new()),
        public: Mutex::new(None),
        public_active: Arc::new(AtomicUsize::new(0)),
        stop: CancellationToken::new(),
        active: Arc::new(AtomicUsize::new(0)),
        idle_since: SyncMutex::new(Instant::now()),
        slots: Arc::new(Semaphore::new(32)),
        pairing: Mutex::new(HashMap::new()),
    });
    tokio::spawn(owner.clone().monitor());
    tracing::info!(port,epoch=%owner.record.epoch,"Protected owner ready; credential omitted");
    axum::serve(
        listener,
        router(owner.clone(), port, owner.stop.clone(), None),
    )
    .with_graceful_shutdown(owner.stop.clone().cancelled_owned())
    .await?;
    // The logging worker retains Service ownership until its Rotation is closed,
    // even after these drained route/worker references and this local Arc drop.
    tracing::info!("Owner idle grace completed");
    Ok(())
}
pub async fn serve(
    client: crate::client::NativeClient,
    port: u16,
    token_file: PathBuf,
    profile: String,
) -> Result<()> {
    serve_browser(client, port, Some(token_file), profile, false).await
}
pub(crate) fn public_listener_conflict_endpoint(error: &nw_domain::DomainError) -> Option<String> {
    if error.code != PUBLIC_LISTENER_CONFLICT {
        return None;
    }
    let port = error
        .message
        .strip_prefix(PUBLIC_LISTENER_CONFLICT_PREFIX)?
        .strip_suffix(PUBLIC_LISTENER_CONFLICT_SUFFIX)?
        .parse::<u16>()
        .ok()?;
    Some(format!("http://127.0.0.1:{port}"))
}

fn listener_busy(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<nw_domain::DomainError>()
        .is_some_and(|error| error.code == PUBLIC_LISTENER_BUSY)
}

async fn settle_public_launcher_phase(
    client: &crate::client::NativeClient,
    owner: &OwnerRecord,
    lease: &str,
    listener_id: uuid::Uuid,
    phase: LauncherPhase,
    expires: tokio::time::Instant,
) -> Result<()> {
    let request =
        json!({"id":lease,"public":true,"listener_id":listener_id,"launcher_phase":phase});
    while tokio::time::Instant::now() < expires {
        let result = tokio::time::timeout_at(
            expires,
            client.public_launcher_request(owner, LauncherRoute::Lease, request.clone()),
        )
        .await;
        if tokio::time::Instant::now() >= expires {
            break;
        }
        match result {
            Ok(Ok(_)) => return Ok(()),
            Ok(Err(error)) if listener_busy(&error) => {
                tokio::time::sleep_until(
                    (tokio::time::Instant::now() + PUBLIC_LAUNCHER_BACKOFF).min(expires),
                )
                .await;
            }
            Ok(Err(error)) => return Err(error),
            Err(_) => break,
        }
    }
    Err(nw_domain::DomainError::new(
        PUBLIC_LISTENER_BUSY,
        "The startup listener lease did not settle within its deadline",
    )
    .into())
}

async fn maintain_public_launcher_lease(
    client: &crate::client::NativeClient,
    owner: &OwnerRecord,
    lease: &str,
    listener_id: uuid::Uuid,
    mut next_heartbeat: tokio::time::Instant,
    shutdown: impl std::future::Future,
) -> Result<()> {
    let heartbeat = json!({"id":lease,"public":true,"listener_id":listener_id});
    let mut retry_until = None;
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            biased;
            _ = &mut shutdown => return Ok(()),
            _ = tokio::time::sleep_until(next_heartbeat) => {}
        }
        let started = tokio::time::Instant::now();
        let expires = *retry_until.get_or_insert(started + PUBLIC_LAUNCHER_RETRY);
        let result = tokio::select! {
            biased;
            _ = &mut shutdown => return Ok(()),
            _ = tokio::time::sleep_until(expires) => {
                return Err(nw_domain::DomainError::new(
                    PUBLIC_LISTENER_BUSY,
                    "Public listener renewal did not settle within its retry window",
                ).into());
            }
            result = client.public_launcher_request(owner, LauncherRoute::Lease, heartbeat.clone()) => result,
        };
        match result {
            Ok(_) => {
                retry_until = None;
                next_heartbeat = tokio::time::Instant::now() + PUBLIC_LAUNCHER_HEARTBEAT;
            }
            Err(error) if listener_busy(&error) => {
                next_heartbeat =
                    (tokio::time::Instant::now() + PUBLIC_LAUNCHER_BACKOFF).min(expires);
            }
            Err(error) => return Err(error),
        }
    }
}

pub async fn serve_browser(
    client: crate::client::NativeClient,
    port: u16,
    token_file: Option<PathBuf>,
    profile: String,
    open_browser: bool,
) -> Result<()> {
    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);
    // Register the handler before a caller can observe the public credential.
    tokio::select! {
        biased;
        signal = &mut shutdown => return signal.map_err(Into::into),
        _ = std::future::ready(()) => {}
    }
    serve_browser_until(client, port, token_file, profile, open_browser, shutdown).await
}

async fn shutdown_pending(signal: std::pin::Pin<&mut impl std::future::Future>) -> bool {
    tokio::select! {
        biased;
        _ = signal => true,
        _ = std::future::ready(()) => false,
    }
}

async fn serve_browser_until(
    client: crate::client::NativeClient,
    port: u16,
    token_file: Option<PathBuf>,
    profile: String,
    open_browser: bool,
    shutdown: impl std::future::Future,
) -> Result<()> {
    if token_file.is_none() && !open_browser {
        anyhow::bail!(
            "Choose --open-browser for paired UI or --token-file for a scoped HTTP client"
        );
    }
    let lease = uuid::Uuid::new_v4().to_string();
    tokio::pin!(shutdown);
    let owner = tokio::select! {
        biased;
        _ = &mut shutdown => return Ok(()),
        owner = client.attach() => owner?,
    };
    let result = async {
        if shutdown_pending(shutdown.as_mut()).await {
            return Ok(());
        }
        // Initial admission can create this UUID, so settle it before release.
        client
            .public_launcher_request(&owner, LauncherRoute::Lease, json!({"id":lease,"public":true}))
            .await?;
        if shutdown_pending(shutdown.as_mut()).await {
            return Ok(());
        }
        let endpoint = tokio::select! {
            biased;
            _ = &mut shutdown => return Ok(()),
            endpoint = client.public_launcher_request(
                &owner, LauncherRoute::Listener, json!({"port":port})
            ) => endpoint?,
        };
        let listener_id = endpoint["listener_id"]
            .as_str()
            .and_then(|id| uuid::Uuid::parse_str(id).ok())
            .context("Public listener identity missing")?;
        let starting = tokio::time::Instant::now();
        let setup_deadline = starting + PUBLIC_LAUNCHER_STARTUP;
        tokio::select! {
            biased;
            _ = &mut shutdown => return Ok(()),
            starting = settle_public_launcher_phase(
                &client,
                &owner,
                &lease,
                listener_id,
                LauncherPhase::Starting,
                starting + PUBLIC_LAUNCHER_RETRY,
            ) => starting?,
        }
        if let Some(token_file) = &token_file {
            if token_file.try_exists()? {
                return Err(nw_domain::DomainError::new(
                    "OUTPUT_COLLISION",
                    "Credential issuance requires a new token file",
                )
                .into());
            }
            if shutdown_pending(shutdown.as_mut()).await {
                return Ok(());
            }
            // Issuance can commit before its reply. Keep the exact result for compensation.
            let token = client.issue_public_credential_once(&owner, &profile, port).await?;
            if shutdown_pending(shutdown.as_mut()).await {
                crate::access::credential_file::discard_unpublished(&client, &token).await?;
                return Ok(());
            }
            crate::access::credential_file::publish(&client, token_file, &token).await?;
        }
        let mut pairing_failed = false;
        if open_browser {
            if shutdown_pending(shutdown.as_mut()).await {
                return Ok(());
            }
            let paired = tokio::select! {
                biased;
                _ = &mut shutdown => return Ok(()),
                paired = client.public_launcher_request(
                    &owner, LauncherRoute::Pair, json!({"profile":profile})
                ) => paired,
            };
            let paired = async {
                let paired = paired?;
                let url = paired["url"].as_str().context("Pairing URL missing")?;
                let lifetime = paired["expires_in_seconds"]
                    .as_u64()
                    .filter(|seconds| (1..=PUBLIC_LAUNCHER_RETRY.as_secs()).contains(seconds))
                    .context("Pairing lifetime missing")?;
                browser::launch(url, Duration::from_secs(lifetime)).await
            };
            let paired = tokio::select! {
                biased;
                _ = &mut shutdown => return Ok(()),
                result = paired => result,
            };
            if let Err(error) = paired {
                if token_file.is_none() {
                    return Err(error);
                }
                pairing_failed = true;
            }
        }
        let handoff_deadline = (tokio::time::Instant::now() + PUBLIC_LAUNCHER_RETRY).min(setup_deadline);
        let ready = tokio::select! {
            biased;
            // A late Ready can only update an existing lease. It cannot undo release.
            _ = &mut shutdown => return Ok(()),
            ready = settle_public_launcher_phase(
                &client,
                &owner,
                &lease,
                listener_id,
                LauncherPhase::Ready,
                handoff_deadline,
            ) => ready,
        };
        if let Err(error) = ready {
            if token_file.is_some() {
                tracing::warn!("The token file was written, but the scoped HTTP listener could not be confirmed ready.");
            }
            return Err(error);
        }
        if pairing_failed {
            tracing::warn!(
                "Browser setup failed. The token file is ready and the scoped HTTP listener remains active."
            );
        }
        tracing::info!(endpoint=%endpoint["endpoint"],"Scoped HTTP API/MCP ready; credential omitted");
        maintain_public_launcher_lease(
            &client,
            &owner,
            &lease,
            listener_id,
            tokio::time::Instant::now() + PUBLIC_LAUNCHER_HEARTBEAT,
            shutdown,
        )
        .await
    }
    .await;
    client.release_public_launcher_lease(&owner, &lease).await;
    result
}

#[cfg(test)]
#[path = "server/tests.rs"]
mod test_cases;

#[cfg(test)]
mod program_preview_tests;

#[cfg(test)]
mod server_cli_coverage_tests;

#[cfg(test)]
mod server_preview_browser_tests;

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn actual_http_checks_host_origin_bearer_and_profile() {
        super::test_cases::actual_http_checks_host_origin_bearer_and_profile().await;
    }
}
