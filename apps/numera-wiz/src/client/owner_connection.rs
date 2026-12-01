//! Protected owner discovery, identity checks, and startup rendezvous.
use super::{
    NativeClient, OwnerRecord, OwnerStartupCode, OwnerStartupObservation, bounded_json,
    collect_owner_startup_failure, registry_fingerprint,
};
use anyhow::{Context as _, Result};
use std::{
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

impl NativeClient {
    pub async fn attach(&self) -> Result<OwnerRecord> {
        self.credential.ensure_open()?;
        if let Some(record) = self.cached.lock().await.clone() {
            self.credential.ensure_open()?;
            return Ok(record);
        }
        self.credential.ensure_open()?;
        let started = std::time::Instant::now();
        let runtime_root = self.root.join("runtime");
        let runtime_root = tokio::task::spawn_blocking(move || {
            nw_platform::security::private_directory(&runtime_root)
        })
        .await??;
        self.credential.ensure_open()?;
        let runtime = runtime_root.join("owner.json");
        let mut bootstrap_gate = None;
        let mut spawned = false;
        let storage_unavailable = Arc::new(AtomicBool::new(false));
        loop {
            self.credential.ensure_open()?;
            if runtime.try_exists()? {
                let path = runtime.clone();
                let bytes = tokio::task::spawn_blocking(move || {
                    nw_platform::security::read_private(&path, 16384)
                })
                .await??;
                let record: OwnerRecord = serde_json::from_slice(&bytes)?;
                if record.canonical_root != nw_platform::files::path_text(&self.root)? {
                    return Err(nw_domain::DomainError::new(
                        "OWNER_IDENTITY_CONFLICT",
                        "Runtime record names another root",
                    )
                    .into());
                }
                let endpoint = format!("http://127.0.0.1:{}", record.port);
                let health = self
                    .http
                    .get(format!("{endpoint}/health"))
                    .bearer_auth(&record.bearer)
                    .timeout(Duration::from_millis(750))
                    .send()
                    .await;
                if let Ok(health) = health
                    && health.status().is_success()
                {
                    let identity = bounded_json(health).await?;
                    if identity["epoch"] != record.epoch
                        || identity["root_id"] != record.root_id
                        || identity["build"] != record.build
                        || identity["registry"] != record.registry
                    {
                        return Err(nw_domain::DomainError::new(
                            "OWNER_IDENTITY_CONFLICT",
                            "Protected bootstrap and active owner differ",
                        )
                        .into());
                    }
                    if record.build != self.build || record.registry != registry_fingerprint() {
                        return Err(nw_domain::DomainError::new("OWNER_VERSION_CONFLICT", "Another build owns this root; let its jobs/clients drain before updating").into());
                    }
                    self.binding.lock().await.bind_root(&record.root_id)?;
                    self.credential.ensure_open()?;
                    *self.cached.lock().await = Some(record.clone());
                    tracing::info!(target: crate::client::LOG_TARGET,
                        elapsed_ms = started.elapsed().as_millis(),
                        "Protected owner attachment completed"
                    );
                    return Ok(record);
                }
            }
            if bootstrap_gate.is_none() {
                match nw_platform::files::RootLock::acquire(&runtime_root) {
                    Ok(gate) => bootstrap_gate = Some(gate),
                    Err(error) if error.code == "OWNER_BUSY" => {}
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
            if may_spawn && !spawned {
                self.credential.ensure_open()?;
                #[cfg(windows)]
                nw_platform::process::prevent_stdio_inheritance()?;
                let mut command = tokio::process::Command::new(std::env::current_exe()?);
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
                command.creation_flags(0x00000008 | 0x00000200);
                let mut child = nw_platform::process::with_process_launch(|| command.spawn())
                    .context("Cannot start the protected owner")?;
                let stdout = child.stdout.take();
                tracing::info!(target: crate::client::LOG_TARGET, process_id = child.id(), "Protected owner child spawned");
                let storage_unavailable = storage_unavailable.clone();
                tokio::spawn(async move {
                    match child.wait().await {
                        Ok(status) if status.success() => {
                            tracing::debug!(target: crate::client::LOG_TARGET, "Protected owner child exited normally")
                        }
                        Ok(status) => {
                            let diagnostic = collect_owner_startup_failure(stdout, started).await;
                            if diagnostic.record().is_some_and(|record| {
                                record.code == OwnerStartupCode::RestorationUnavailable
                            }) {
                                storage_unavailable.store(true, Ordering::Release);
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
            if storage_unavailable.load(Ordering::Acquire) {
                return Err(nw_domain::DomainError::new(
                    "RESTORATION_UNAVAILABLE",
                    "The selected data root cannot provide the required durable storage operations. Select a supported local volume with --data-dir.",
                )
                .into());
            }
            if started.elapsed() > Duration::from_secs(20) {
                return Err(nw_domain::DomainError::new(
                    "OWNER_START_TIMEOUT",
                    "Owner is busy, recovering, or cannot initialize the protected root",
                )
                .into());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}
