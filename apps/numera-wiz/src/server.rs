//! One owner process serves private IPC and the explicitly enabled public listener.
const LOG_TARGET: &str = module_path!();
const PUBLIC_LISTENER_CONFLICT: &str = "PUBLIC_LISTENER_CONFLICT";
const PUBLIC_LISTENER_CONFLICT_PREFIX: &str = "A public listener is active at http://127.0.0.1:";
const PUBLIC_LISTENER_CONFLICT_SUFFIX: &str = ". Close its sessions before changing the port";
use crate::client::{OwnerRecord, registry_fingerprint};
mod artifacts;
mod browser;
mod http_routes;
mod listener;
mod native_preview;
mod program_preview;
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
use serde::Deserialize;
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
    expires: Instant,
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
struct ActiveBody {
    deadline: std::pin::Pin<Box<tokio::time::Sleep>>,
    finished: bool,
    body: std::pin::Pin<Box<axum::body::Body>>,
    _work: Work,
}
impl http_body::Body for ActiveBody {
    type Data = bytes::Bytes;
    type Error = axum::Error;
    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<std::result::Result<http_body::Frame<Self::Data>, Self::Error>>>
    {
        let state = self.get_mut();
        if state.finished {
            return std::task::Poll::Ready(None);
        }
        if std::future::Future::poll(state.deadline.as_mut(), context).is_ready() {
            state.finished = true;
            return std::task::Poll::Ready(Some(Err(axum::Error::new(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Response stream deadline exceeded",
            )))));
        }
        let frame = state.body.as_mut().poll_frame(context);
        if matches!(frame, std::task::Poll::Ready(None)) {
            state.finished = true;
        }
        frame
    }
    fn is_end_stream(&self) -> bool {
        self.finished || self.body.is_end_stream()
    }
    fn size_hint(&self) -> http_body::SizeHint {
        self.body.size_hint()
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

pub async fn serve_browser(
    client: crate::client::NativeClient,
    port: u16,
    token_file: Option<PathBuf>,
    profile: String,
    open_browser: bool,
) -> Result<()> {
    if token_file.is_none() && !open_browser {
        anyhow::bail!(
            "Choose --open-browser for paired UI or --token-file for a scoped HTTP client"
        );
    }
    let lease = uuid::Uuid::new_v4().to_string();
    let result = async {
        client
            .internal("internal/lease", json!({"id":lease,"public":true}))
            .await?;
        let endpoint = client
            .internal("internal/public", json!({"port":port}))
            .await?;
        let listener_id = endpoint["listener_id"]
            .as_str()
            .and_then(|id| uuid::Uuid::parse_str(id).ok())
            .context("Public listener identity missing")?;
        if let Some(token_file) = token_file {
            if token_file.try_exists()? {
                return Err(nw_domain::DomainError::new(
                    "OUTPUT_COLLISION",
                    "Credential issuance requires a new token file",
                )
                .into());
            }
            let issued = client
                .internal(
                    "internal/credential",
                    json!({"profile":profile,"port":port}),
                )
                .await?;
            let token = issued["bearer"].as_str().context("Scoped bearer missing")?;
            crate::access::credential_file::publish(&client, &token_file, token).await?;
        }
        if open_browser {
            let paired = client
                .internal("internal/pair", json!({"profile":profile}))
                .await?;
            browser::launch(paired["url"].as_str().context("Pairing URL missing")?).await?;
        }
        tracing::info!(endpoint=%endpoint["endpoint"],"Scoped HTTP API/MCP ready; credential omitted");
        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => break,
                _ = tokio::time::sleep(Duration::from_secs(15)) => {
                    client.internal(
                        "internal/lease",
                        json!({"id":lease,"public":true,"listener_id":listener_id}),
                    ).await?;
                }
            }
        }
        Ok(())
    }
    .await;
    client.release_public_launcher_lease(&lease).await;
    result
}

#[cfg(test)]
#[path = "server/tests.rs"]
mod test_cases;

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn actual_http_checks_host_origin_bearer_and_profile() {
        super::test_cases::actual_http_checks_host_origin_bearer_and_profile().await;
    }
}
