//! Native adapters reconnect to the selected owner without lending owner authority to an agent.
const LOG_TARGET: &str = module_path!();
mod credential_issuance;
mod download;
#[cfg(all(test, feature = "desktop"))]
mod native_audio;
#[cfg(all(test, feature = "desktop"))]
mod native_picture;
mod owner_connection;
pub(crate) use owner_connection::LauncherRoute;
mod preview_delivery;
use anyhow::{Context as _, Result};
use nw_domain::{
    DomainError,
    commands::{Request, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{io::AsyncReadExt, sync::Mutex};

const OWNER_STARTUP_FRAME_LIMIT: usize = 512;
pub(crate) const CREDENTIAL_RELEASE_ADMISSION_REFUSED: &str = "x-numera-release-admission-refused";

// Only the owned __owner child's stdout carries this failure-only private frame.
// These finite fields cannot carry error text or any owner/request identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OwnerStartupStage {
    OwnerLogActivation,
    PostLogActivation,
}
impl OwnerStartupStage {
    fn as_str(self) -> &'static str {
        match self {
            Self::OwnerLogActivation => "owner_log_activation",
            Self::PostLogActivation => "post_log_activation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum OwnerStartupCode {
    OwnerBusy,
    LogFileUnowned,
    OwnerIdentityConflict,
    FilesystemError,
    ComponentChanged,
    LogStorageError,
    InsecureDataRoot,
    RestorationUnavailable,
    OtherDomain,
    AdapterError,
}
impl OwnerStartupCode {
    fn from_error(error: &anyhow::Error) -> Self {
        match error.downcast_ref::<nw_domain::DomainError>() {
            Some(error) => match error.code.as_str() {
                "OWNER_BUSY" => Self::OwnerBusy,
                "LOG_FILE_UNOWNED" => Self::LogFileUnowned,
                "OWNER_IDENTITY_CONFLICT" => Self::OwnerIdentityConflict,
                "FILESYSTEM_ERROR" => Self::FilesystemError,
                "COMPONENT_CHANGED" => Self::ComponentChanged,
                "LOG_STORAGE_ERROR" => Self::LogStorageError,
                "INSECURE_DATA_ROOT" => Self::InsecureDataRoot,
                "RESTORATION_UNAVAILABLE" => Self::RestorationUnavailable,
                _ => Self::OtherDomain,
            },
            None => Self::AdapterError,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::OwnerBusy => "OWNER_BUSY",
            Self::LogFileUnowned => "LOG_FILE_UNOWNED",
            Self::OwnerIdentityConflict => "OWNER_IDENTITY_CONFLICT",
            Self::FilesystemError => "FILESYSTEM_ERROR",
            Self::ComponentChanged => "COMPONENT_CHANGED",
            Self::LogStorageError => "LOG_STORAGE_ERROR",
            Self::InsecureDataRoot => "INSECURE_DATA_ROOT",
            Self::RestorationUnavailable => "RESTORATION_UNAVAILABLE",
            Self::OtherDomain => "OTHER_DOMAIN",
            Self::AdapterError => "ADAPTER_ERROR",
        }
    }

    fn attachment_error(self) -> Option<DomainError> {
        let message = match self {
            Self::FilesystemError => {
                "A filesystem operation failed while starting the selected data root. Check free space and write access."
            }
            Self::ComponentChanged => {
                "The installed portable media does not match this executable."
            }
            Self::RestorationUnavailable => {
                "The selected data root cannot provide the required durable storage operations. Select a supported local volume with --data-dir."
            }
            _ => return None,
        };
        Some(DomainError::new(self.as_str(), message))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerStartupDiagnostic {
    schema_version: u8,
    stage: OwnerStartupStage,
    code: OwnerStartupCode,
}
impl OwnerStartupDiagnostic {
    fn frame(self) -> Option<Vec<u8>> {
        if self.schema_version != 1 {
            return None;
        }
        let mut bytes = serde_json::to_vec(&self).ok()?;
        bytes.push(b'\n');
        (bytes.len() <= OWNER_STARTUP_FRAME_LIMIT).then_some(bytes)
    }
}

pub(crate) fn emit_owner_startup_failure(stage: OwnerStartupStage, error: &anyhow::Error) {
    let diagnostic = OwnerStartupDiagnostic {
        schema_version: 1,
        stage,
        code: OwnerStartupCode::from_error(error),
    };
    if let Some(bytes) = diagnostic.frame() {
        use std::io::Write;
        let _ = std::io::stdout().lock().write_all(&bytes);
    }
}

enum OwnerStartupObservation {
    Missing,
    Overflow,
    Malformed,
    Record(OwnerStartupDiagnostic),
}
impl OwnerStartupObservation {
    fn from_frame(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            return Self::Missing;
        }
        if bytes.len() > OWNER_STARTUP_FRAME_LIMIT {
            return Self::Overflow;
        }
        let Ok(record) = serde_json::from_slice::<OwnerStartupDiagnostic>(bytes) else {
            return Self::Malformed;
        };
        if record.frame().as_deref() != Some(bytes) {
            return Self::Malformed;
        }
        Self::Record(record)
    }
    fn record(&self) -> Option<&OwnerStartupDiagnostic> {
        match self {
            Self::Record(record) => Some(record),
            _ => None,
        }
    }
}

async fn collect_owner_startup_failure(
    stdout: Option<tokio::process::ChildStdout>,
    attachment_deadline: std::time::Instant,
) -> OwnerStartupObservation {
    read_owner_startup_failure(stdout, attachment_deadline).await
}

async fn read_owner_startup_failure<R: tokio::io::AsyncRead + Unpin>(
    stdout: Option<R>,
    attachment_deadline: std::time::Instant,
) -> OwnerStartupObservation {
    let read_started = tokio::time::Instant::now();
    let deadline = tokio::time::Instant::from_std(attachment_deadline)
        .min(read_started + Duration::from_millis(50));
    let Some(stdout) = stdout else {
        return OwnerStartupObservation::Missing;
    };
    if read_started >= deadline {
        return OwnerStartupObservation::Missing;
    }
    // The wait has already reaped our child. A descendant retaining the writer
    // cannot keep this read alive or turn a complete-looking prefix into a record.
    let mut reader = stdout.take((OWNER_STARTUP_FRAME_LIMIT + 1) as u64);
    let mut bytes = Vec::with_capacity(OWNER_STARTUP_FRAME_LIMIT + 1);
    match tokio::time::timeout_at(deadline, reader.read_to_end(&mut bytes)).await {
        Ok(Ok(_)) => OwnerStartupObservation::from_frame(&bytes),
        _ => OwnerStartupObservation::Missing,
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct OwnerRecord {
    pub canonical_root: String,
    pub root_id: String,
    pub epoch: String,
    pub build: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
    pub registry: String,
    pub port: u16,
    pub bearer: String,
}
#[derive(Clone)]
pub struct NativeClient {
    pub root: PathBuf,
    pub components: Option<PathBuf>,
    pub profile: Option<String>,
    http: reqwest::Client,
    cached: Arc<Mutex<Option<OwnerRecord>>>,
    #[cfg(all(test, feature = "desktop"))]
    native_picture_attachment: Arc<Mutex<()>>,
    credential: Arc<CredentialSession>,
    binding: Arc<Mutex<SessionBinding>>,
    build: Arc<tokio::sync::OnceCell<String>>,
    release_id: String,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClientLifetime {
    LongLived,
    OneShot,
}
struct CredentialSession {
    lifetime: ClientLifetime,
    closed: AtomicBool,
    state: Mutex<CredentialState>,
}
impl CredentialSession {
    fn new(lifetime: ClientLifetime) -> Self {
        Self {
            lifetime,
            closed: AtomicBool::new(false),
            state: Mutex::new(CredentialState::default()),
        }
    }
    fn ensure_open(&self) -> Result<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(nw_domain::DomainError::new(
                "CLIENT_CLOSED",
                "The one-shot native operation has finished",
            )
            .into());
        }
        Ok(())
    }
    fn close(&self) -> bool {
        self.lifetime == ClientLifetime::OneShot && !self.closed.swap(true, Ordering::AcqRel)
    }
}
#[derive(Clone, PartialEq, Eq)]
struct CredentialIssuer {
    root_id: String,
    port: u16,
    epoch: String,
}
impl CredentialIssuer {
    fn from_owner(record: &OwnerRecord) -> Self {
        Self {
            root_id: record.root_id.clone(),
            port: record.port,
            epoch: record.epoch.clone(),
        }
    }
}
// Never retain the bootstrap owner's bearer in a scoped cleanup candidate.
#[derive(Clone, PartialEq, Eq)]
struct ScopedCredential {
    issuer: CredentialIssuer,
    profile: String,
    principal: String,
    token: String,
}
#[derive(Default)]
struct CredentialState {
    cached: Option<ScopedCredential>,
    owned: Vec<ScopedCredential>,
}
impl CredentialState {
    fn prepare_issuance(
        &self,
        issuer: &CredentialIssuer,
        profile: &str,
        principal: Option<&str>,
    ) -> Result<()> {
        for candidate in &self.owned {
            if candidate.issuer.root_id != issuer.root_id || candidate.profile != profile {
                return Err(nw_domain::DomainError::new(
                    "OWNER_IDENTITY_CONFLICT",
                    "Scoped issuance changed its original root or profile",
                )
                .into());
            }
            if principal != Some(candidate.principal.as_str()) {
                return Err(nw_domain::DomainError::new(
                    "PRINCIPAL_CHANGED",
                    "Scoped issuance changed its original principal",
                )
                .into());
            }
        }
        let owned = self
            .owned
            .iter()
            .filter(|candidate| candidate.issuer.epoch == issuer.epoch)
            .count();
        if owned >= 32 {
            return Err(nw_domain::DomainError::new(
                "RESOURCE_LIMIT",
                "One-shot credential ownership budget reached",
            )
            .into());
        }
        Ok(())
    }
    fn record_issued(&mut self, candidate: ScopedCredential, lifetime: ClientLifetime) {
        if lifetime == ClientLifetime::OneShot {
            // A validated issuance proves which epoch owns the bound root.
            self.owned
                .retain(|owned| owned.issuer.epoch == candidate.issuer.epoch);
            if !self.owned.contains(&candidate) {
                self.owned.push(candidate.clone());
            }
        }
        self.cached = Some(candidate);
    }
    fn evict_rejected(&mut self, issuer: &CredentialIssuer, bearer: &str) {
        if self
            .cached
            .as_ref()
            .is_some_and(|cached| &cached.issuer == issuer && cached.token == bearer)
        {
            self.cached = None;
        }
    }
    fn take_owned_current_first(&mut self) -> Vec<ScopedCredential> {
        let mut candidates = std::mem::take(&mut self.owned);
        candidates.reverse();
        if let Some(current) = self.cached.take()
            && let Some(index) = candidates
                .iter()
                .position(|candidate| candidate == &current)
        {
            candidates.swap(0, index);
        }
        candidates
    }
}
pub(crate) struct FinishSummary {
    pub code: &'static str,
    pub attempted: usize,
    pub released: usize,
    pub remaining: Option<usize>,
    pub elapsed_ms: u128,
}
#[derive(Default)]
struct SessionBinding {
    root_id: Option<String>,
    principal: Option<String>,
}
impl SessionBinding {
    fn bind_root(&mut self, root: &str) -> Result<()> {
        if self
            .root_id
            .as_deref()
            .is_some_and(|original| original != root)
        {
            return Err(nw_domain::DomainError::new(
                "OWNER_IDENTITY_CONFLICT",
                "The selected native root no longer has this adapter's original data identity",
            )
            .into());
        }
        self.root_id = Some(root.into());
        Ok(())
    }
    fn bind_principal(&mut self, principal: &str) -> Result<()> {
        if principal.is_empty() || principal.len() > 128 {
            return Err(nw_domain::DomainError::new(
                "OWNER_IDENTITY_CONFLICT",
                "Scoped bootstrap omitted its bounded principal identity",
            )
            .into());
        }
        if self
            .principal
            .as_deref()
            .is_some_and(|original| original != principal)
        {
            return Err(nw_domain::DomainError::new(
                "PRINCIPAL_CHANGED",
                "Scoped reconnect cannot change the adapter's original principal",
            )
            .into());
        }
        self.principal = Some(principal.into());
        Ok(())
    }
}
pub fn registry_fingerprint() -> String {
    nw_domain::commands::registry_fingerprint()
}
/// Deterministic compile-time release fingerprint shared by `Numera Wiz` and `Numera-Wiz-cli`
/// so both binaries from the same release attach to the same owner without disk hashing 97+ MB.
pub(crate) fn shared_build_id() -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(env!("CARGO_PKG_VERSION").as_bytes());
    hasher.update(b"|");
    hasher.update(registry_fingerprint().as_bytes());
    hasher.update(b"|");
    hasher.update(std::env::consts::OS.as_bytes());
    hasher.update(b"|");
    hasher.update(std::env::consts::ARCH.as_bytes());
    hasher.update(b"|");
    hasher.update(if cfg!(debug_assertions) {
        b"debug".as_slice()
    } else {
        b"release".as_slice()
    });
    hex::encode(hasher.finalize())
}
impl NativeClient {
    pub async fn new(
        root: PathBuf,
        components: Option<PathBuf>,
        profile: Option<String>,
    ) -> Result<Self> {
        Self::new_with_lifetime(root, components, profile, ClientLifetime::LongLived).await
    }
    pub async fn new_one_shot(
        root: PathBuf,
        components: Option<PathBuf>,
        profile: Option<String>,
    ) -> Result<Self> {
        Self::new_with_lifetime(root, components, profile, ClientLifetime::OneShot).await
    }
    async fn new_with_lifetime(
        root: PathBuf,
        components: Option<PathBuf>,
        profile: Option<String>,
        lifetime: ClientLifetime,
    ) -> Result<Self> {
        std::fs::create_dir_all(&root)?;
        let root = std::fs::canonicalize(root)?;
        Ok(Self {
            root,
            components,
            profile,
            http: credential_issuance::owner_http_builder().build()?,
            cached: Arc::new(Mutex::new(None)),
            #[cfg(all(test, feature = "desktop"))]
            native_picture_attachment: Arc::new(Mutex::new(())),
            credential: Arc::new(CredentialSession::new(lifetime)),
            binding: Arc::new(Mutex::new(SessionBinding::default())),
            build: Arc::new(tokio::sync::OnceCell::new()),
            release_id: shared_build_id(),
        })
    }
    pub(super) async fn exe_build(&self) -> Result<&str> {
        self.build
            .get_or_try_init(|| async {
                let exe = std::env::current_exe()?;
                let identity_started = std::time::Instant::now();
                static EXE_IDENTITY: std::sync::OnceLock<(std::path::PathBuf, String, String)> =
                    std::sync::OnceLock::new();
                let (bytes, sha256) = if let Some((cached_path, bytes, sha)) = EXE_IDENTITY.get()
                    && *cached_path == exe
                {
                    (bytes.clone(), sha.clone())
                } else {
                    let exe_clone = exe.clone();
                    let identity = tokio::task::spawn_blocking(move || {
                        nw_platform::files::identity(
                            &exe_clone,
                            &tokio_util::sync::CancellationToken::new(),
                        )
                    })
                    .await??;
                    let _ =
                        EXE_IDENTITY.set((exe, identity.bytes.clone(), identity.sha256.clone()));
                    (identity.bytes, identity.sha256)
                };
                tracing::info!(elapsed_ms=identity_started.elapsed().as_millis(), executable_bytes=%bytes, "Executable identity read completed");
                Ok::<String, anyhow::Error>(sha256)
            })
            .await
            .map(String::as_str)
    }
    #[cfg(test)]
    fn from_identity(
        root: PathBuf,
        components: Option<PathBuf>,
        profile: Option<String>,
        build: String,
        lifetime: ClientLifetime,
    ) -> Result<Self> {
        Ok(Self {
            root,
            components,
            profile,
            http: credential_issuance::owner_http_builder().build()?,
            cached: Arc::new(Mutex::new(None)),
            #[cfg(all(test, feature = "desktop"))]
            native_picture_attachment: Arc::new(Mutex::new(())),
            credential: Arc::new(CredentialSession::new(lifetime)),
            binding: Arc::new(Mutex::new(SessionBinding::default())),
            build: Arc::new(tokio::sync::OnceCell::from(build)),
            release_id: shared_build_id(),
        })
    }
    #[cfg(test)]
    pub(crate) fn for_test_owner(
        record: OwnerRecord,
        profile: Option<String>,
        one_shot: bool,
    ) -> Result<Self> {
        let mut client = Self::from_identity(
            PathBuf::from(&record.canonical_root),
            None,
            profile,
            record.build.clone(),
            if one_shot {
                ClientLifetime::OneShot
            } else {
                ClientLifetime::LongLived
            },
        )?;
        let mut binding = SessionBinding::default();
        binding.bind_root(&record.root_id)?;
        client.binding = Arc::new(Mutex::new(binding));
        client.cached = Arc::new(Mutex::new(Some(record)));
        Ok(client)
    }
    #[cfg(test)]
    pub(crate) async fn has_cached_credential(&self) -> bool {
        self.credential.state.lock().await.cached.is_some()
    }
    #[cfg(test)]
    pub(crate) async fn issue_scoped_token_for_test(&self, record: &OwnerRecord) -> Result<()> {
        self.scoped_token(record).await.map(|_| ())
    }
    async fn scoped_token(&self, record: &OwnerRecord) -> Result<String> {
        self.credential.ensure_open()?;
        let Some(profile) = &self.profile else {
            return Ok(record.bearer.clone());
        };
        let mut state = self.credential.state.lock().await;
        self.credential.ensure_open()?;
        let issuer = CredentialIssuer::from_owner(record);
        let expected_principal = self.binding.lock().await.principal.clone();
        if let Some(cached) = &state.cached
            && cached.issuer == issuer
            && cached.profile == *profile
            && Some(cached.principal.as_str()) == expected_principal.as_deref()
        {
            return Ok(cached.token.clone());
        }
        state.prepare_issuance(&issuer, profile, expected_principal.as_deref())?;
        self.credential.ensure_open()?;
        let response = self
            .http
            .post(format!(
                "http://127.0.0.1:{}/internal/credential",
                record.port
            ))
            .bearer_auth(&record.bearer)
            .json(&serde_json::json!({"profile":profile,"expected_principal":expected_principal}))
            .send()
            .await?;
        let value = bounded_json(response).await?;
        let token = value["bearer"]
            .as_str()
            .filter(|token| !token.is_empty() && token.len() <= 256)
            .context("Scoped credential was not issued")?
            .to_owned();
        if value["profile"].as_str() != Some(profile.as_str()) {
            return Err(nw_domain::DomainError::new(
                "OWNER_IDENTITY_CONFLICT",
                "Scoped bootstrap names a different profile",
            )
            .into());
        }
        let principal = value["principal"].as_str().unwrap_or("");
        self.binding.lock().await.bind_principal(principal)?;
        state.record_issued(
            ScopedCredential {
                issuer,
                profile: profile.clone(),
                principal: principal.to_owned(),
                token: token.clone(),
            },
            self.credential.lifetime,
        );
        self.credential.ensure_open()?;
        Ok(token)
    }
    async fn evict_attachment(&self) {
        *self.cached.lock().await = None;
    }
    pub async fn request(&self, request: &Request) -> Result<Response> {
        Ok(serde_json::from_value(
            self.scoped_post("api/v1/commands", &serde_json::to_value(request)?)
                .await?,
        )?)
    }
    #[cfg(feature = "desktop")]
    pub async fn client_lease(&self, id: &str, release: bool) -> Result<()> {
        self.scoped_post(
            "api/v1/lease",
            &serde_json::json!({"id":id,"release":release}),
        )
        .await?;
        Ok(())
    }
    async fn scoped_post(
        &self,
        route: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        for attempt in 0..2 {
            let record = self.attach().await?;
            let token = match self.scoped_token(&record).await {
                Ok(token) => token,
                Err(error) => {
                    let unauthorized = error
                        .downcast_ref::<nw_domain::DomainError>()
                        .is_some_and(|error| error.code == "AUTHENTICATION_REQUIRED");
                    let retry = attempt == 0
                        && (unauthorized || error.downcast_ref::<reqwest::Error>().is_some());
                    if retry || unauthorized {
                        self.evict_attachment().await;
                    }
                    if retry {
                        continue;
                    }
                    return Err(error);
                }
            };
            let result = self
                .http
                .post(format!("http://127.0.0.1:{}/{route}", record.port))
                .bearer_auth(&token)
                .json(body)
                .send()
                .await;
            match result {
                Ok(response) if response.status().is_success() => {
                    return bounded_json(response).await;
                }
                Ok(response)
                    if response.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE
                        && attempt == 0 =>
                {
                    self.evict_attachment().await;
                    continue;
                }
                Ok(response) => {
                    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                        self.evict_attachment().await;
                        self.credential
                            .state
                            .lock()
                            .await
                            .evict_rejected(&CredentialIssuer::from_owner(&record), &token);
                        if attempt == 0 {
                            continue;
                        }
                    }
                    bounded_json(response).await?;
                    return Err(nw_domain::DomainError::new(
                        "TRANSPORT_ERROR",
                        "Unexpected owner response",
                    )
                    .into());
                }
                Err(error) if attempt != 0 => return Err(error.into()),
                Err(_) => self.evict_attachment().await,
            }
        }
        Err(nw_domain::DomainError::new(
            "TRANSPORT_ERROR",
            "Owner reconnect failed; original durable request identity was retained",
        )
        .into())
    }
    pub(crate) async fn finish(&self) -> FinishSummary {
        let started = tokio::time::Instant::now();
        let deadline = started + Duration::from_secs(1);
        let mut summary = FinishSummary {
            code: "complete",
            attempted: 0,
            released: 0,
            remaining: Some(0),
            elapsed_ms: 0,
        };
        if !self.credential.close() {
            return summary;
        }
        summary.remaining = None;
        let result = tokio::time::timeout_at(deadline, async {
            let candidates = self
                .credential
                .state
                .lock()
                .await
                .take_owned_current_first();
            summary.remaining = Some(candidates.len());
            for candidate in candidates {
                summary.attempted += 1;
                match self.release_candidate(candidate, deadline).await {
                    Ok(()) => {
                        summary.released += 1;
                        summary.remaining = summary.remaining.map(|count| count - 1);
                    }
                    Err("deadline") => {
                        summary.code = "deadline";
                        break;
                    }
                    Err(code) if summary.code == "complete" => summary.code = code,
                    Err(_) => {}
                }
            }
        })
        .await;
        if result.is_err() {
            summary.code = "deadline";
        }
        summary.elapsed_ms = started.elapsed().as_millis();
        summary
    }
}
pub async fn bounded_json(mut response: reqwest::Response) -> Result<serde_json::Value> {
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len().saturating_add(chunk.len()) > 256 * 1024 {
            return Err(
                nw_domain::DomainError::new("RESOURCE_LIMIT", "Response exceeds 256 KiB").into(),
            );
        }
        bytes.extend_from_slice(&chunk);
    }
    let value = nw_domain::commands::decode_json(&bytes).map_err(|_| {
        nw_domain::DomainError::new("TRANSPORT_ERROR", "Owner returned invalid bounded JSON")
    })?;
    if !status.is_success() {
        let code = value["error"]["code"].as_str().unwrap_or("TRANSPORT_ERROR");
        let message = value["error"]["message"]
            .as_str()
            .unwrap_or("Owner rejected the request");
        return Err(nw_domain::DomainError::new(code, message).into());
    }
    Ok(value)
}

#[cfg(test)]
#[path = "client/binding_tests.rs"]
mod owner_binding_cases;

#[cfg(test)]
mod binding_tests {
    #[test]
    fn reconnect_keeps_root_and_principal_anchors_after_cache_eviction() {
        super::owner_binding_cases::reconnect_keeps_root_and_principal_anchors_after_cache_eviction(
        );
        #[cfg(feature = "desktop")]
        {
            super::native_picture::verify_live_stream_request_timeouts();
            super::native_picture::verify_silent_picture_completion();
        }
    }
}
