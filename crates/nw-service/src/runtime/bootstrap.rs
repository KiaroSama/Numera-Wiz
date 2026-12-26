//! Open the exact owner root and recover its persisted state.
//! Explicit application startup may bootstrap a genuinely absent MediaV1 root.
use super::*;

pub(in crate::runtime) fn load_preferences(
    root: &Path,
) -> nw_domain::preferences::StudioPreferences {
    let path = root.join("preferences.json");
    let Ok(bytes) = std::fs::read(&path) else {
        return nw_domain::preferences::StudioPreferences::default();
    };
    let mut prefs = serde_json::from_slice::<nw_domain::preferences::StudioPreferences>(&bytes)
        .unwrap_or_default();
    prefs.clamp();
    prefs
}

pub(in crate::runtime) fn save_preferences(
    root: &Path,
    prefs: &nw_domain::preferences::StudioPreferences,
) {
    let path = root.join("preferences.json");
    let tmp = root.join("preferences.json.tmp");
    if let Ok(bytes) = serde_json::to_vec_pretty(prefs)
        && std::fs::write(&tmp, bytes).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
}

impl Service {
    pub async fn open(root: PathBuf, components: Option<(PathBuf, PathBuf)>) -> Result<Arc<Self>> {
        Self::open_internal(root, components, false).await
    }
    pub(super) async fn open_internal(
        root: PathBuf,
        components: Option<(PathBuf, PathBuf)>,
        application_startup: bool,
    ) -> Result<Arc<Self>> {
        Self::open_runtime(root, components, application_startup, false).await
    }
    pub(super) async fn open_runtime(
        root: PathBuf,
        components: Option<(PathBuf, PathBuf)>,
        application_startup: bool,
        defer_dispatcher: bool,
    ) -> Result<Arc<Self>> {
        let _startup = startup::StageTiming::start(application_startup, "Open application service");
        let (selected_root, store, root_lease, maintenance_pending) = tokio::task::spawn_blocking(move || {
            let root_stage =
                startup::StageTiming::start(application_startup, "Resolve protected root path");
            std::fs::create_dir_all(&root).map_err(files::io_error)?;
            let root = std::fs::canonicalize(root).map_err(files::io_error)?;
            drop(root_stage);
            let store_stage =
                startup::StageTiming::start(application_startup, "Attach and recover selected store");
            let selection_stage = startup::StageTiming::start(
                application_startup,
                "Acquire root ownership and select generation",
            );
            let lease = nw_store::generations::RootLease::acquire(&root)?;
            let selection = lease.selection()?;
            let path = lease.path(&selection)?;
            if selection.activation_id.is_some() && !path.join("store.redb").try_exists().map_err(files::io_error)? {
                return Err(DomainError::new("STORE_ACTIVATION_INVALID", "Selected complete generation is missing; no empty store was initialized"));
            }
            drop(selection_stage);
            let store = if application_startup && selection.activation_id.is_none()
                && !path.join("store.redb").try_exists().map_err(files::io_error)? {
                let profiles = {
                    let _stage = startup::StageTiming::start(
                        application_startup,
                        "Prepare compatible genesis profiles",
                    );
                    Self::genesis_profiles(&root)?
                };
                let _stage = startup::StageTiming::start(
                    application_startup,
                    "Create and publish compatible genesis",
                );
                Store::initialize_fresh_legacy_prefix(&lease, &profiles)?
            } else {
                let _stage = startup::StageTiming::start(
                    application_startup,
                    "Open selected generation",
                );
                Store::open_selected(&lease)?
            };
            if application_startup {
                let _stage = startup::StageTiming::start(
                    true,
                    "Recover compatible genesis prefix",
                );
                store.recover_genesis_prefix(&lease)?;
            }
            if selection.root_id.as_deref().is_some_and(|expected| expected != store.root_id()) {
                return Err(DomainError::new("OWNER_IDENTITY_CONFLICT", "Selected store and activation root differ"));
            }
            let migration_stage = startup::StageTiming::start(
                application_startup,
                "Recover accepted legacy migration",
            );
            let recovery = store.recover_migration(&lease, || {
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .map(|duration|duration.as_secs()).map_err(|_|DomainError::new("CLOCK_ROLLBACK","Wall clock predates Unix epoch"))
            });
            drop(migration_stage);
            if let Err(error) = recovery {
                tracing::warn!(target: crate::runtime::LOG_TARGET, code=%error.code, "Accepted migration remains in maintenance mode; retained copies were preserved");
            }
            let enablement_stage = startup::StageTiming::start(
                application_startup,
                "Recover accepted media enablement",
            );
            let media_recovery = store.recover_media_enablement(&lease, || {
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_secs()).map_err(|_| DomainError::new("CLOCK_ROLLBACK", "Wall clock predates Unix epoch"))
            });
            drop(enablement_stage);
            if let Err(error) = media_recovery.and_then(|()| {
                let _stage = startup::StageTiming::start(
                    application_startup,
                    "Recover accepted media restoration",
                );
                store.recover_media_restoration(&lease)
            }) {
                tracing::warn!(target: crate::runtime::LOG_TARGET, code=%error.code, "Accepted media generation recovery remains pending before ordinary admission");
            }
            drop(store_stage);
            let profiles_stage =
                startup::StageTiming::start(application_startup, "Check default profile availability");
            let maintenance_pending =
                store.pending_migration()?.is_some() || store.pending_media_maintenance()?;
            if !maintenance_pending && store.get::<AccessProfile>("profile/agent")?.is_none() {
                store.put(
                    "profile/agent",
                    &AccessProfile {
                        schema_version: 2,
                        id: "agent".into(),
                        name: "agent".into(),
                        principal: Uuid::new_v4().to_string(),
                        revision: 1,
                        enabled: true,
                        client_sessions: false,
                        mode: ProfileMode::Discovery,
                        owned_object_access: false,
                        allowed_command_ids: BTreeSet::from([
                            "commands.list".into(),
                            "commands.schema".into(),
                            "access.replay_scope.create".into(),
                        ]),
                        object_grants: Vec::new(),
                        read_roots: vec![],
                        write_roots: vec![],
                    },
                )?;
            }
            if !maintenance_pending && store.get::<AccessProfile>("profile/browser")?.is_none() {
                let assets = nw_platform::security::private_directory(&root.join("assets"))?;
                let exports = nw_platform::security::private_directory(&root.join("exports"))?;
                store.put(
                    "profile/browser",
                    &AccessProfile {
                        schema_version: 2,
                        id: "browser".into(),
                        name: "browser".into(),
                        principal: Uuid::new_v4().to_string(),
                        revision: 1,
                        enabled: true,
                        client_sessions: true,
                        mode: ProfileMode::Operate,
                        owned_object_access: true,
                        allowed_command_ids: nw_domain::access::ordinary_commands(),
                        object_grants: Vec::new(),
                        read_roots: vec![files::path_text(&assets)?],
                        write_roots: vec![files::path_text(&exports)?],
                    },
                )?;
            }
            drop(profiles_stage);
            Ok((root, store, lease, maintenance_pending))
        })
        .await
        .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))??;
        let engine_stage =
            startup::StageTiming::start(application_startup, "Initialize engine components");
        let mut deferred_engine_paths = None;
        let engine = match components {
            Some((ffmpeg, ffprobe)) => match configured_engine(&ffmpeg, &ffprobe).await {
                Ok(engine) => Some(engine),
                Err(error) if maintenance_pending => {
                    tracing::warn!(
                        target: crate::runtime::LOG_TARGET,
                        code = %error.code,
                        "Configured engine is unavailable during pending owner maintenance"
                    );
                    deferred_engine_paths = Some((ffmpeg, ffprobe));
                    None
                }
                Err(error) => return Err(error),
            },
            None => None,
        };
        drop(engine_stage);
        let state_stage =
            startup::StageTiming::start(application_startup, "Construct owner runtime state");
        let executable = std::env::current_exe().map_err(files::io_error)?;
        let application_code_root =
            std::fs::canonicalize(executable.parent().ok_or_else(|| {
                DomainError::new("COMPONENT_UNAVAILABLE", "Application directory is required")
            })?)
            .map_err(files::io_error)?;
        let (events, _) = broadcast::channel(128);
        let (dispatcher, receiver) = tokio::sync::mpsc::channel(128);
        let mandate = Mutex::new(None);
        let service = Arc::new(Self {
            store: Arc::new(store),
            root: selected_root.clone(),
            application_code_root,
            epoch: Uuid::new_v4().to_string(),
            engine: engine.map_or_else(std::sync::OnceLock::new, std::sync::OnceLock::from),
            deferred_engine_paths,
            mutation: Mutex::new(()),
            program_project_generation: AtomicU64::new(0),
            maintenance: std::sync::RwLock::new(()),
            root_lease,
            credentials: Mutex::new(Arc::new(())),
            snapshots: Mutex::new(read_model::Snapshots::default()),
            viewports: Mutex::new(viewport_sessions::Sessions::default()),
            project_writers: Mutex::new(HashMap::new()),
            clock: clock::SessionClock::default(),
            origins: Mutex::new(HashMap::new()),
            requests: Arc::new(Semaphore::new(16)),
            heavy: Arc::new(Semaphore::new(1)),
            batch_preflights: Arc::new(Semaphore::new(2)),
            transfers: Arc::new(Semaphore::new(2)),
            artifact_manifests: Semaphore::new(2),
            browser_segments: Mutex::new(HashMap::new()),
            program_monitors: Mutex::new(HashMap::new()),
            browser_captures: Arc::new(Semaphore::new(2)),
            native_preview_slot: Arc::new(Semaphore::new(1)),
            native_preview_generation: AtomicU64::new(0),
            native_preview: Mutex::new(None),
            frame_cache: media::FrameCache::default(),
            preferences: Mutex::new(load_preferences(&selected_root)),
            pending: Arc::new(AtomicUsize::new(0)),
            dispatcher,
            dispatcher_receiver: Mutex::new(Some(scheduler::RetainedDispatcher {
                receiver,
                records_recovered: false,
            })),
            dispatcher_ready: std::sync::atomic::AtomicBool::new(false),
            uploads_recovered: std::sync::atomic::AtomicBool::new(false),
            dispatch_recovery_generation: AtomicU64::new(0),
            dispatch_recovery_wake: Arc::new(Notify::new()),
            #[cfg(test)]
            dispatch_faults: AtomicU64::new(0),
            execution_quarantined: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            cold_custody_recovered: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            execution_admission: Arc::new(tokio::sync::Mutex::new(())),
            cancellations: Mutex::new(HashMap::new()),
            media_settlements: Mutex::new(VecDeque::new()),
            events,
            presentation_events: Mutex::default(),
            mandate,
            #[cfg(test)]
            preflight_hook: Mutex::new(None),
            #[cfg(test)]
            request_mutation_wait_hook: Mutex::new(None),
            #[cfg(test)]
            catalog_hook: Mutex::new(None),
        });
        drop(state_stage);
        Self::start_snapshot_reaper(&service);
        if maintenance_pending {
            service.dispatcher_ready.store(true, Ordering::Release);
            Self::start_dispatch_recovery(&service);
            return Ok(service);
        }
        if application_startup {
            service.initialize_application_media().await?;
        }
        if defer_dispatcher {
            Self::start_dispatch_recovery(&service);
            return Ok(service);
        }
        let dispatcher_stage =
            startup::StageTiming::start(application_startup, "Recover durable dispatcher");
        service.dispatcher_ready.store(true, Ordering::Release);
        let starting = service.clone();
        let recovery = tokio::task::spawn_blocking(move || starting.resume_dispatcher())
            .await
            .map_err(|error| DomainError::new("RECOVERY_FAILED", error.to_string()))?;
        let needs_scan = match recovery {
            Ok(queued) => queued,
            Err(error) if scheduler::recovery_retryable(&error) => {
                tracing::warn!(code = %error.code, "Initial dispatch recovery remains deferred");
                true
            }
            Err(error) => return Err(error),
        };
        Self::start_dispatch_recovery(&service);
        if needs_scan {
            service.request_dispatch_recovery();
        }
        drop(dispatcher_stage);
        Ok(service)
    }

    pub(super) fn engine_recovery_pending(&self) -> bool {
        self.deferred_engine_paths.is_some() && self.engine.get().is_none()
    }

    // The existing single dispatcher recovery task calls this before resuming the receiver.
    pub(super) async fn recover_configured_engine(self: &Arc<Self>) -> Result<()> {
        let Some((ffmpeg, ffprobe)) = &self.deferred_engine_paths else {
            return Ok(());
        };
        if self.engine.get().is_some() {
            return Ok(());
        }
        let service = self.clone();
        let maintenance_pending = tokio::task::spawn_blocking(move || {
            Ok::<_, DomainError>(
                service.store.pending_migration()?.is_some()
                    || service.store.pending_media_maintenance()?,
            )
        })
        .await
        .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))??;
        if !maintenance_pending {
            let admitted = configured_engine(ffmpeg, ffprobe).await?;
            let _ = self.engine.set(admitted);
        }
        Ok(())
    }
}

async fn configured_engine(ffmpeg: &Path, ffprobe: &Path) -> Result<ConfiguredEngine> {
    let engine = Engine::new(ffmpeg.to_owned(), ffprobe.to_owned()).await?;
    let code_root = |component: &nw_domain::records::FileIdentity| {
        Path::new(&component.path)
            .parent()
            .map(Path::to_owned)
            .ok_or_else(|| {
                DomainError::new("COMPONENT_UNAVAILABLE", "Component directory is required")
            })
    };
    let code_roots = [code_root(&engine.ffmpeg)?, code_root(&engine.ffprobe)?];
    Ok(ConfiguredEngine { engine, code_roots })
}
