//! Protected owner discovery, identity checks, and startup rendezvous.
use super::{
    CREDENTIAL_RELEASE_ADMISSION_REFUSED, NativeClient, OwnerRecord, OwnerStartupCode,
    OwnerStartupObservation, ScopedCredential, bounded_json, collect_owner_startup_failure,
    registry_fingerprint,
};
use anyhow::{Context as _, Result};
use nw_domain::records::NativeObjectIdentity;
use nw_platform::files::RootLock;
use std::{
    future::Future,
    io::{self, ErrorKind},
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::sync::watch;

pub(super) const OWNER_ATTACH_TIMEOUT: Duration = Duration::from_secs(20);
const FRESH_OWNER_ATTACH_EXTENSION: Duration = Duration::from_secs(15);
const ATTACH_POLL_BACKOFF_MS: [u64; 5] = [10, 15, 25, 50, 100];

pub(super) fn next_attach_poll_delay(attempt: usize) -> Duration {
    let ms = ATTACH_POLL_BACKOFF_MS
        .get(attempt)
        .copied()
        .unwrap_or(ATTACH_POLL_BACKOFF_MS[ATTACH_POLL_BACKOFF_MS.len() - 1]);
    Duration::from_millis(ms)
}

pub(super) fn owner_launch_deadline(
    ordinary_deadline: Instant,
    launched_at: Instant,
    pristine: bool,
    prior_owner_observed: bool,
) -> Instant {
    if pristine && !prior_owner_observed && launched_at < ordinary_deadline {
        ordinary_deadline + FRESH_OWNER_ATTACH_EXTENSION
    } else {
        ordinary_deadline
    }
}

#[derive(Default)]
enum PeerColdStart {
    #[default]
    Eligible,
    Waiting(NativeObjectIdentity),
    Published(String),
    Closed,
}

impl PeerColdStart {
    fn observe(&mut self, witness: Option<NativeObjectIdentity>, now: Instant, ordinary: Instant) {
        match self {
            Self::Eligible if now < ordinary => {
                if let Some(witness) = witness {
                    *self = Self::Waiting(witness);
                }
            }
            Self::Waiting(current) if witness.as_ref() == Some(&*current) => {}
            Self::Closed => {}
            _ => *self = Self::Closed,
        }
    }

    fn published(&mut self, epoch: &str) {
        match self {
            Self::Waiting(_) => *self = Self::Published(epoch.into()),
            Self::Published(current) if current.as_str() == epoch => {}
            _ => *self = Self::Closed,
        }
    }

    fn extended(&self) -> bool {
        matches!(self, Self::Waiting(_) | Self::Published(_))
    }

    fn deadline(&self, ordinary: Instant) -> Instant {
        if self.extended() {
            ordinary + FRESH_OWNER_ATTACH_EXTENSION
        } else {
            ordinary
        }
    }
}

async fn observe_startup_witness(root: &Path, deadline: Instant) -> Option<NativeObjectIdentity> {
    let root = root.to_owned();
    before_attachment_deadline(deadline, async move {
        tokio::task::spawn_blocking(move || RootLock::startup_witness(&root))
            .await
            .ok()?
            .ok()?
    })
    .await
    .flatten()
}

pub(super) fn launch_owner_before<T>(
    deadline: Instant,
    launch: impl FnOnce() -> io::Result<T>,
) -> io::Result<Option<T>> {
    if Instant::now() >= deadline {
        return Ok(None);
    }
    nw_platform::process::with_process_launch(|| {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        launch().map(Some)
    })
}

fn attachment_timeout() -> nw_domain::DomainError {
    nw_domain::DomainError::new(
        "OWNER_START_TIMEOUT",
        "Owner is busy, recovering, or cannot initialize the protected root",
    )
}

async fn before_attachment_deadline<T>(
    deadline: Instant,
    operation: impl Future<Output = T>,
) -> Option<T> {
    if Instant::now() >= deadline {
        return None;
    }
    let result = tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), operation)
        .await
        .ok()?;
    (Instant::now() < deadline).then_some(result)
}

pub(crate) enum LauncherRoute {
    Lease,
    Listener,
    Pair,
}

impl NativeClient {
    pub(crate) async fn public_launcher_request(
        &self,
        owner: &OwnerRecord,
        route: LauncherRoute,
        body: serde_json::Value,
    ) -> Result<serde_json::Value> {
        if self.profile.is_some() {
            return Err(nw_domain::DomainError::new(
                "PERMISSION_DENIED",
                "Public launcher controls require the native owner",
            )
            .into());
        }
        let path = match route {
            LauncherRoute::Lease => "lease",
            LauncherRoute::Listener => "public",
            LauncherRoute::Pair => "pair",
        };
        let response = self
            .http
            .post(format!("http://127.0.0.1:{}/internal/{path}", owner.port))
            .bearer_auth(&owner.bearer)
            .json(&body)
            .send()
            .await?;
        bounded_json(response).await
    }

    /// Release this launcher's lease through the original attached owner.
    pub(crate) async fn release_public_launcher_lease(&self, owner: &OwnerRecord, id: &str) {
        let response = tokio::time::timeout(
            Duration::from_secs(1),
            self.public_launcher_request(
                owner,
                LauncherRoute::Lease,
                serde_json::json!({"id":id,"release":true}),
            ),
        )
        .await;
        if !matches!(response, Ok(Ok(reply)) if reply["ok"] == true) {
            tracing::warn!(target: crate::client::LOG_TARGET, "Public launcher lease release was not acknowledged");
        }
    }

    pub(super) async fn release_candidate(
        &self,
        candidate: ScopedCredential,
        deadline: tokio::time::Instant,
    ) -> std::result::Result<(), &'static str> {
        let mut retry = true;
        let mut response = loop {
            let remaining = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .filter(|remaining| !remaining.is_zero())
                .ok_or("deadline")?;
            let response = self
                .http
                .post(format!(
                    "http://127.0.0.1:{}/internal/credential/release",
                    candidate.issuer.port
                ))
                .bearer_auth(&candidate.token)
                .timeout(remaining)
                .json(&serde_json::json!({}))
                .send()
                .await
                .map_err(|error| {
                    if error.is_timeout() {
                        "deadline"
                    } else {
                        "transport"
                    }
                })?;
            if retry
                && response.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE
                && response.headers().get(CREDENTIAL_RELEASE_ADMISSION_REFUSED)
                    == Some(&reqwest::header::HeaderValue::from_static("1"))
            {
                retry = false;
                tokio::time::sleep(Duration::from_millis(25)).await;
                continue;
            }
            break response;
        };
        if !response.status().is_success() {
            return Err(if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                "authentication"
            } else {
                "denied"
            });
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| {
            if error.is_timeout() {
                "deadline"
            } else {
                "transport"
            }
        })? {
            if bytes.len().saturating_add(chunk.len()) > 64 {
                return Err("acknowledgement");
            }
            bytes.extend_from_slice(&chunk);
        }
        let value = nw_domain::commands::decode_json(&bytes).map_err(|_| "acknowledgement")?;
        if value != serde_json::json!({"released":true}) {
            return Err("acknowledgement");
        }
        Ok(())
    }

    pub async fn attach(&self) -> Result<OwnerRecord> {
        self.credential.ensure_open()?;
        if let Some(record) = self.cached.lock().await.clone() {
            self.credential.ensure_open()?;
            return Ok(record);
        }
        self.credential.ensure_open()?;
        let started = Instant::now();
        let ordinary_deadline = started + OWNER_ATTACH_TIMEOUT;
        let mut attachment_deadline = ordinary_deadline;
        let runtime_root = self.root.join("runtime");
        let runtime_root = before_attachment_deadline(attachment_deadline, async move {
            tokio::task::spawn_blocking(move || {
                nw_platform::security::private_directory(&runtime_root)
            })
            .await
        })
        .await
        .ok_or_else(attachment_timeout)?;
        let runtime_root = runtime_root??;
        self.credential.ensure_open()?;
        let runtime = runtime_root.join("owner.json");
        let mut bootstrap_gate = None;
        // Drop the peer witness before releasing the bootstrap lease.
        let mut _cold_witness = None;
        let mut cold_peer = PeerColdStart::default();
        let mut spawned = false;
        let mut prior_owner_observed = false;
        let (send_failure, startup_failure) = watch::channel(None);
        let mut poll_attempt: usize = 0;
        loop {
            self.credential.ensure_open()?;
            if Instant::now() >= attachment_deadline {
                break;
            }
            let mut has_record = runtime.try_exists()?;
            if !has_record && cold_peer.extended() {
                let witness = observe_startup_witness(&runtime_root, attachment_deadline).await;
                // Publication can complete as the winning launcher releases its witness.
                has_record = runtime.try_exists()?;
                if !has_record {
                    cold_peer.observe(witness, Instant::now(), ordinary_deadline);
                    attachment_deadline = cold_peer.deadline(ordinary_deadline);
                    if Instant::now() >= attachment_deadline {
                        break;
                    }
                }
            }
            if has_record {
                prior_owner_observed = true;
                let path = runtime.clone();
                let Some(bytes) = before_attachment_deadline(attachment_deadline, async move {
                    tokio::task::spawn_blocking(move || {
                        nw_platform::security::read_private(&path, 16384)
                    })
                    .await
                })
                .await
                else {
                    break;
                };
                let bytes = bytes??;
                let record: OwnerRecord = serde_json::from_slice(&bytes)?;
                cold_peer.published(&record.epoch);
                if !spawned {
                    attachment_deadline = cold_peer.deadline(ordinary_deadline);
                    if Instant::now() >= attachment_deadline {
                        break;
                    }
                }
                if record.canonical_root != nw_platform::files::path_text(&self.root)? {
                    return Err(nw_domain::DomainError::new(
                        "OWNER_IDENTITY_CONFLICT",
                        "Runtime record names another root",
                    )
                    .into());
                }
                let endpoint = format!("http://127.0.0.1:{}", record.port);
                let health_request = self
                    .http
                    .get(format!("{endpoint}/health"))
                    .bearer_auth(&record.bearer)
                    .timeout(Duration::from_millis(750));
                let Some(health) = before_attachment_deadline(attachment_deadline, async {
                    health_request.send().await
                })
                .await
                else {
                    break;
                };
                if let Ok(health) = health
                    && health.status().is_success()
                {
                    let Some(identity) =
                        before_attachment_deadline(attachment_deadline, bounded_json(health)).await
                    else {
                        break;
                    };
                    let identity = identity?;
                    if identity["epoch"] != record.epoch
                        || identity["root_id"] != record.root_id
                        || identity["build"] != record.build
                        || identity["release_id"].as_str() != record.release_id.as_deref()
                        || identity["registry"] != record.registry
                    {
                        return Err(nw_domain::DomainError::new(
                            "OWNER_IDENTITY_CONFLICT",
                            "Protected bootstrap and active owner differ",
                        )
                        .into());
                    }
                    let same_release =
                        record.release_id.as_deref() == Some(self.release_id.as_str());
                    let same_binary = if same_release {
                        true
                    } else {
                        record.build == self.exe_build().await?
                    };
                    if !same_binary || record.registry != registry_fingerprint() {
                        return Err(nw_domain::DomainError::new("OWNER_VERSION_CONFLICT", "Another build owns this root; let its jobs/clients drain before updating").into());
                    }
                    if !self
                        .cache_fresh_attachment(&record, attachment_deadline)
                        .await?
                    {
                        break;
                    }
                    tracing::info!(target: crate::client::LOG_TARGET,
                        elapsed_ms = started.elapsed().as_millis(),
                        "Protected owner attachment completed"
                    );
                    return Ok(record);
                }
            }
            if bootstrap_gate.is_none() {
                match RootLock::acquire(&runtime_root) {
                    Ok(gate) => bootstrap_gate = Some(gate),
                    Err(error) if error.code == "OWNER_BUSY" => {
                        if matches!(cold_peer, PeerColdStart::Eligible) && !has_record {
                            let witness =
                                observe_startup_witness(&runtime_root, ordinary_deadline).await;
                            if !runtime.try_exists()? {
                                cold_peer.observe(witness, Instant::now(), ordinary_deadline);
                                attachment_deadline = cold_peer.deadline(ordinary_deadline);
                            }
                        }
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            let state_root = self.root.join("state");
            let lock_root = nw_store::generations::active_generation_path(&self.root)?;
            let may_spawn = bootstrap_gate.is_some()
                && (!state_root.try_exists()?
                    || nw_platform::files::RootLock::acquire(&state_root).is_ok())
                && (!lock_root.try_exists()?
                    || nw_platform::files::RootLock::acquire(&lock_root).is_ok());
            prior_owner_observed |= !may_spawn;
            if may_spawn && !spawned {
                let logs = self.root.join("logs");
                let pristine = [&runtime, &logs, &state_root, &lock_root]
                    .into_iter()
                    .all(|path| matches!(path.symlink_metadata(), Err(error) if error.kind() == ErrorKind::NotFound));
                self.credential.ensure_open()?;
                #[cfg(windows)]
                nw_platform::process::prevent_stdio_inheritance()?;
                let current_exe = std::env::current_exe()?.canonicalize()?;
                if !current_exe.is_absolute() || !current_exe.is_file() {
                    anyhow::bail!("Refusing to spawn non-file owner executable");
                }
                let mut command = tokio::process::Command::new(current_exe);
                command.arg("--data-dir").arg(&self.root);
                if let Some(components) = &self.components {
                    command.arg("--components-dir").arg(components);
                }
                command
                    .arg("__owner")
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .kill_on_drop(false);
                #[cfg(unix)]
                command.process_group(0);
                #[cfg(windows)]
                {
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
                    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
                }
                let Some(mut child) = launch_owner_before(ordinary_deadline, || command.spawn())
                    .context("Cannot start the protected owner")?
                else {
                    break;
                };
                attachment_deadline = owner_launch_deadline(
                    ordinary_deadline,
                    Instant::now(),
                    pristine,
                    prior_owner_observed,
                );
                if attachment_deadline > ordinary_deadline
                    && let Some(gate) = &bootstrap_gate
                {
                    match gate.publish_startup_witness(&runtime_root) {
                        Ok(witness) => _cold_witness = Some(witness),
                        Err(_) => tracing::debug!(target: crate::client::LOG_TARGET,
                            "Protected cold startup witness unavailable"),
                    }
                }
                #[cfg(all(feature = "desktop", windows, target_arch = "x86_64"))]
                if let Some(pid) = child.id()
                    && let Ok(Some(probe)) =
                        nw_platform::process::NativeFrameProbe::open(&self.root)
                    && probe.record_owner_spawn(pid).is_err()
                {
                    tracing::debug!(target: crate::client::LOG_TARGET, "Native owner spawn observation unavailable");
                }
                let stdout = child.stdout.take();
                tracing::info!(target: crate::client::LOG_TARGET, process_id = child.id(), "Protected owner child spawned");
                let send_failure = send_failure.clone();
                tokio::spawn(async move {
                    match child.wait().await {
                        Ok(status) if status.success() => {
                            tracing::debug!(target: crate::client::LOG_TARGET, "Protected owner child exited normally")
                        }
                        Ok(status) => {
                            let diagnostic =
                                collect_owner_startup_failure(stdout, attachment_deadline).await;
                            if let Some(record) = diagnostic.record() {
                                let _ = send_failure.send(Some(record.code));
                            }
                            tracing::warn!(target: crate::client::LOG_TARGET,
                                exit_code = status.code(),
                                startup_stage =
                                    diagnostic.record().map(|record| record.stage.as_str()),
                                startup_code =
                                    diagnostic.record().map(|record| record.code.as_str()),
                                diagnostic_missing =
                                    matches!(diagnostic, OwnerStartupObservation::Missing),
                                diagnostic_overflow =
                                    matches!(diagnostic, OwnerStartupObservation::Overflow),
                                diagnostic_malformed =
                                    matches!(diagnostic, OwnerStartupObservation::Malformed),
                                "Protected owner child exited with an error"
                            );
                        }
                        Err(_) => {
                            tracing::warn!(target: crate::client::LOG_TARGET, "Protected owner child status could not be collected")
                        }
                    }
                });
                // Retain the per-root gate through readiness; never launch another child
                // while this attempt may still be initializing its log/store ownership.
                spawned = true;
            }
            let failure = *startup_failure.borrow();
            if let Some(error) = failure.and_then(OwnerStartupCode::attachment_error) {
                return Err(error.into());
            }
            if Instant::now() >= attachment_deadline {
                break;
            }
            let poll_delay = next_attach_poll_delay(poll_attempt);
            poll_attempt = poll_attempt.saturating_add(1);
            let next_poll = (Instant::now() + poll_delay).min(attachment_deadline);
            tokio::time::sleep_until(tokio::time::Instant::from_std(next_poll)).await;
        }
        let failure = *startup_failure.borrow();
        Err(failure
            .and_then(OwnerStartupCode::attachment_error)
            .unwrap_or_else(attachment_timeout)
            .into())
    }

    async fn cache_fresh_attachment(
        &self,
        record: &OwnerRecord,
        deadline: Instant,
    ) -> Result<bool> {
        // Acquire both locks before changing either attachment field.
        let Some(mut binding) = before_attachment_deadline(deadline, self.binding.lock()).await
        else {
            return Ok(false);
        };
        let Some(mut cached) = before_attachment_deadline(deadline, self.cached.lock()).await
        else {
            return Ok(false);
        };
        self.credential.ensure_open()?;
        if Instant::now() >= deadline {
            return Ok(false);
        }
        binding.bind_root(&record.root_id)?;
        *cached = Some(record.clone());
        Ok(true)
    }
}

#[cfg(test)]
pub(super) async fn verify_fresh_attachment_deadline() {
    use super::ClientLifetime;
    use std::path::PathBuf;

    let temp = tempfile::tempdir().unwrap();
    let root = nw_platform::security::private_directory(&temp.path().join("runtime")).unwrap();
    let gate = RootLock::acquire(&root).unwrap();
    let now = Instant::now();
    let ordinary = now + OWNER_ATTACH_TIMEOUT;
    let hard_limit = ordinary + FRESH_OWNER_ATTACH_EXTENSION;
    let mut peer = PeerColdStart::default();
    assert!(RootLock::acquire(&root).is_err());
    peer.observe(RootLock::startup_witness(&root).unwrap(), now, ordinary);
    assert_eq!(peer.deadline(ordinary), ordinary);

    let cold = gate.publish_startup_witness(&root).unwrap();
    let original = RootLock::startup_witness(&root).unwrap().unwrap();
    assert_eq!(
        RootLock::startup_witness(&root).unwrap(),
        Some(original.clone())
    );
    peer.observe(Some(original.clone()), now, ordinary);
    assert_eq!(peer.deadline(ordinary), hard_limit);
    peer.observe(Some(original.clone()), ordinary, ordinary);
    assert_eq!(peer.deadline(ordinary), hard_limit);
    let mut late = PeerColdStart::default();
    late.observe(Some(original.clone()), ordinary, ordinary);
    assert_eq!(late.deadline(ordinary), ordinary);
    let mut warm = PeerColdStart::default();
    warm.published("already-known-owner");
    warm.observe(Some(original.clone()), now, ordinary);
    assert_eq!(warm.deadline(ordinary), ordinary);

    let mut handoff = PeerColdStart::default();
    handoff.observe(Some(original.clone()), now, ordinary);
    handoff.published("first-owner");
    handoff.published("first-owner");
    assert_eq!(handoff.deadline(ordinary), hard_limit);
    handoff.published("different-owner");
    assert_eq!(handoff.deadline(ordinary), ordinary);

    drop(cold);
    assert!(RootLock::startup_witness(&root).unwrap().is_none());
    peer.observe(None, ordinary, ordinary);
    assert_eq!(peer.deadline(ordinary), ordinary);
    let replacement = gate.publish_startup_witness(&root).unwrap();
    let changed = RootLock::startup_witness(&root).unwrap().unwrap();
    assert_ne!(original, changed);
    peer.observe(Some(changed.clone()), now, ordinary);
    assert_eq!(peer.deadline(ordinary), ordinary);
    let mut switched = PeerColdStart::default();
    switched.observe(Some(original), now, ordinary);
    switched.observe(Some(changed), now, ordinary);
    assert_eq!(switched.deadline(ordinary), ordinary);
    drop(replacement);

    let expired = Instant::now();
    let mut polled = false;
    assert!(
        before_attachment_deadline(expired, async { polled = true })
            .await
            .is_none()
    );
    assert!(!polled);

    let deadline = Instant::now() + Duration::from_millis(25);
    let late = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline));
    assert!(before_attachment_deadline(deadline, late).await.is_none());

    let client = NativeClient::from_identity(
        PathBuf::from("unused-owner-deadline-fixture"),
        None,
        None,
        "fixture-build".into(),
        ClientLifetime::LongLived,
    )
    .unwrap();
    let record = OwnerRecord {
        canonical_root: "unused-owner-deadline-fixture".into(),
        root_id: "timely-owner-root".into(),
        epoch: "timely-owner-epoch".into(),
        build: "fixture-build".into(),
        release_id: None,
        registry: registry_fingerprint(),
        port: 1,
        bearer: "fixture-bearer".into(),
    };
    let held_cache = client.cached.lock().await;
    let deadline = Instant::now() + Duration::from_millis(25);
    assert!(
        !client
            .cache_fresh_attachment(&record, deadline)
            .await
            .unwrap()
    );
    assert!(held_cache.is_none());
    drop(held_cache);
    assert!(client.binding.lock().await.root_id.is_none());

    let deadline = Instant::now() + Duration::from_secs(5);
    assert!(
        client
            .cache_fresh_attachment(&record, deadline)
            .await
            .unwrap()
    );
    assert_eq!(client.attach().await.unwrap().epoch, record.epoch);
    assert_eq!(
        client.binding.lock().await.root_id.as_deref(),
        Some(record.root_id.as_str())
    );
}
