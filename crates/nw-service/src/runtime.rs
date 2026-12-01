//! The owner is the sole command authority, durable acceptor and scheduler.
mod artifacts;
mod asset_presets;
mod batches;
mod binary_interchange;
mod configured_audio;
mod maintenance;
mod media;
mod media_jobs;
mod nvidia;
mod presentation_events;
mod scheduler;
mod startup;
mod viewport_sessions;
pub use artifacts::ArtifactTransfer;
mod clock;
mod folders;
mod project_authorization;
mod projects;
mod read_model;
mod registered_inventory;
mod uploads;
use nw_domain::{
    DomainError, Result,
    access::{
        AccessProfile, CredentialInput, ExecutionAuthorization, ObjectAction, ObjectKind,
        ProfileInput, ProfileMode, Publication,
    },
    commands::{
        self, CleanInput, Empty, IdInput, PathInput, Request, Response, StateClass, SubmitInput,
    },
    records::{Asset, Job, JobState, Plan},
};
use nw_engine::{Engine, ExecutionEvent, Observer};
use nw_platform::files;
use nw_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};
use tokio::sync::{Semaphore, broadcast};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Context {
    pub principal: String,
    pub profile: Option<String>,
}
#[cfg(test)]
type PreflightHook = Arc<dyn Fn() + Send + Sync>;
#[derive(Serialize, Deserialize)]
struct Credential {
    context: Context,
    epoch: String,
    expires: u64,
    #[serde(default)]
    last_active: u64,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    audience: u64,
    #[serde(default)]
    revoked: bool,
}
pub struct Service {
    pub store: Arc<Store>,
    pub epoch: String,
    engine: Option<Engine>,
    root: PathBuf,
    code_roots: Vec<PathBuf>,
    mutation: Mutex<()>,
    maintenance: std::sync::RwLock<()>,
    root_lease: Arc<nw_store::generations::RootLease>,
    credentials: Mutex<()>,
    snapshots: Mutex<read_model::Snapshots>,
    viewports: Mutex<viewport_sessions::Sessions>,
    project_writers: Mutex<HashMap<String, nw_platform::project_lease::ProjectWriterLease>>,
    clock: clock::SessionClock,
    origins: Mutex<HashMap<String, u64>>,
    requests: Arc<Semaphore>,
    heavy: Arc<Semaphore>,
    batch_preflights: Arc<Semaphore>,
    transfers: Arc<Semaphore>,
    browser_segments: Mutex<HashMap<String, media::BrowserSegmentLease>>,
    program_monitors: Mutex<HashMap<Uuid, media::browser_segment::ProgramMonitorLease>>,
    browser_captures: Arc<Semaphore>,
    native_preview_slot: Arc<Semaphore>,
    native_preview_generation: AtomicU64,
    native_preview: Mutex<Option<Arc<media::native_preview::Session>>>,
    pending: Arc<AtomicUsize>,
    dispatcher: tokio::sync::mpsc::Sender<String>,
    dispatcher_receiver: Mutex<Option<tokio::sync::mpsc::Receiver<String>>>,
    dispatcher_ready: std::sync::atomic::AtomicBool,
    execution_quarantined: std::sync::atomic::AtomicBool,
    cancellations: Mutex<HashMap<String, CancellationToken>>,
    events: broadcast::Sender<String>,
    presentation_events: Mutex<presentation_events::Journal>,
    #[cfg(test)]
    preflight_hook: Mutex<Option<PreflightHook>>,
    #[cfg(test)]
    catalog_hook: Mutex<Option<read_model::CatalogHook>>,
}
pub use media::browser_segment::{BrowserProgramMonitorCapture, BrowserProgramTransfer};
pub use media::native_preview::{NativePreviewTrack, NativePreviewTransfer};

fn lock_error() -> DomainError {
    DomainError::new("INTERNAL_ERROR", "Owner state lock was poisoned")
}
fn staging_path(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        [".numera-job-", ".numera-proof-", ".numera-owned-"]
            .iter()
            .any(|prefix| name.starts_with(*prefix))
    })
}
fn staging_denied() -> DomainError {
    DomainError::new(
        "PATH_DENIED",
        "Engine-owned staging and proof namespaces are not ordinary media paths",
    )
}
fn value(input: &impl Serialize) -> Result<Value> {
    serde_json::to_value(input)
        .map_err(|error| DomainError::new("SERIALIZATION_FAILED", error.to_string()))
}
fn named(prefix: &str, id: &str) -> Result<String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Invalid bounded object identifier",
        ));
    }
    Ok(format!("{prefix}/{id}"))
}
impl Service {
    pub async fn open(root: PathBuf, components: Option<(PathBuf, PathBuf)>) -> Result<Arc<Self>> {
        Self::open_internal(root, components, false).await
    }
    async fn open_internal(
        root: PathBuf,
        components: Option<(PathBuf, PathBuf)>,
        application_startup: bool,
    ) -> Result<Arc<Self>> {
        Self::open_runtime(root, components, application_startup, false).await
    }
    async fn open_runtime(
        root: PathBuf,
        components: Option<(PathBuf, PathBuf)>,
        application_startup: bool,
        defer_dispatcher: bool,
    ) -> Result<Arc<Self>> {
        let _startup = startup::StageTiming::start(application_startup, "Open application service");
        let root_stage =
            startup::StageTiming::start(application_startup, "Resolve protected root path");
        std::fs::create_dir_all(&root).map_err(files::io_error)?;
        let root = std::fs::canonicalize(root).map_err(files::io_error)?;
        let selected_root = root.clone();
        drop(root_stage);
        let store_stage =
            startup::StageTiming::start(application_startup, "Attach and recover selected store");
        let (store, root_lease) = tokio::task::spawn_blocking(move || {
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
                tracing::warn!(code=%error.code, "Accepted migration remains in maintenance mode; retained copies were preserved");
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
                tracing::warn!(code=%error.code, "Accepted media generation recovery remains pending before ordinary admission");
            }
            Ok((store, lease))
        })
        .await
        .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))??;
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
            let assets = nw_platform::security::private_directory(&selected_root.join("assets"))?;
            let exports = nw_platform::security::private_directory(&selected_root.join("exports"))?;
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
        let engine_stage =
            startup::StageTiming::start(application_startup, "Initialize engine components");
        let engine = match components {
            Some((ffmpeg, ffprobe)) => Some(Engine::new(ffmpeg, ffprobe).await?),
            None => None,
        };
        drop(engine_stage);
        let state_stage =
            startup::StageTiming::start(application_startup, "Construct owner runtime state");
        let executable = std::env::current_exe().map_err(files::io_error)?;
        let mut code_roots = vec![
            std::fs::canonicalize(executable.parent().ok_or_else(|| {
                DomainError::new("COMPONENT_UNAVAILABLE", "Application directory is required")
            })?)
            .map_err(files::io_error)?,
        ];
        if let Some(engine) = &engine {
            for component in [&engine.ffmpeg, &engine.ffprobe] {
                code_roots.push(
                    Path::new(&component.path)
                        .parent()
                        .ok_or_else(|| {
                            DomainError::new(
                                "COMPONENT_UNAVAILABLE",
                                "Component directory is required",
                            )
                        })?
                        .to_owned(),
                );
            }
        }
        code_roots.sort();
        code_roots.dedup();
        let (events, _) = broadcast::channel(128);
        let (dispatcher, receiver) = tokio::sync::mpsc::channel(128);
        let service = Arc::new(Self {
            store: Arc::new(store),
            root: selected_root,
            code_roots,
            epoch: Uuid::new_v4().to_string(),
            engine,
            mutation: Mutex::new(()),
            maintenance: std::sync::RwLock::new(()),
            root_lease,
            credentials: Mutex::new(()),
            snapshots: Mutex::new(read_model::Snapshots::default()),
            viewports: Mutex::new(viewport_sessions::Sessions::default()),
            project_writers: Mutex::new(HashMap::new()),
            clock: clock::SessionClock::default(),
            origins: Mutex::new(HashMap::new()),
            requests: Arc::new(Semaphore::new(16)),
            heavy: Arc::new(Semaphore::new(1)),
            batch_preflights: Arc::new(Semaphore::new(2)),
            transfers: Arc::new(Semaphore::new(2)),
            browser_segments: Mutex::new(HashMap::new()),
            program_monitors: Mutex::new(HashMap::new()),
            browser_captures: Arc::new(Semaphore::new(2)),
            native_preview_slot: Arc::new(Semaphore::new(1)),
            native_preview_generation: AtomicU64::new(0),
            native_preview: Mutex::new(None),
            pending: Arc::new(AtomicUsize::new(0)),
            dispatcher,
            dispatcher_receiver: Mutex::new(Some(receiver)),
            dispatcher_ready: std::sync::atomic::AtomicBool::new(false),
            execution_quarantined: std::sync::atomic::AtomicBool::new(false),
            cancellations: Mutex::new(HashMap::new()),
            events,
            presentation_events: Mutex::default(),
            #[cfg(test)]
            preflight_hook: Mutex::new(None),
            #[cfg(test)]
            catalog_hook: Mutex::new(None),
        });
        drop(state_stage);
        Self::start_snapshot_reaper(&service);
        if service.store.pending_migration()?.is_some()
            || service.store.pending_media_maintenance()?
        {
            service.dispatcher_ready.store(true, Ordering::Release);
            return Ok(service);
        }
        if application_startup {
            service.initialize_application_media().await?;
        }
        if defer_dispatcher {
            return Ok(service);
        }
        let dispatcher_stage =
            startup::StageTiming::start(application_startup, "Recover durable dispatcher");
        service.dispatcher_ready.store(true, Ordering::Release);
        let starting = service.clone();
        tokio::task::spawn_blocking(move || starting.resume_dispatcher())
            .await
            .map_err(|error| DomainError::new("RECOVERY_FAILED", error.to_string()))??;
        drop(dispatcher_stage);
        Ok(service)
    }
    pub fn owner(&self) -> Context {
        Context {
            principal: format!("owner-{}", self.store.root_id()),
            profile: None,
        }
    }
    #[cfg(test)]
    fn preflight_started(&self) {
        let hook = self.preflight_hook.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook();
        }
    }
    fn refresh_acceptance(
        &self,
        context: &Context,
        request: &Request,
        cancellation: &CancellationToken,
        _guard: &std::sync::MutexGuard<'_, ()>,
    ) -> Result<Option<Response>> {
        let policy = self.policy(context)?;
        if let Some(response) = self
            .store
            .replay_with_clock(&context.principal, request, || self.clock.now())?
        {
            return self.replay_view(context, request, response).map(Some);
        }
        if policy
            .as_ref()
            .is_some_and(|profile| !profile.allows_command(&request.command.id))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Current command authority was revoked during preflight",
            ));
        }
        if cancellation.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Request cancelled before fresh acceptance",
            ));
        }
        Ok(None)
    }
    pub fn client_lease_allowed(&self, context: &Context) -> Result<()> {
        if let Some(profile) = self.policy(context)?
            && !profile.client_sessions
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "This profile does not admit editor-client leases",
            ));
        }
        Ok(())
    }
    pub fn busy(&self) -> bool {
        self.pending.load(Ordering::Acquire) != 0 || self.requests.available_permits() < 16
    }
    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.events.subscribe()
    }
    pub fn profile_context(&self, name: &str) -> Result<Context> {
        let profile: AccessProfile =
            self.store.get(&named("profile", name)?)?.ok_or_else(|| {
                DomainError::new(
                    "PROFILE_NOT_FOUND",
                    "Explicit access profile does not exist",
                )
            })?;
        if !profile.enabled {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Access profile is revoked",
            ));
        }
        Ok(Context {
            principal: profile.principal,
            profile: Some(profile.id),
        })
    }
    fn policy(&self, context: &Context) -> Result<Option<AccessProfile>> {
        match &context.profile {
            None if context.principal == self.owner().principal => Ok(None),
            Some(name) => {
                let profile: AccessProfile =
                    self.store.get(&named("profile", name)?)?.ok_or_else(|| {
                        DomainError::new("PERMISSION_DENIED", "Access profile is missing")
                    })?;
                if !profile.enabled || profile.principal != context.principal {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Access profile is revoked or mismatched",
                    ));
                }
                Ok(Some(profile))
            }
            None => Err(DomainError::new(
                "PERMISSION_DENIED",
                "Owner authority cannot be selected by a caller",
            )),
        }
    }
    fn object(&self, context: &Context, id: &str, creator: &str) -> Result<()> {
        if let Some(profile) = self.policy(context)?
            && !profile.allows_asset(creator)
        {
            tracing::warn!(principal=%context.principal, object_id=id, creator, policy_revision=profile.revision, "Creator-scoped asset access denied");
            return Err(DomainError::object_not_found());
        }
        Ok(())
    }
    fn object_action(
        &self,
        context: &Context,
        kind: ObjectKind,
        id: &str,
        creator: &str,
        action: ObjectAction,
    ) -> Result<()> {
        if let Some(profile) = self.policy(context)?
            && !profile.allows_object(kind, id, creator, action)
        {
            tracing::warn!(principal=%context.principal, object_id=id, creator, kind=?kind, action=?action, policy_revision=profile.revision, "Object action denied under current policy");
            return Err(DomainError::object_not_found());
        }
        Ok(())
    }
    fn read_plan(&self, context: &Context, id: &str, action: ObjectAction) -> Result<Plan> {
        let raw: Value = self
            .store
            .get(&named("plan", id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        let creator = raw
            .get("creator")
            .and_then(Value::as_str)
            .ok_or_else(DomainError::object_not_found)?;
        self.object_action(context, ObjectKind::Plan, id, creator, action)?;
        let plan = nw_domain::plans::decode(raw)?;
        if plan.id != id {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Stored plan identity does not match its key",
            ));
        }
        Ok(plan)
    }
    fn plan_review(&self, context: &Context, plan: &Plan) -> Result<nw_domain::views::PlanReview> {
        let policy = self.policy(context)?;
        let source_visible = policy.as_ref().is_none_or(|profile| {
            profile
                .read_roots
                .iter()
                .any(|root| Path::new(&plan.source.identity.path).starts_with(root))
        });
        let output_visible = policy.as_ref().is_none_or(|profile| {
            profile
                .write_roots
                .iter()
                .chain(&profile.read_roots)
                .any(|root| Path::new(&plan.output).starts_with(root))
        });
        let actions = [ObjectAction::Read, ObjectAction::Submit]
            .into_iter()
            .filter(|action| {
                policy.as_ref().is_none_or(|profile| {
                    profile.allows_object(ObjectKind::Plan, &plan.id, &plan.creator, *action)
                })
            })
            .collect();
        let mut review = nw_domain::views::PlanReview::new(
            plan,
            source_visible,
            output_visible,
            policy.is_none(),
            policy.as_ref().map_or(0, |profile| profile.revision),
            actions,
        );
        let mut first_output_index =
            nw_domain::track_append::first_added_output_index(&plan.resolution, &plan.added_tracks);
        for (slot, input) in plan.added_tracks.iter().enumerate() {
            if self
                .object(context, &input.source.id, &input.source.creator)
                .is_ok()
                && self
                    .path(context, Path::new(&input.source.identity.path), false)
                    .is_ok()
            {
                review
                    .added_tracks
                    .push(nw_domain::views::AddedTrackReview {
                        input_slot: slot + 1,
                        source_id: input.source.id.clone(),
                        source_sha256: input.source.identity.sha256.clone(),
                        first_output_index,
                        streams: input.tracks.clone(),
                    });
            }
            first_output_index += input.tracks.len();
        }
        if let Some(join) = &plan.media_join {
            let mut offset = nw_domain::time::Rational::ZERO;
            for (position, (source, duration)) in join.all(&plan.source).enumerate() {
                if self.object(context, &source.id, &source.creator).is_ok()
                    && self
                        .path(context, Path::new(&source.identity.path), false)
                        .is_ok()
                {
                    review
                        .media_join
                        .push(nw_domain::media_join::SegmentReview {
                            position,
                            asset_id: source.id.clone(),
                            duration,
                            offset,
                        });
                }
                offset = offset.checked_add(duration)?;
            }
        }
        if let Some(burn) = &plan.subtitle_burn
            && source_visible
        {
            use nw_domain::subtitle_burn::{BurnReview, SubtitleSource};
            let (embedded_subtitle_stream, external_subtitle_asset) = match &burn.subtitle {
                SubtitleSource::Embedded { stream_index } => (Some(*stream_index), None),
                SubtitleSource::External { source } => {
                    let available = self.object(context, &source.id, &source.creator).is_ok()
                        && self
                            .path(context, Path::new(&source.identity.path), false)
                            .is_ok();
                    (None, available.then(|| source.id.clone()))
                }
            };
            review.subtitle_burn = Some(BurnReview {
                video_stream: burn.video_stream,
                embedded_subtitle_stream,
                external_subtitle_asset,
                audio: burn.audio.clone(),
                color: burn.color,
                quality: burn.quality,
                font_sha256: burn.font.sha256.clone(),
            });
        }
        Ok(review)
    }
    fn job_view(&self, context: &Context, job: &Job) -> Result<nw_domain::views::JobView> {
        use nw_domain::views::{ArtifactView, ErrorView, JobView};
        let policy = self.policy(context)?;
        let owner = policy.is_none();
        let actions = [ObjectAction::Read, ObjectAction::Control]
            .into_iter()
            .filter(|action| {
                policy.as_ref().is_none_or(|profile| {
                    profile.allows_object(ObjectKind::Job, &job.id, &job.creator, *action)
                })
            })
            .collect();
        Ok(JobView {
            native_nvidia_closure: job
                .native_nvidia_closure
                .as_ref()
                .filter(|_| owner)
                .cloned(),
            remux_progress: job.remux_progress.clone(),
            progress: job.progress.clone(),
            file_times: job
                .file_times
                .clone()
                .map(|value| nw_domain::views::FileTimeOutcomeView::new(value, owner)),
            id: job.id.clone(),
            state: job.state.clone(),
            plan: self.plan_review(context, &job.plan)?,
            artifact: job.artifact.as_ref().map(|artifact| ArtifactView {
                path: policy
                    .as_ref()
                    .is_none_or(|profile| {
                        profile
                            .read_roots
                            .iter()
                            .any(|root| Path::new(&artifact.path).starts_with(root))
                    })
                    .then(|| artifact.path.clone()),
                bytes: artifact.bytes.clone(),
                sha256: artifact.sha256.clone(),
            }),
            verification: job.verification.clone(),
            error: job.error.as_ref().map(|error| ErrorView {
                code: error.code.clone(),
                message: owner.then(|| error.message.clone()),
                retryable: error.retryable,
            }),
            prepared_stages: owner.then(|| job.prepared_stages.clone()),
            policy_revision: policy.as_ref().map_or(0, |profile| profile.revision),
            effective_actions: actions,
        })
    }
    fn replay_view(
        &self,
        context: &Context,
        request: &Request,
        response: Response,
    ) -> Result<Response> {
        let Some(profile) = self.policy(context)? else {
            return Ok(response);
        };
        let readable = match request.command.id.as_str() {
            nw_domain::projects::import_place::COMMAND => {
                let asset_id = response
                    .result
                    .as_ref()
                    .and_then(|result| result["created"]["asset_id"].as_str())
                    .ok_or_else(|| {
                        DomainError::new("STORAGE_ERROR", "Imported asset receipt identity missing")
                    })?;
                let asset: Asset = self
                    .store
                    .get(&named("asset", asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.project_receipt_readable(context, &response)?
                    && profile.allows_asset(&asset.creator)
                    && profile
                        .read_roots
                        .iter()
                        .any(|root| Path::new(&asset.identity.path).starts_with(root))
            }
            "projects.create"
            | "sequences.create"
            | "bins.add"
            | nw_domain::projects::BIN_UPDATE
            | "clips.place"
            | "clips.place_patched"
            | "clips.move"
            | nw_domain::projects::clipboard::DUPLICATE
            | "clips.link"
            | "clips.unlink"
            | "clips.split"
            | "clips.join_through_edit"
            | "clips.trim"
            | "clips.slip"
            | "clips.roll"
            | "clips.slide"
            | "clips.set_locked"
            | "clips.remove"
            | "tracks.set_enabled"
            | "tracks.set_locked"
            | "history.undo"
            | "history.redo"
            | "markers.place"
            | nw_domain::projects::MARKER_UPDATE
            | "markers.remove"
            | nw_domain::projects::notes::UPDATE
            | nw_domain::projects::asset_log::UPDATE
            | nw_domain::projects::asset_labels::UPDATE
            | nw_domain::projects::source_timecode::UPDATE
            | nw_domain::projects::relink::APPLY
            | nw_domain::projects::captions::UPDATE
            | nw_domain::projects::captions::SPLIT
            | nw_domain::projects::captions::RETIME
            | nw_domain::projects::captions::MERGE
            | nw_domain::projects::captions::REMOVE
            | nw_domain::projects::captions::ADD
            | nw_domain::projects::captions::MOVE
            | nw_domain::scene_analysis::APPLY_COMMAND
            | nw_domain::scene_analysis::PLACE_COMMAND
            | "timeline.remove_gap"
            | "mixer.set_track_gain"
            | "effects.add"
            | "effects.update"
            | "effects.remove"
            | nw_domain::projects::transitions::ADD
            | nw_domain::projects::transitions::REMOVE
            | "interchange.edl.import"
            | "interchange.otio.import"
            | "interchange.fcp7.import"
            | "interchange.fcpxml.import"
            | "interchange.aaf.import"
            | "interchange.omf.import" => self.project_receipt_readable(context, &response)?,
            nw_domain::projects::asset_presets::SAVE
            | nw_domain::projects::asset_presets::RENAME
            | nw_domain::projects::asset_presets::REMOVE => {
                profile.allows_command(nw_domain::projects::asset_presets::LIST)
                    && profile.allows_command(&request.command.id)
            }
            "assets.register_folder" => self.folder_receipt_readable(context, &response)?,
            "assets.register" => {
                let asset: Asset = commands::parse(response.result.clone().ok_or_else(|| {
                    DomainError::new("STORAGE_ERROR", "Retained asset receipt has no result")
                })?)?;
                profile.allows_asset(&asset.creator)
                    && profile
                        .read_roots
                        .iter()
                        .any(|root| Path::new(&asset.identity.path).starts_with(root))
            }
            "batches.submit" | "batches.cancel" => {
                self.batch_receipt_readable(context, &response)?
            }
            _ => true,
        };
        if readable {
            return Ok(response);
        }
        let digest = hex::encode(Sha256::digest(
            serde_json::to_vec(&response.result)
                .map_err(|error| DomainError::new("SERIALIZATION_FAILED", error.to_string()))?,
        ));
        Ok(Response {
            request_id: request.request_id.clone(),
            ok: false,
            receipt_id: response.receipt_id.clone(),
            result: Some(
                json!({"receipt_id":response.receipt_id,"completion_state":match request.command.id.as_str() {
                    "batches.submit" => "accepted", "batches.cancel" => "cancel_request_committed", _ => "completed",
                },"result_digest":digest}),
            ),
            error: Some(DomainError::new(
                "RECEIPT_RESULT_RESTRICTED",
                "Original command was committed; protected result fields are no longer readable under current grants",
            )),
        })
    }
    fn path(&self, context: &Context, path: &Path, write: bool) -> Result<PathBuf> {
        self.path_with_purpose(context, path, write, None)
    }
    fn plan_source_path(&self, context: &Context, plan: &Plan) -> Result<PathBuf> {
        let rights = nw_domain::plans::validate_requirements(plan)?;
        if rights.data_root != self.store.root_id() {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Reviewed requirements belong to another data root",
            ));
        }
        let managed = Path::new(&plan.source.identity.path).starts_with(self.root.join("assets"));
        match &rights.source_read.purpose {
            nw_domain::plans::SourcePurpose::NativeFile if managed => {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Managed input needs its creator-bound read purpose",
                ));
            }
            nw_domain::plans::SourcePurpose::CreatorBoundManaged { principal } => {
                if !managed || principal != &context.principal {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "This creator-bound input requires a newly reviewed plan",
                    ));
                }
                if context.profile.is_some() {
                    self.managed_read(context, Path::new(&plan.source.identity.path))?;
                }
            }
            nw_domain::plans::SourcePurpose::RetainedFolderCompanion { source } => {
                let snapshot = self.read_folder(context, &source.snapshot_id)?;
                let entry = snapshot.entries.get(source.index as usize);
                if managed
                    || snapshot.creator != plan.source.creator
                    || !entry.is_some_and(|entry| {
                        entry.outcome == nw_domain::ingest::FolderEntryOutcome::CompanionInventoried
                            && entry.identity.as_ref() == Some(&plan.source.identity)
                            && entry.source_object == plan.source.source_object
                    })
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Plan source differs from the retained folder companion",
                    ));
                }
            }
            _ => {}
        }
        self.root_authority(context, Path::new(&plan.source.identity.path), false)?;
        let path = self.path_with_purpose(
            context,
            Path::new(&plan.source.identity.path),
            false,
            Some(&plan.source.identity),
        )?;
        if let Some(object) = &plan.source.source_object {
            files::revalidate_source_object(&path, object)?;
        }
        for source in plan.external_sources() {
            let recorded: Asset = self
                .store
                .get(&named("asset", &source.id)?)?
                .ok_or_else(DomainError::object_not_found)?;
            self.object(context, &recorded.id, &recorded.creator)?;
            if recorded.id != source.id
                || recorded.identity != source.identity
                || recorded.source_object != source.source_object
            {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "External source differs from its registered identity",
                ));
            }
            let chosen = self.path(context, Path::new(&source.identity.path), false)?;
            if chosen != Path::new(&source.identity.path) {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "External source canonical path changed",
                ));
            }
            let object = source.source_object.as_ref().ok_or_else(|| {
                DomainError::new("INVALID_PLAN", "External source native identity is absent")
            })?;
            files::revalidate_source_object(&chosen, object)?;
        }
        Ok(path)
    }
    fn root_authority(&self, context: &Context, canonical: &Path, write: bool) -> Result<()> {
        if let Some(profile) = self.policy(context)? {
            let roots = if write {
                &profile.write_roots
            } else {
                &profile.read_roots
            };
            if !roots
                .iter()
                .any(|root| canonical.starts_with(Path::new(root)))
            {
                return Err(DomainError::new(
                    "PATH_DENIED",
                    "Current profile has no grant for this native path",
                ));
            }
        }
        Ok(())
    }
    fn check_media_namespace(&self, canonical: &Path, write: bool) -> Result<()> {
        if staging_path(canonical) {
            return Err(staging_denied());
        }
        if ["state", "runtime", "logs", "ingest"]
            .iter()
            .any(|name| canonical.starts_with(self.root.join(name)))
            || (write && canonical.starts_with(self.root.join("assets")))
        {
            return Err(DomainError::new(
                "PATH_DENIED",
                "Protected owner namespaces and managed objects are not media output targets",
            ));
        }
        if write
            && !canonical.starts_with(self.root.join("exports"))
            && self
                .code_roots
                .iter()
                .any(|root| canonical.starts_with(root))
        {
            return Err(DomainError::new(
                "PATH_DENIED",
                "Application and component folders cannot receive media exports. Choose another destination.",
            ));
        }
        Ok(())
    }
    fn path_with_purpose(
        &self,
        context: &Context,
        path: &Path,
        write: bool,
        purpose: Option<&nw_domain::records::FileIdentity>,
    ) -> Result<PathBuf> {
        if staging_path(path) {
            return Err(staging_denied());
        }
        let canonical = if write {
            files::output_path(path)?
        } else {
            files::source_path(path)?
        };
        self.check_media_namespace(&canonical, write)?;
        if purpose.is_some_and(|identity| write || canonical != Path::new(&identity.path)) {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Captured input purpose does not match its canonical dependency",
            ));
        }
        if !write
            && purpose.is_none()
            && context.profile.is_some()
            && canonical.starts_with(self.root.join("assets"))
        {
            self.managed_read(context, &canonical)?;
        }
        self.root_authority(context, &canonical, write)?;
        Ok(canonical)
    }
    fn engine(&self) -> Result<&Engine> {
        self.engine.as_ref().ok_or_else(|| {
            DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "No admitted FFmpeg/ffprobe component profile is installed",
            )
        })
    }
    pub fn authenticate(&self, token: &str) -> Result<Context> {
        self.authenticate_at(token, None, true)
    }
    pub fn authenticate_at(
        &self,
        token: &str,
        origin: Option<&str>,
        active: bool,
    ) -> Result<Context> {
        let _admission = self.ordinary_admission()?;
        let _guard = self.credentials.lock().map_err(|_| lock_error())?;
        let now = self.clock.now()?;
        let (key, mut credential) = self.validated_credential_locked(token, origin, now)?;
        if active && now > credential.last_active {
            credential.last_active = now;
            self.store.put(&key, &credential)?;
        }
        Ok(credential.context)
    }
    // Caller holds ordinary admission and the credential mutex, in that order.
    fn validated_credential_locked(
        &self,
        token: &str,
        origin: Option<&str>,
        now: u64,
    ) -> Result<(String, Credential)> {
        if token.len() > 256 {
            return Err(DomainError::new(
                "AUTHENTICATION_REQUIRED",
                "Invalid credential",
            ));
        }
        let key = format!(
            "credential/{}",
            hex::encode(Sha256::digest(token.as_bytes()))
        );
        let credential: Credential = self.store.get(&key)?.ok_or_else(|| {
            DomainError::new(
                "AUTHENTICATION_REQUIRED",
                "Credential is missing or revoked",
            )
        })?;
        if credential.revoked
            || credential.epoch != self.epoch
            || now >= credential.expires
            || now.saturating_sub(credential.last_active) >= 7200
            || credential.origin.as_deref() != origin
            || credential.audience != self.origin_generation(origin)?
        {
            return Err(DomainError::new(
                "AUTHENTICATION_REQUIRED",
                "Credential expired or owner epoch changed",
            ));
        }
        self.policy(&credential.context)?;
        Ok((key, credential))
    }
    pub fn release_private_credential(&self, token: &str, context: &Context) -> Result<()> {
        if context.profile.is_none() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Only a scoped credential can release itself",
            ));
        }
        let _admission = self.ordinary_admission()?;
        let _guard = self.credentials.lock().map_err(|_| lock_error())?;
        let (key, credential) = self.validated_credential_locked(token, None, self.clock.now()?)?;
        if credential.context.principal != context.principal
            || credential.context.profile != context.profile
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The authenticated context does not own this credential",
            ));
        }
        self.store.remove(&key)
    }
    fn origin_generation(&self, origin: Option<&str>) -> Result<u64> {
        let generations = self.origins.lock().map_err(|_| lock_error())?;
        Ok(origin
            .and_then(|origin| generations.get(origin))
            .copied()
            .unwrap_or(0))
    }
    pub fn advance_origin(&self, origin: &str) -> Result<()> {
        let mut generations = self.origins.lock().map_err(|_| lock_error())?;
        if generations.len() >= 128 && !generations.contains_key(origin) {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Public audience transition quota reached; restart after work drains",
            ));
        }
        let generation = generations.entry(origin.into()).or_default();
        *generation = generation
            .checked_add(1)
            .ok_or_else(|| DomainError::new("RESOURCE_LIMIT", "Audience generation exhausted"))?;
        Ok(())
    }
    pub fn credential(&self, name: &str) -> Result<String> {
        self.credential_for_origin(name, None)
    }
    pub fn credential_for_origin(&self, name: &str, origin: Option<String>) -> Result<String> {
        self.credential_for_origin_bound(name, origin, None)
            .map(|(bearer, _)| bearer)
    }
    pub fn credential_for_origin_bound(
        &self,
        name: &str,
        origin: Option<String>,
        expected_principal: Option<&str>,
    ) -> Result<(String, Context)> {
        let _admission = self.ordinary_admission()?;
        let _guard = self.credentials.lock().map_err(|_| lock_error())?;
        let context = self.profile_context(name)?;
        if expected_principal.is_some_and(|principal| principal != context.principal) {
            return Err(DomainError::new(
                "PRINCIPAL_CHANGED",
                "The selected profile no longer names the adapter's original principal",
            ));
        }
        let now = self.clock.now()?;
        let mut live = 0;
        for (key, credential) in self.store.rows::<Credential>("credential/", 10000)? {
            if credential.revoked
                || credential.epoch != self.epoch
                || credential.expires <= now
                || now.saturating_sub(credential.last_active) >= 7200
                || credential.audience != self.origin_generation(credential.origin.as_deref())?
            {
                self.store.remove(&key)?;
            } else if credential.context.principal == context.principal {
                live += 1;
            }
        }
        if live >= 32 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Profile credential quota reached",
            ));
        }
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let key = format!(
            "credential/{}",
            hex::encode(Sha256::digest(token.as_bytes()))
        );
        self.store.put(
            &key,
            &Credential {
                context: context.clone(),
                epoch: self.epoch.clone(),
                expires: now.checked_add(8 * 3600).ok_or_else(|| {
                    DomainError::new("RESOURCE_LIMIT", "Credential clock range exhausted")
                })?,
                last_active: now,
                audience: self.origin_generation(origin.as_deref())?,
                origin,
                revoked: false,
            },
        )?;
        Ok((token, context))
    }
    pub async fn dispatch(self: &Arc<Self>, context: Context, request: Request) -> Response {
        self.dispatch_cancel(context, request, CancellationToken::new())
            .await
    }
    pub async fn dispatch_cancel(
        self: &Arc<Self>,
        context: Context,
        request: Request,
        cancellation: CancellationToken,
    ) -> Response {
        let id = request.request_id.clone();
        let operation = request.command.id.clone();
        tracing::debug!(request_id=%id, command=%operation, principal=%context.principal, "command.received");
        let permit = match self.requests.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                return Response::error(
                    &id,
                    DomainError::new("RESOURCE_LIMIT", "Owner request capacity reached"),
                );
            }
        };
        let _cancel_on_disconnect = cancellation.clone().drop_guard();
        let service = self.clone();
        let resumes_maintenance = operation.starts_with("maintenance.");
        let response = match tokio::task::spawn_blocking(move || {
            let _work_permit = permit;
            let event = commands::descriptor(&request.command.id)
                .filter(|descriptor| matches!(descriptor.state_class, StateClass::DurableMutation))
                .map(|_| (context.principal.clone(), request.command.id.clone()));
            let result = service.dispatch_sync(context, request, cancellation);
            if let Some((principal, command)) = event {
                service.record_presentation_event(principal, command, &result);
            }
            #[cfg(test)]
            if resumes_maintenance && result.as_ref().is_ok_and(|response| response.ok) {
                service.preflight_started();
            }
            // This owner work continues if its caller disconnects. dispatch_sync
            // has released its admission/mutation guards before recovery starts.
            if resumes_maintenance && result.as_ref().is_ok_and(|response| response.ok)
                && let Err(error) = service.resume_dispatcher()
            {
                tracing::error!(code=%error.code, "Accepted maintenance retains deferred dispatcher recovery");
            }
            result
        })
        .await
        {
            Ok(Ok(response)) => response,
            Ok(Err(error)) => Response::error(&id, error),
            Err(error) => {
                Response::error(&id, DomainError::new("WORKER_FAILED", error.to_string()))
            }
        }
        .bounded();
        tracing::info!(request_id=%id, command=%operation, ok=response.ok, code=response.error.as_ref().map_or("OK", |error| error.code.as_str()), receipt_id=response.receipt_id.as_deref().unwrap_or(""), "command.completed");
        response
    }
    fn dispatch_sync(
        self: &Arc<Self>,
        context: Context,
        request: Request,
        cancellation: CancellationToken,
    ) -> Result<Response> {
        request.validate()?;
        let _admission = self.command_admission(&request.command.id)?;
        if ["maintenance.plan", "maintenance.migrate"].contains(&request.command.id.as_str()) {
            self.snapshots
                .lock()
                .map_err(|_| lock_error())?
                .clear_project_reads();
        }
        let descriptor = commands::descriptor(&request.command.id)
            .ok_or_else(|| DomainError::new("UNKNOWN_COMMAND", "Unregistered command"))?;
        let durable = matches!(descriptor.state_class, StateClass::DurableMutation);
        let guard = if durable || matches!(descriptor.state_class, StateClass::Bootstrap) {
            Some(self.mutation.lock().map_err(|_| lock_error())?)
        } else {
            None
        };
        let policy = self.policy(&context)?;
        let now = self.clock.now()?;
        if durable
            && let Some(response) =
                self.store
                    .replay_with_clock(&context.principal, &request, || self.clock.now())?
        {
            if request.command.id == "maintenance.migrate"
                && policy.is_none()
                && !self.execution_quarantined.load(Ordering::Acquire)
            {
                self.store
                    .recover_migration(&self.root_lease, || self.clock.now())?;
            }
            if policy.is_none()
                && request.command.id.starts_with("maintenance.")
                && request.command.id.ends_with(".accept")
                && !self.execution_quarantined.load(Ordering::Acquire)
            {
                self.store
                    .recover_media_enablement(&self.root_lease, || self.clock.now())?;
                self.store.recover_media_restoration(&self.root_lease)?;
            }
            return self.replay_view(&context, &request, response);
        }
        if let Some(profile) = &policy
            && !profile.allows_command(&request.command.id)
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Command is outside the explicit profile allowlist",
            ));
        }
        if !durable && (request.idempotency_key.is_some() || request.replay_scope.is_some()) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Only durable mutations accept replay scope or idempotency key",
            ));
        }
        if cancellation.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Request cancelled before new acceptance",
            ));
        }
        if self.execution_quarantined.load(Ordering::Acquire)
            && [
                "jobs.submit",
                "jobs.plan",
                "batches.submit",
                "timeline.render",
                "timeline.render_mixed",
                "timeline.preview_frame",
                nw_domain::preview::FRAME_EXPORT_COMMAND,
                nw_domain::gif_export::COMMAND,
                nw_domain::scopes::COMMAND,
                nw_domain::scopes::STATISTICS_COMMAND,
                "media.probe",
                "media.cut",
                "media.encode",
                "media.encode_folder_plan",
                "media.join",
                "media.retime",
                "subtitles.burn",
                "media.split_plan",
                "media.analyze.volume",
                "media.analyze.loudness",
                "audio.edit",
                "audio.normalize",
                "media.analyze.reference",
                "media.analyze.stream",
                nw_domain::cover_extract::COMMAND,
                nw_domain::scene_analysis::COMMAND,
                "media.analyze.audio_tracks",
                nw_domain::projects::reverse_match::COMMAND,
                nw_domain::projects::source_availability::COMMAND,
                "media.preview_frame",
                nw_domain::preview::OBSERVE_COMMAND,
                "previews.source_segment",
                nw_domain::preview::PROGRAM_SEGMENT_COMMAND,
                "capabilities.refresh",
                "chapters.remove",
                "chapters.import",
                "disposition.patch",
                "metadata.patch",
                nw_domain::video_signaling::COMMAND,
                nw_domain::video_signaling::estimate::COMMAND,
                "assets.register",
                nw_domain::projects::import_place::COMMAND,
                "assets.register_folder",
                "streams.clean",
                "streams.add",
                "streams.replace",
                "streams.extract",
                "streams.extract.batch_plan",
                "streams.extract.folder_batch_plan",
                "streams.clean.batch_plan",
                "streams.clean.folder_batch_plan",
            ]
            .contains(&request.command.id.as_str())
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Execution capacity remains quarantined until owned-process reconciliation confirms termination",
            ));
        }
        let runtime = tokio::runtime::Handle::current();
        let params = request.params.clone();
        let result = match request.command.id.as_str() {
            "timeline.render" => return self.media_review(&context, &request, &cancellation),
            "timeline.render_mixed" => {
                drop(guard);
                let (plan, _) = self.prepare_mixed_review(
                    &context,
                    &request,
                    &commands::parse(params)?,
                    &cancellation,
                )?;
                return Ok(Response::success(&request.request_id, plan).bounded());
            }
            "interchange.edl.export"
            | "interchange.otio.export"
            | "interchange.fcp7.export"
            | "interchange.fcpxml.export"
            | "interchange.aaf.export"
            | "interchange.omf.export" => {
                let input: nw_domain::interchange::EdlInput = commands::parse(params)?;
                let project = request.project.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "VALIDATION_ERROR",
                        "Interchange export requires a project context",
                    )
                })?;
                let read = self.read_project(&context, &project.id, ObjectAction::Read)?;
                let capture = nw_domain::media::capture_mixed(
                    &read,
                    &input.sequence_id,
                    input.revision,
                    input.range,
                )?;
                drop(read);
                match request.command.id.as_str() {
                    "interchange.edl.export" => value(&nw_domain::interchange::export_cmx3600(
                        &capture,
                        &input.track_id,
                    )?)?,
                    "interchange.fcp7.export" => value(&nw_domain::interchange::fcp7::export(
                        &capture,
                        &input.track_id,
                    )?)?,
                    "interchange.fcpxml.export" => value(&nw_domain::interchange::fcpxml::export(
                        &capture,
                        &input.track_id,
                    )?)?,
                    "interchange.aaf.export" | "interchange.omf.export" => {
                        let format = if request.command.id == "interchange.aaf.export" {
                            binary_interchange::Format::Aaf
                        } else {
                            binary_interchange::Format::Omf
                        };
                        value(&self.export_binary_track(
                            &context,
                            &request.command.id,
                            format,
                            &capture,
                            &input.track_id,
                            &cancellation,
                        )?)?
                    }
                    _ => value(&nw_domain::interchange::export_otio(
                        &capture,
                        &input.track_id,
                    )?)?,
                }
            }
            "timeline.preview_frame" => {
                drop(guard);
                let frame = self.timeline_frame(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&frame)?).bounded());
            }
            nw_domain::preview::FRAME_EXPORT_COMMAND => {
                drop(guard);
                let frame = self.export_timeline_frame(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&frame)?).bounded());
            }
            nw_domain::gif_export::COMMAND => {
                drop(guard);
                let gif = self.export_timeline_gif(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&gif)?).bounded());
            }
            nw_domain::scopes::COMMAND => {
                drop(guard);
                let frame = self.timeline_scope(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&frame)?).bounded());
            }
            nw_domain::scopes::STATISTICS_COMMAND => {
                drop(guard);
                let result = self.timeline_signal_statistics(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&result)?).bounded());
            }
            nw_domain::preview::PROGRAM_SEGMENT_COMMAND => {
                drop(guard);
                let project = request.project.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "VALIDATION_ERROR",
                        "Program preview requires a project context",
                    )
                })?;
                let segment = self.prepare_browser_program_segment(
                    &context,
                    &project.id,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&segment)?).bounded());
            }
            nw_domain::preview::PROGRAM_PLAYBACK_COMMAND => {
                let project = request.project.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "VALIDATION_ERROR",
                        "Program playback requires a project context",
                    )
                })?;
                value(&self.browser_playback_manifest(
                    &context,
                    &project.id,
                    commands::parse(params)?,
                )?)?
            }
            nw_domain::projects::source_availability::COMMAND => {
                drop(guard);
                let report = self.scan_project_source_availability(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            nw_domain::projects::source_timecode::COMMAND => value(
                &self.project_source_timecode(&context, &request, commands::parse(params)?)?,
            )?,
            nw_domain::projects::reverse_match::COMMAND => {
                drop(guard);
                let found = self.project_reverse_match(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&found)?).bounded());
            }
            nw_domain::projects::through_edits::COMMAND => {
                drop(guard);
                return self.project_through_edits(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                );
            }
            nw_domain::projects::marker_csv::COMMAND => {
                let export =
                    self.export_project_markers(&context, &request, commands::parse(params)?)?;
                return Ok(Response::success(&request.request_id, value(&export)?).bounded());
            }
            "markers.wave_projection" => {
                drop(guard);
                return self.wave_marker_projection(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                );
            }
            nw_domain::viewport::OPEN
            | nw_domain::viewport::INSPECT
            | nw_domain::viewport::ATTACH
            | nw_domain::viewport::DETACH
            | nw_domain::viewport::PAGE
            | nw_domain::viewport::TRACK_HEIGHTS => {
                let _mutation = self.mutation.lock().map_err(|_| lock_error())?;
                return self.viewport_command(&context, &request, params, &cancellation);
            }
            nw_domain::projects::asset_presets::LIST => {
                let _: Empty = commands::parse(params)?;
                value(&self.read_asset_presets(&context)?)?
            }
            nw_domain::projects::asset_presets::SAVE
            | nw_domain::projects::asset_presets::RENAME
            | nw_domain::projects::asset_presets::REMOVE => {
                return self.change_asset_preset(&context, &request, params);
            }
            nw_domain::shortcuts::INSPECT | nw_domain::shortcuts::UPDATE => {
                use nw_domain::{projects::Revision, shortcuts};
                let key = named("shortcut-map", &context.principal)?;
                let (revision, current): (Revision, shortcuts::Keymap) = self
                    .store
                    .get(&key)?
                    .unwrap_or((Revision(0), shortcuts::Keymap::default()));
                if request.command.id == shortcuts::INSPECT {
                    let _: Empty = commands::parse(params)?;
                    value(&shortcuts::View::new(revision, current))?
                } else {
                    let input: shortcuts::Update = commands::parse(params)?;
                    if input.expected_revision != revision {
                        return Err(DomainError::new(
                            "STALE_REVISION",
                            "Shortcut settings changed; reload before saving",
                        ));
                    }
                    input.keymap.validate()?;
                    let next = if input.keymap == current {
                        revision
                    } else {
                        revision.next()?
                    };
                    let result = shortcuts::View::new(next, input.keymap);
                    return self.store.commit_with_clock(
                        &context.principal,
                        &request,
                        || self.clock.now(),
                        value(&result)?,
                        &[(key, value(&(next, &result.keymap))?)],
                    );
                }
            }
            nw_domain::events::LIST => value(&self.list_presentation_events(
                &context,
                commands::parse(params)?,
                policy.as_ref(),
            )?)?,
            nw_domain::events::CLEAR => {
                let _mutation = self.mutation.lock().map_err(|_| lock_error())?;
                let current = self.policy(&context)?;
                if current
                    .as_ref()
                    .is_some_and(|policy| !policy.allows_command(nw_domain::events::CLEAR))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "The current profile does not admit clearing events",
                    ));
                }
                value(&self.clear_presentation_events(
                    &context,
                    commands::parse(params)?,
                    current.as_ref(),
                )?)?
            }
            "projects.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Projects,
                &cancellation,
            )?,
            nw_domain::projects::package_plan::COMMAND => value(&self.project_package_preview(
                &context,
                &request,
                commands::parse(params)?,
                &cancellation,
            )?)?,
            nw_domain::projects::captions::EXPORT => {
                value(&self.project_captions(&context, &request, commands::parse(params)?)?)?
            }
            nw_domain::projects::notes::GET => {
                value(&self.project_note(&context, &request, commands::parse(params)?)?)?
            }
            nw_domain::projects::asset_log::INSPECT => {
                value(&self.project_asset_log(&context, &request, commands::parse(params)?)?)?
            }
            nw_domain::projects::clipboard::COPY => {
                let project = request.project.as_ref().ok_or_else(|| {
                    nw_domain::projects::invalid("Clipboard query requires a project")
                })?;
                let read = self.read_project(&context, &project.id, ObjectAction::Read)?;
                value(&nw_domain::projects::edit::capture_clipboard(
                    &read,
                    commands::parse(params)?,
                )?)?
            }
            nw_domain::projects::relink::REVIEW => value(&self.project_relink_review(
                &context,
                &request,
                commands::parse(params)?,
                &cancellation,
            )?)?,
            "projects.create"
            | "projects.inspect"
            | nw_domain::projects::asset_query::COMMAND
            | "sequences.create"
            | "bins.add"
            | nw_domain::projects::BIN_UPDATE
            | "sequences.inspect"
            | "clips.place"
            | "clips.place_patched"
            | nw_domain::projects::import_place::COMMAND
            | "clips.move"
            | nw_domain::projects::clipboard::DUPLICATE
            | "clips.link"
            | "clips.unlink"
            | "clips.split"
            | "clips.join_through_edit"
            | "clips.trim"
            | "clips.slip"
            | "clips.roll"
            | "clips.slide"
            | "clips.set_locked"
            | "clips.remove"
            | "tracks.set_enabled"
            | "tracks.set_locked"
            | "markers.place"
            | nw_domain::projects::MARKER_UPDATE
            | "markers.remove"
            | nw_domain::projects::notes::UPDATE
            | nw_domain::projects::asset_log::UPDATE
            | nw_domain::projects::asset_labels::UPDATE
            | nw_domain::projects::source_timecode::UPDATE
            | nw_domain::projects::relink::APPLY
            | nw_domain::projects::captions::UPDATE
            | nw_domain::projects::captions::SPLIT
            | nw_domain::projects::captions::RETIME
            | nw_domain::projects::captions::MERGE
            | nw_domain::projects::captions::REMOVE
            | nw_domain::projects::captions::ADD
            | nw_domain::projects::captions::MOVE
            | nw_domain::scene_analysis::APPLY_COMMAND
            | nw_domain::scene_analysis::PLACE_COMMAND
            | "timeline.remove_gap"
            | "mixer.set_track_gain"
            | "effects.add"
            | "effects.update"
            | "effects.remove"
            | nw_domain::projects::transitions::ADD
            | nw_domain::projects::transitions::REMOVE
            | "interchange.edl.import"
            | "interchange.otio.import"
            | "interchange.fcp7.import"
            | "interchange.fcpxml.import"
            | "interchange.aaf.import"
            | "interchange.omf.import"
            | "history.undo"
            | "history.redo" => {
                drop(guard);
                return self.project_command(&context, &request, &cancellation);
            }
            "assets.register_folder" | "assets.folder_inspect" => {
                drop(guard);
                return self.folder_command(&context, &request, &cancellation);
            }
            command if command.starts_with("maintenance.") => {
                return self.maintenance_command(&context, &request, &cancellation);
            }
            "artifacts.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Artifacts,
                &cancellation,
            )?,
            "artifacts.manifest" => {
                let input: nw_domain::artifacts::ManifestInput = commands::parse(params)?;
                value(&self.artifact_manifest(&context, &input.artifact_id, &cancellation)?)?
            }
            "artifacts.read_chunk" => {
                let input: nw_domain::artifacts::ChunkInput = commands::parse(params)?;
                value(&self.artifact_chunk(context.clone(), input, cancellation.clone())?)?
            }
            "logs.status" => {
                let _: Empty = commands::parse(params)?;
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Protected log status requires local-owner authority",
                    ));
                }
                value(&nw_platform::logging::status())?
            }
            "commands.list" | "commands.schema" => {
                return self.project_discovery(&context, &request, policy.as_ref(), &cancellation);
            }
            "streams.clean.resolve" => {
                return Ok(super::CommandService.dispatch(super::Principal::LocalUser, request));
            }
            "access.replay_scope.create" => {
                let _: Empty = commands::parse(params)?;
                json!({"replay_scope":self.store.issue_scope_with_clock(&context.principal, || self.clock.now())?,"expires_in_seconds":604800})
            }
            "access.credentials.issue" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Credential issuance requires native owner authority",
                    ));
                }
                let input: CredentialInput = commands::parse(params)?;
                let (bearer, identity) = self.credential_for_origin_bound(
                    &input.profile,
                    input.port.map(|port| format!("http://127.0.0.1:{port}")),
                    input.expected_principal.as_deref(),
                )?;
                json!({"bearer":bearer,"profile":input.profile,"principal":identity.principal,"expires_in_seconds":28800})
            }
            "access.tokens.issue" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Token issuance requires native owner authority",
                    ));
                }
                let input: nw_domain::access::TokenIssueInput = commands::parse(params)?;
                if input.port == 0 {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Select an explicit nonzero listener port",
                    ));
                }
                let bearer = self.credential_for_origin(
                    &input.for_access_profile,
                    Some(format!("http://127.0.0.1:{}", input.port)),
                )?;
                let token_id = hex::encode(Sha256::digest(bearer.as_bytes()));
                let credential: Credential = self
                    .store
                    .get(&format!("credential/{token_id}"))?
                    .ok_or_else(|| {
                        DomainError::new("STORAGE_ERROR", "Issued credential was not retained")
                    })?;
                json!({"token_id":token_id,"principal":credential.context.principal,"expires_at":credential.expires.to_string(),"bearer":bearer})
            }
            "access.tokens.revoke" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Token revocation requires native owner authority",
                    ));
                }
                let input: nw_domain::access::TokenRevokeInput = commands::parse(params)?;
                if input.token_id.len() != 64
                    || !input
                        .token_id
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Token ID must be the lowercase SHA-256 identifier",
                    ));
                }
                let _credential_guard = self.credentials.lock().map_err(|_| lock_error())?;
                let key = format!("credential/{}", input.token_id);
                let mut credential: Credential = self
                    .store
                    .get(&key)?
                    .ok_or_else(DomainError::object_not_found)?;
                credential.revoked = true;
                return self.store.commit_with_clock(
                    &context.principal,
                    &request,
                    || self.clock.now(),
                    json!({"token_id":input.token_id,"revoked":true}),
                    &[(key, value(&credential)?)],
                );
            }
            "access.profiles.inspect" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Policy inspection requires owner authority",
                    ));
                }
                let input: nw_domain::access::ProfileNameInput = commands::parse(params)?;
                value(
                    &self
                        .store
                        .get::<AccessProfile>(&named("profile", &input.name)?)?
                        .ok_or_else(DomainError::object_not_found)?,
                )?
            }
            "access.profiles.list" => {
                let _: Empty = commands::parse(params)?;
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Policy inspection requires owner authority",
                    ));
                }
                value(&self.store.list::<AccessProfile>("profile/", 128)?)?
            }
            "access.profiles.put" | "access.profiles.create" | "access.profiles.update" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Only the native owner can change access profiles",
                    ));
                }
                let input: ProfileInput = if request.command.id == "access.profiles.create" {
                    let create: nw_domain::access::ProfileCreateInput = commands::parse(params)?;
                    ProfileInput {
                        name: create.name,
                        expected_revision: None,
                        enabled: true,
                        client_sessions: false,
                        mode: ProfileMode::Operate,
                        owned_object_access: true,
                        allowed_command_ids: nw_domain::access::ordinary_commands(),
                        object_grants: Vec::new(),
                        read_roots: create.read_roots,
                        write_roots: create.write_roots,
                    }
                } else {
                    commands::parse(params)?
                };
                if request.command.id == "access.profiles.update"
                    && input.expected_revision.is_none()
                {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Policy update requires an exact expected revision",
                    ));
                }
                let key = named("profile", &input.name)?;
                if input.name == "agent" {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "The default discovery profile is immutable; create a named operating profile",
                    ));
                }
                input.validate()?;
                for grant in &input.object_grants {
                    let prefix = match grant.kind {
                        ObjectKind::Project => "project",
                        ObjectKind::Plan => "plan",
                        ObjectKind::Job => "job",
                    };
                    let present = self
                        .store
                        .get::<Value>(&named(prefix, &grant.id)?)?
                        .is_some();
                    let composed_prefix = match grant.kind {
                        ObjectKind::Project => None,
                        ObjectKind::Plan => Some("batch-plan"),
                        ObjectKind::Job => Some("batch"),
                    };
                    let composed = if let Some(prefix) = composed_prefix {
                        self.store
                            .get::<Value>(&named(prefix, &grant.id)?)?
                            .is_some()
                    } else {
                        false
                    };
                    if !present && !composed {
                        return Err(DomainError::object_not_found());
                    }
                }
                let old: Option<AccessProfile> = self.store.get(&key)?;
                if request.command.id == "access.profiles.create" && old.is_some() {
                    return Err(DomainError::new(
                        "OBJECT_CONFLICT",
                        "An access profile with that name already exists; inspect and update its exact revision",
                    ));
                }
                if old.as_ref().map(|profile| profile.revision) != input.expected_revision {
                    return Err(DomainError::new(
                        "STALE_REVISION",
                        "Profile revision changed or create/update intent is incorrect",
                    ));
                }
                let roots = |paths: Vec<String>| -> Result<Vec<String>> {
                    paths
                        .into_iter()
                        .map(|path| {
                            let path = std::fs::canonicalize(path).map_err(files::io_error)?;
                            if !path.is_dir() {
                                return Err(DomainError::new(
                                    "PATH_DENIED",
                                    "Grant roots must be existing directories",
                                ));
                            }
                            files::path_text(&path)
                        })
                        .collect()
                };
                let profile = AccessProfile {
                    schema_version: 2,
                    id: input.name.clone(),
                    name: input.name,
                    principal: old
                        .as_ref()
                        .map(|profile| profile.principal.clone())
                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
                    revision: old.as_ref().map_or(Ok(1), |profile| {
                        profile.revision.checked_add(1).ok_or_else(|| {
                            DomainError::new(
                                "RESOURCE_LIMIT",
                                "Access-policy revision range exhausted",
                            )
                        })
                    })?,
                    enabled: input.enabled,
                    client_sessions: input.client_sessions,
                    mode: input.mode,
                    owned_object_access: input.owned_object_access,
                    allowed_command_ids: input.allowed_command_ids,
                    object_grants: input.object_grants,
                    read_roots: roots(input.read_roots)?,
                    write_roots: roots(input.write_roots)?,
                };
                let response = self.store.commit_with_clock(
                    &context.principal,
                    &request,
                    || self.clock.now(),
                    value(&profile)?,
                    &[(key, value(&profile)?)],
                )?;
                if let Err(error) = self.cancel_revoked() {
                    tracing::error!(code=%error.code,"Accepted policy change retained; active authority checks will fail closed");
                }
                return Ok(response);
            }
            "capabilities.inspect" | "capabilities.refresh" | "capabilities.clear" => self
                .component_capabilities(
                    &request.command.id,
                    params,
                    policy.is_none(),
                    cancellation.clone(),
                )?,
            "config.import.ffmwiz" => {
                value(&nw_domain::config_import::import(commands::parse(params)?)?)?
            }
            "media.preview_frame" => {
                drop(guard);
                let frame =
                    self.source_preview(&context, commands::parse(params)?, cancellation.clone())?;
                return Ok(Response::success(&request.request_id, value(&frame)?).bounded());
            }
            nw_domain::preview::OBSERVE_COMMAND => {
                drop(guard);
                let media = self.observe_media(&context, commands::parse(params)?, cancellation)?;
                return Ok(Response::success(&request.request_id, value(&media)?).bounded());
            }
            "previews.source_segment" => {
                drop(guard);
                let segment = self.prepare_browser_source_segment(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&segment)?).bounded());
            }
            "media.analyze.volume" => {
                drop(guard);
                let volume =
                    self.source_volume(&context, commands::parse(params)?, cancellation.clone())?;
                return Ok(Response::success(&request.request_id, value(&volume)?).bounded());
            }
            "media.analyze.loudness" => {
                drop(guard);
                let measurement =
                    self.source_loudness(&context, commands::parse(params)?, cancellation.clone())?;
                return Ok(Response::success(&request.request_id, value(&measurement)?).bounded());
            }
            "media.analyze.reference" => {
                drop(guard);
                let comparison = self.compare_source_video(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&comparison)?).bounded());
            }
            "media.analyze.stream" => {
                drop(guard);
                let report = self.observe_source_stream(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            nw_domain::cover_extract::COMMAND => {
                drop(guard);
                let cover =
                    self.extract_source_cover(&context, commands::parse(params)?, cancellation)?;
                return Ok(Response::success(&request.request_id, value(&cover)?).bounded());
            }
            nw_domain::scene_analysis::COMMAND => {
                drop(guard);
                let report = self.source_scene_candidates(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            nw_domain::video_signaling::estimate::COMMAND => {
                drop(guard);
                let report =
                    self.source_range_estimate(&context, commands::parse(params)?, cancellation)?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            "media.analyze.audio_tracks" => {
                drop(guard);
                let report = self.compare_source_audio(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            "media.probe" => {
                let input: PathInput = commands::parse(params)?;
                let deadline = input
                    .probe_timeout
                    .unwrap_or(nw_domain::execution::CleanupLimits::default().probe);
                self.admit_probe_timeout(&context, deadline)?;
                let path = self.path(&context, Path::new(&input.path), false)?;
                value(&runtime.block_on(self.engine()?.probe_with_policy(
                    &path,
                    deadline,
                    cancellation.clone(),
                ))?)?
            }
            "assets.register" => {
                let input: nw_domain::ingest::RegisterInput = commands::parse(params)?;
                let probe_timeout = input
                    .probe_timeout
                    .unwrap_or(nw_domain::execution::CleanupLimits::default().probe);
                self.admit_probe_timeout(&context, probe_timeout)?;
                let upload_id = input.upload_id.clone();
                let (path, display_name) = match (input.path, input.upload_id) {
                    (Some(path), None) => {
                        (self.path(&context, Path::new(&path), false)?, String::new())
                    }
                    (None, Some(id)) => self.resolve_upload(&context, &id)?,
                    _ => {
                        return Err(DomainError::new(
                            "VALIDATION_ERROR",
                            "Select exactly one native path or verified upload_id",
                        ));
                    }
                };
                let engine = self.engine()?;
                let selected_path = path.clone();
                drop(guard);
                #[cfg(test)]
                self.preflight_started();
                let prepared = (|| -> Result<_> {
                    let stamp = files::SourceStamp::capture_resolved(&path).map_err(|_| {
                        DomainError::new(
                            "SOURCE_CHANGED",
                            "Admitted source changed before preflight",
                        )
                    })?;
                    let result = runtime.block_on(engine.register_with_policy(
                        path,
                        context.principal.clone(),
                        probe_timeout,
                        cancellation.clone(),
                    ));
                    stamp.revalidate()?;
                    let asset = result?;
                    Ok((asset, stamp))
                })();
                let accept_guard = self.mutation.lock().map_err(|_| lock_error())?;
                if let Some(replay) =
                    self.refresh_acceptance(&context, &request, &cancellation, &accept_guard)?
                {
                    return Ok(replay);
                }
                self.admit_probe_timeout(&context, probe_timeout)?;
                self.root_authority(&context, &selected_path, false)?;
                if self.path(&context, &selected_path, false)? != selected_path {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Preflight source now resolves to a different native path",
                    ));
                }
                if let Some(id) = upload_id {
                    let (current, _) = self.resolve_upload(&context, &id)?;
                    if current != selected_path {
                        return Err(DomainError::new(
                            "SOURCE_CHANGED",
                            "Managed input changed during preflight",
                        ));
                    }
                }
                let (mut asset, stamp) = prepared?;
                stamp.revalidate()?;
                asset.display_name = display_name;
                if self.path(&context, Path::new(&asset.identity.path), false)?
                    != Path::new(&asset.identity.path)
                {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Registered source now resolves to a different native path",
                    ));
                }
                return self.store.commit_with_clock(
                    &context.principal,
                    &request,
                    || self.clock.now(),
                    value(&asset)?,
                    &[
                        (named("asset", &asset.id)?, value(&asset)?),
                        (
                            format!(
                                "managed-read/{}/{}",
                                hex::encode(Sha256::digest(asset.identity.path.as_bytes())),
                                context.principal
                            ),
                            json!(true),
                        ),
                    ],
                );
            }
            "assets.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Assets,
                &cancellation,
            )?,
            "interchange.ale.export" => {
                let input: nw_domain::interchange::ale::Input = commands::parse(params)?;
                input.validate()?;
                let mut assets = Vec::with_capacity(input.asset_ids.len());
                for id in &input.asset_ids {
                    if cancellation.is_cancelled() {
                        return Err(DomainError::new("CANCELLED", "ALE export was cancelled"));
                    }
                    let asset: Asset = self
                        .store
                        .get(&named("asset", id)?)?
                        .ok_or_else(DomainError::object_not_found)?;
                    self.object(&context, &asset.id, &asset.creator)?;
                    self.path(&context, Path::new(&asset.identity.path), false)?;
                    assets.push(asset);
                }
                value(&nw_domain::interchange::ale::export(&input, &assets)?)?
            }
            nw_domain::reports::registered_inventory::COMMAND => {
                self.registered_inventory(&context, commands::parse(params)?, &cancellation)?
            }
            "assets.inspect" | "chapters.inspect" | "chapters.export" => {
                let (id, include_global_metadata, keep_ranges) =
                    if request.command.id == "chapters.export" {
                        let input: nw_domain::chapters::ExportInput = commands::parse(params)?;
                        (
                            input.asset_id,
                            input.include_global_metadata,
                            input.keep_ranges,
                        )
                    } else {
                        let input: IdInput = commands::parse(params)?;
                        (input.id, false, None)
                    };
                let asset: Asset = self
                    .store
                    .get(&named("asset", &id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &asset.id, &asset.creator)?;
                self.path(&context, Path::new(&asset.identity.path), false)?;
                match request.command.id.as_str() {
                    "chapters.inspect" => value(&nw_domain::chapters::inspect(&asset)?)?,
                    "chapters.export" => value(&nw_domain::chapters::export_with_ranges(
                        &asset,
                        include_global_metadata,
                        keep_ranges.as_deref(),
                    )?)?,
                    _ => value(&asset)?,
                }
            }
            "chapters.wave_cues" => {
                let input: IdInput = commands::parse(params)?;
                let key = named("asset", &input.id)?;
                let (asset, record_hash) = self
                    .store
                    .registered_asset_record(&key)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &asset.id, &asset.creator)?;
                let path = self.path(&context, Path::new(&asset.identity.path), false)?;
                if path != Path::new(&asset.identity.path) {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Registered WAVE path changed",
                    ));
                }
                drop(guard);
                let stamp = files::SourceStamp::capture_resolved(&path)?;
                let cues = nw_engine::inspect_wave_cues(&asset, &stamp, &cancellation)?;
                let _guard = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Wave cue delivery was cancelled",
                    ));
                }
                if self
                    .policy(&context)?
                    .as_ref()
                    .is_some_and(|profile| !profile.allows_command(&request.command.id))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Wave cue command grant changed",
                    ));
                }
                self.object(&context, &asset.id, &asset.creator)?;
                if self.path(&context, &path, false)? != path
                    || self.store.project_fact_hash(&key)? != record_hash
                {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Registered WAVE authority changed",
                    ));
                }
                stamp.revalidate()?;
                return Ok(Response::success(&request.request_id, cues).bounded());
            }
            "assets.output_suggest" => {
                let input: IdInput = commands::parse(params)?;
                let asset: Asset = self
                    .store
                    .get(&named("asset", &input.id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &asset.id, &asset.creator)?;
                let parent = if let Some(policy) = &policy {
                    policy
                        .write_roots
                        .first()
                        .map(PathBuf::from)
                        .ok_or_else(|| {
                            DomainError::new(
                                "PATH_DENIED",
                                "Select an output grant before planning",
                            )
                        })?
                } else {
                    Path::new(&asset.identity.path)
                        .parent()
                        .ok_or_else(|| {
                            DomainError::new("PATH_DENIED", "Source parent unavailable")
                        })?
                        .to_owned()
                };
                let label = if asset.display_name.is_empty() {
                    &asset.identity.path
                } else {
                    &asset.display_name
                };
                let stem = Path::new(label)
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or("media")
                    .chars()
                    .filter(|ch| ch.is_alphanumeric() || *ch == '-' || *ch == '_')
                    .take(80)
                    .collect::<String>();
                let extension = Path::new(&asset.identity.path)
                    .extension()
                    .and_then(|value| value.to_str())
                    .filter(|value| {
                        value.len() <= 12 && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
                    })
                    .unwrap_or("mkv");
                let output = self.path(
                    &context,
                    &parent.join(format!(
                        "{stem}-clean-{}.{extension}",
                        Uuid::new_v4().simple()
                    )),
                    true,
                )?;
                json!({"output":files::path_text(&output)?})
            }
            "streams.clean.report" => {
                let input: nw_domain::reports::ReportInput = commands::parse(params)?;
                input.validate()?;
                let mut report = nw_domain::reports::ReportBuilder::default();
                for id in &input.asset_ids {
                    if cancellation.is_cancelled() {
                        return Err(DomainError::new("CANCELLED", "Selection report cancelled"));
                    }
                    let asset: Asset = self
                        .store
                        .get(&named("asset", id)?)?
                        .ok_or_else(DomainError::object_not_found)?;
                    self.object(&context, &asset.id, &asset.creator)?;
                    self.path(&context, Path::new(&asset.identity.path), false)?;
                    let label = if asset.display_name.is_empty() {
                        Path::new(&asset.identity.path)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("media")
                    } else {
                        &asset.display_name
                    };
                    report.add(&asset.id, label, &asset.probe.streams, &input.intent)?;
                }
                let current = self.policy(&context)?;
                if current.as_ref().map(|profile| profile.revision)
                    != policy.as_ref().map(|profile| profile.revision)
                {
                    return Err(DomainError::new(
                        "STALE_REVISION",
                        "Access policy changed while building the selection report",
                    ));
                }
                if current
                    .as_ref()
                    .is_some_and(|profile| !profile.allows_command("streams.clean.report"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Selection report command access was revoked",
                    ));
                }
                value(&report.finish()?)?
            }
            "audio.edit" => {
                let input: nw_domain::audio_edit::EditInput = commands::parse(params)?;
                let bound: Asset = self
                    .store
                    .get(&named("asset", &input.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &bound.id, &bound.creator)?;
                self.path(&context, Path::new(&bound.identity.path), false)?;
                self.path(&context, Path::new(&input.output), true)?;
                let _permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Sample edit review capacity is full")
                    })?;
                drop(guard);
                let (stamp, edit) = runtime.block_on(self.engine()?.inspect_audio_edit(
                    &bound,
                    Path::new(&input.output),
                    input.stream_index,
                    input.pieces,
                    cancellation.clone(),
                ))?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Sample edit review was cancelled",
                    ));
                }
                if self
                    .policy(&context)?
                    .is_some_and(|profile| !profile.allows_command("audio.edit"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Sample edit review access changed during inspection",
                    ));
                }
                stamp.revalidate()?;
                let plan = self.prepare_native_copy(
                    &context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, current, output| {
                        if current.identity != bound.identity
                            || current.source_object != bound.source_object
                        {
                            return Err(DomainError::new(
                                "SOURCE_CHANGED",
                                "Original audio asset changed during sample inspection",
                            ));
                        }
                        engine.audio_edit_plan_at(
                            current,
                            output,
                            edit,
                            &context.principal,
                            self.clock.now()?,
                        )
                    },
                )?;
                stamp.revalidate()?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "audio.normalize" => {
                let input: nw_domain::audio_normalization::NormalizeInput =
                    commands::parse(params)?;
                nw_domain::audio_normalization::validate_requests(&input.tracks)?;
                let bound: Asset = self
                    .store
                    .get(&named("asset", &input.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &bound.id, &bound.creator)?;
                self.path(&context, Path::new(&bound.identity.path), false)?;
                self.path(&context, Path::new(&input.output), true)?;
                let _permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Loudness review capacity is full")
                    })?;
                drop(guard);
                let (tracks, inspected) =
                    runtime.block_on(self.engine()?.inspect_normalization(
                        &bound,
                        &input.tracks,
                        cancellation.clone(),
                    ))?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Loudness review was cancelled",
                    ));
                }
                if self
                    .policy(&context)?
                    .is_some_and(|profile| !profile.allows_command("audio.normalize"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Loudness review access changed during measurement",
                    ));
                }
                inspected.revalidate()?;
                let plan = self.prepare_native_copy(
                    &context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, current, output| {
                        if current.identity != bound.identity
                            || current.source_object != bound.source_object
                        {
                            return Err(DomainError::new(
                                "SOURCE_CHANGED",
                                "Original normalized audio source changed during measurement",
                            ));
                        }
                        engine.normalization_plan_at(
                            current,
                            output,
                            tracks,
                            &context.principal,
                            self.clock.now()?,
                        )
                    },
                )?;
                inspected.revalidate()?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "media.retime" => {
                let input: nw_domain::video_retime::RetimeInput = commands::parse(params)?;
                let plan = self.prepare_picture_retime(
                    &context,
                    input,
                    "media.retime",
                    &cancellation,
                    &runtime,
                )?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "media.join" => {
                let input: nw_domain::media_join::JoinInput = commands::parse(params)?;
                input.validate()?;
                let output =
                    files::path_text(&self.path(&context, Path::new(&input.output), true)?)?;
                let inputs = self.registered_join_inputs(&context, &input.inputs_in_order)?;
                let _permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Join review capacity is full")
                    })?;
                drop(guard);
                let (primary, join, stamps) =
                    runtime.block_on(self.engine()?.inspect_media_join(
                        inputs,
                        &output,
                        input.audio,
                        input.metadata,
                        cancellation.clone(),
                    ))?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new("CANCELLED", "Join review was cancelled"));
                }
                if self
                    .policy(&context)?
                    .is_some_and(|profile| !profile.allows_command("media.join"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Join command access changed during inspection",
                    ));
                }
                let current = self.registered_join_inputs(&context, &input.inputs_in_order)?;
                for ((reviewed, _), fresh) in join.all(&primary).zip(&current) {
                    if reviewed.identity != fresh.identity
                        || reviewed.source_object != fresh.source_object
                    {
                        return Err(DomainError::new(
                            "SOURCE_CHANGED",
                            "A registered join input changed during inspection",
                        ));
                    }
                }
                for stamp in &stamps {
                    stamp.revalidate()?;
                }
                let plan = self.prepare_native_copy(
                    &context,
                    &primary.id,
                    &output,
                    Default::default(),
                    |engine, first, path| {
                        engine.media_join_plan_at(
                            first,
                            path,
                            join,
                            &context.principal,
                            self.clock.now()?,
                        )
                    },
                )?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "media.split_plan" => value(&self.prepare_packet_split(
                &context,
                commands::parse(params)?,
                &cancellation,
                &runtime,
            )?)?,
            "media.cut" => {
                let input: nw_domain::packet_cut::CutInput = commands::parse(params)?;
                if let Some(retime) = input.picture_retime()? {
                    drop(guard);
                    let plan = self.prepare_picture_retime(
                        &context,
                        retime,
                        "media.cut",
                        &cancellation,
                        &runtime,
                    )?;
                    let response = Response::success(
                        &request.request_id,
                        value(&self.plan_review(&context, &plan)?)?,
                    )
                    .bounded();
                    if response.ok {
                        self.store.put(&named("plan", &plan.id)?, &plan)?;
                    }
                    return Ok(response);
                }
                let bound: Asset = self
                    .store
                    .get(&named("asset", &input.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &bound.id, &bound.creator)?;
                self.path(&context, Path::new(&bound.identity.path), false)?;
                self.path(&context, Path::new(&input.output), true)?;
                let permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Packet cut inspection capacity is full")
                    })?;
                drop(guard);
                let inspected = runtime.block_on(self.engine()?.inspect_packet_cut(
                    &bound,
                    input.range,
                    cancellation.clone(),
                ))?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Packet cut review was cancelled",
                    ));
                }
                if self
                    .policy(&context)?
                    .is_some_and(|policy| !policy.allows_command("media.cut"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Packet cut access changed during inspection",
                    ));
                }
                inspected.revalidate()?;
                let plan = self.prepare_native_copy(
                    &context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, current, output| {
                        if current.identity != bound.identity
                            || current.source_object != bound.source_object
                        {
                            return Err(DomainError::new(
                                "SOURCE_CHANGED",
                                "Registered cut source changed during inspection",
                            ));
                        }
                        engine.packet_cut_plan_at(
                            current,
                            output,
                            input.range,
                            &context.principal,
                            self.clock.now()?,
                        )
                    },
                )?;
                inspected.revalidate()?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                drop(permit);
                return Ok(response);
            }
            "jobs.plan" => {
                let input: nw_domain::config_import::PlanInput = commands::parse(params.clone())?;
                if let Some(mode) = input.job_document.configured_audio_mode() {
                    drop(guard);
                    return self.review_configured_audio(
                        &context,
                        &request.request_id,
                        input,
                        mode,
                        cancellation,
                    );
                }
                let retime = input.job_document.selects_picture_retime();
                let avc = input.job_document.selects_avc_encode();
                let plan = if retime || avc {
                    let asset: Asset = self
                        .store
                        .get(&named("asset", &input.asset_id)?)?
                        .ok_or_else(DomainError::object_not_found)?;
                    self.object(&context, &asset.id, &asset.creator)?;
                    let declared =
                        self.path(&context, input.job_document.imported_source()?, false)?;
                    if declared != Path::new(&asset.identity.path) {
                        return Err(DomainError::new(
                            "JOB_SOURCE_MISMATCH",
                            "The job must use its registered original input path",
                        )
                        .field("job_document.settings.input_path"));
                    }
                    if retime {
                        self.prepare_picture_retime(
                            &context,
                            input.job_document.picture_retime(&asset)?,
                            "jobs.plan",
                            &cancellation,
                            &runtime,
                        )?
                    } else {
                        self.batch_child_command(&context, "media.encode")?;
                        let encode = input.job_document.avc_encode(&asset)?;
                        self.prepare_copy_review(&context, "media.encode", value(&encode)?, now)?
                    }
                } else {
                    self.prepare_copy_review(&context, "jobs.plan", params, now)?
                };
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "media.encode" => {
                return self.review_encode(
                    &context,
                    &request.request_id,
                    commands::parse(params)?,
                    now,
                    &cancellation,
                );
            }
            "streams.clean"
            | "streams.add"
            | "streams.replace"
            | "streams.extract"
            | "subtitles.burn"
            | "chapters.remove"
            | "chapters.import"
            | "disposition.patch"
            | "metadata.patch"
            | nw_domain::video_signaling::COMMAND => {
                let plan = self.prepare_copy_review(&context, &request.command.id, params, now)?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if !response.ok {
                    return Ok(response);
                }
                self.store.put(&named("plan", &plan.id)?, &plan)?;
                return Ok(response);
            }
            "streams.clean.batch_plan" => {
                let input: nw_domain::batches::CleanBatchInput = commands::parse(params)?;
                let plan = self.prepare_batch(&context, input, now, &cancellation)?;
                value(&self.batch_review(&context, &plan)?)?
            }
            "media.encode_folder_plan" => value(&self.prepare_folder_encode(
                &context,
                commands::parse(params)?,
                now,
                &cancellation,
            )?)?,
            "streams.clean.folder_batch_plan" => value(&self.prepare_folder_batch(
                &context,
                commands::parse(params)?,
                now,
                &cancellation,
            )?)?,
            "streams.extract.batch_plan" => {
                let input: nw_domain::batches::ExtractBatchInput = commands::parse(params)?;
                let plan = self.prepare_extract_batch(&context, input, now, &cancellation)?;
                value(&self.batch_review(&context, &plan)?)?
            }
            "streams.extract.folder_batch_plan" => value(&self.prepare_folder_extraction(
                &context,
                commands::parse(params)?,
                now,
                &cancellation,
            )?)?,
            "batches.plan_inspect" => {
                let input: IdInput = commands::parse(params)?;
                let plan = self.read_batch_plan(&context, &input.id, ObjectAction::Read)?;
                value(&self.batch_review(&context, &plan)?)?
            }
            "batches.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Batches,
                &cancellation,
            )?,
            "batches.inspect" => {
                let input: IdInput = commands::parse(params)?;
                value(&self.inspect_batch(&context, &input.id)?)?
            }
            "batches.submit" => {
                let _preflight_permit =
                    self.batch_preflights
                        .clone()
                        .try_acquire_owned()
                        .map_err(|_| {
                            DomainError::new(
                                "RESOURCE_LIMIT",
                                "Batch preflight capacity reached; retry the same request",
                            )
                        })?;
                let input: nw_domain::batches::SubmitBatchInput = commands::parse(params)?;
                let plan = self.read_batch_plan(&context, &input.plan_id, ObjectAction::Submit)?;
                if plan.hash != input.plan_hash {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Batch hash differs from the reviewed submission",
                    ));
                }
                self.batch_child_command(&context, "jobs.submit")?;
                plan.admits_submission()?;
                drop(guard);
                #[cfg(test)]
                self.preflight_started();
                let prepared = self.prepare_batch_submission(&context, &plan, now, &cancellation);
                let accept_guard = self.mutation.lock().map_err(|_| lock_error())?;
                if let Some(replay) =
                    self.refresh_acceptance(&context, &request, &cancellation, &accept_guard)?
                {
                    return Ok(replay);
                }
                let current =
                    self.read_batch_plan(&context, &input.plan_id, ObjectAction::Submit)?;
                if current.hash != plan.hash {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Batch changed while preparing acceptance",
                    ));
                }
                let prepared = prepared?;
                self.revalidate_batch_submission(&context, &current, &prepared, self.clock.now()?)?;
                let admitted = current
                    .items
                    .iter()
                    .filter(|item| item.plan.is_some())
                    .count();
                if self
                    .pending
                    .load(Ordering::Acquire)
                    .saturating_add(admitted)
                    > 128
                {
                    return Err(DomainError::new(
                        "RESOURCE_LIMIT",
                        "Durable job queue cannot admit this whole batch",
                    ));
                }
                let policy = self.policy(&context)?;
                let batch = nw_domain::batches::Batch {
                    schema_version: 1,
                    id: Uuid::new_v4().to_string(),
                    creator: context.principal.clone(),
                    plan_id: current.id.clone(),
                    plan_hash: current.hash.clone(),
                    members: current
                        .items
                        .iter()
                        .map(|item| nw_domain::batches::BatchMember {
                            index: item.index,
                            job_id: item.plan.as_ref().map(|_| Uuid::new_v4().to_string()),
                        })
                        .collect(),
                    accepted_at: self.clock.now()?.to_string(),
                };
                let authorization = ExecutionAuthorization {
                    principal: context.principal.clone(),
                    profile: context.profile.clone(),
                    revision: policy.as_ref().map_or(0, |profile| profile.revision),
                };
                let response = self.store.accept_batch_with_clock(
                    &context.principal,
                    &request,
                    &current,
                    &batch,
                    &authorization,
                    || self.clock.now(),
                )?;
                // Retain the same acceptance guard through scheduling/reservation.
                for member in &batch.members {
                    if let Some(id) = &member.job_id
                        && let Err(error) = self.schedule(id.clone())
                    {
                        tracing::error!(code=%error.code,batch_id=%batch.id,"Batch acceptance is durable; restart resumes retained queued children");
                    }
                }
                return Ok(response);
            }
            "batches.cancel" => {
                let input: IdInput = commands::parse(params)?;
                self.batch_child_command(&context, "jobs.cancel")?;
                let (batch, _plan) = self.read_batch(&context, &input.id, ObjectAction::Control)?;
                let mut patches = Vec::new();
                let mut outcomes = Vec::new();
                for member in &batch.members {
                    let Some(id) = &member.job_id else { continue };
                    let job = self.store.inspect_job(id)?;
                    self.object_action(
                        &context,
                        ObjectKind::Job,
                        id,
                        &job.creator,
                        ObjectAction::Control,
                    )?;
                    let requested = matches!(
                        job.state,
                        JobState::Queued | JobState::Running | JobState::Verifying
                    );
                    if requested {
                        patches.push(nw_domain::batches::CancelMember {
                            job_id: id.clone(),
                            expected_state: job.state.clone(),
                        });
                    }
                    let reason = if job.state == JobState::Publishing {
                        "publication_committed"
                    } else if job.state.terminal() {
                        "already_terminal"
                    } else {
                        "request_accepted"
                    };
                    outcomes.push(json!({"index":member.index,"job_id":id,"state":if job.state == JobState::Queued { JobState::Cancelled } else { job.state },"cancel_requested":requested,"reason":reason}));
                }
                let response = self.store.cancel_batch_with_clock(
                    &context.principal,
                    &request,
                    &batch,
                    &patches,
                    json!({"batch_id":batch.id,"members":outcomes}),
                    || self.clock.now(),
                )?;
                for patch in &patches {
                    if let Some(token) = self
                        .cancellations
                        .lock()
                        .map_err(|_| lock_error())?
                        .get(&patch.job_id)
                    {
                        token.cancel();
                    }
                }
                return Ok(response);
            }
            "plans.inspect" => {
                let input: IdInput = commands::parse(params)?;
                let raw: Value = self
                    .store
                    .get(&named("plan", &input.id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object_action(
                    &context,
                    ObjectKind::Plan,
                    &input.id,
                    raw.get("creator")
                        .and_then(Value::as_str)
                        .or_else(|| {
                            (raw["payload_kind"] == "media_v2")
                                .then(|| raw["payload"]["principal"].as_str())
                                .flatten()
                        })
                        .unwrap_or_default(),
                    ObjectAction::Read,
                )?;
                if raw.get("envelope_version").is_some() || raw.get("payload_kind").is_some() {
                    let plan = nw_domain::media_execution::decode_reviewed_media_plan(
                        &serde_json::to_string(&raw)
                            .map_err(|error| DomainError::new("INVALID_PLAN", error.to_string()))?,
                    )?;
                    let (id, project, response) = match &plan {
                        nw_domain::media_execution::ReviewedMediaPlan::V1(plan) => (
                            &plan.id,
                            &plan.payload.capture.project_id,
                            value(plan.as_ref())?,
                        ),
                        nw_domain::media_execution::ReviewedMediaPlan::V2(plan) => (
                            &plan.id,
                            &plan.payload.capture.project_id,
                            value(plan.as_ref())?,
                        ),
                    };
                    if id != &input.id {
                        return Err(DomainError::new("INVALID_PLAN", "Media plan key differs"));
                    }
                    self.read_project(&context, project.as_str(), ObjectAction::Read)?;
                    return Ok(Response::success(&request.request_id, response).bounded());
                }
                let plan = self.read_plan(&context, &input.id, ObjectAction::Read)?;
                value(&self.plan_review(&context, &plan)?)?
            }
            "jobs.submit" => {
                if params.get("media_plan_json").is_some() {
                    return self.submit_media(context, request, cancellation, guard);
                }
                let input: SubmitInput = commands::parse(params)?;
                let plan = self.read_plan(&context, &input.plan_id, ObjectAction::Submit)?;
                self.guard_nvidia_submission(&context, &plan)?;
                self.admit_execution_limits(
                    &context,
                    &plan.execution_limits.clone().unwrap_or_default(),
                )?;
                if plan.hash != input.plan_hash
                    || plan.expires_at.parse::<u64>().unwrap_or(0) <= now
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Plan hash or expiry does not match the reviewed submission",
                    ));
                }
                self.plan_source_path(&context, &plan)?;
                self.path(&context, Path::new(&plan.output), true)?;
                files::revalidate_output(&plan.output)?;
                let output_parent = nw_engine::output_parent_stamp(&plan)?;
                drop(guard);
                #[cfg(test)]
                self.preflight_started();
                let prepared = (|| -> Result<_> {
                    let engine = self.engine()?;
                    engine.validate_plan(&plan)?;
                    self.revalidate_nvidia_binding(&plan, &cancellation)?;
                    let source =
                        files::SourceStamp::capture_resolved(Path::new(&plan.source.identity.path))
                            .map_err(|_| {
                                DomainError::new(
                                    "SOURCE_CHANGED",
                                    "Reviewed source changed before preflight",
                                )
                            })?;
                    source.require_object(plan.source.source_object.as_ref().ok_or_else(
                        || {
                            DomainError::new(
                                "INVALID_PLAN",
                                "Original source object identity is missing",
                            )
                        },
                    )?)?;
                    let ffmpeg = files::SourceStamp::capture_resolved(Path::new(&plan.ffmpeg.path))
                        .map_err(|_| {
                            DomainError::new(
                                "COMPONENT_CHANGED",
                                "Reviewed FFmpeg component changed before preflight",
                            )
                        })?;
                    let ffprobe =
                        files::SourceStamp::capture_resolved(Path::new(&plan.ffprobe.path))
                            .map_err(|_| {
                                DomainError::new(
                                    "COMPONENT_CHANGED",
                                    "Reviewed ffprobe component changed before preflight",
                                )
                            })?;
                    files::revalidate(&plan.source.identity, &cancellation)?;
                    let mut additions = Vec::new();
                    for dependency in plan.external_sources() {
                        let identity = &dependency.identity;
                        let object = dependency.source_object.as_ref().ok_or_else(|| {
                            DomainError::new(
                                "INVALID_PLAN",
                                "External source native identity is absent",
                            )
                        })?;
                        let stamp =
                            files::SourceStamp::capture_resolved(Path::new(&identity.path))?;
                        stamp.require_object(object)?;
                        files::revalidate(identity, &cancellation)?;
                        stamp.revalidate()?;
                        additions.push(stamp);
                    }
                    if let Some(burn) = &plan.subtitle_burn {
                        let font =
                            files::SourceStamp::capture_resolved(Path::new(&burn.font.path))?;
                        font.require_object(&burn.font_object)?;
                        additions.push(font);
                    }
                    for component in [&plan.ffmpeg, &plan.ffprobe]
                        .into_iter()
                        .chain(plan.subtitle_burn.iter().map(|burn| &burn.font))
                    {
                        files::revalidate(component, &cancellation).map_err(|error| {
                            if error.code == "SOURCE_CHANGED" {
                                DomainError::new(
                                    "COMPONENT_CHANGED",
                                    "Reviewed component bytes changed during preflight",
                                )
                            } else {
                                error
                            }
                        })?;
                    }
                    source.revalidate()?;
                    ffmpeg.revalidate()?;
                    ffprobe.revalidate()?;
                    output_parent.revalidate()?;
                    Ok((source, ffmpeg, ffprobe, output_parent, additions))
                })();
                let accept_guard = self.mutation.lock().map_err(|_| lock_error())?;
                if let Some(replay) =
                    self.refresh_acceptance(&context, &request, &cancellation, &accept_guard)?
                {
                    return Ok(replay);
                }
                let current = self.read_plan(&context, &input.plan_id, ObjectAction::Submit)?;
                self.guard_nvidia_submission(&context, &current)?;
                if current.hash != plan.hash
                    || nw_engine::plan_digest(&current)? != plan.hash
                    || plan.expires_at.parse::<u64>().unwrap_or(0) <= self.clock.now()?
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Reviewed plan changed or expired during preflight",
                    ));
                }
                self.plan_source_path(&context, &plan)?;
                self.path(&context, Path::new(&plan.output), true)?;
                files::revalidate_output(&plan.output)?;
                let policy = self.policy(&context)?;
                let (source, ffmpeg, ffprobe, output_parent, additions) = prepared?;
                output_parent.revalidate()?;
                source.revalidate()?;
                for source in additions {
                    source.revalidate()?;
                }
                for component in [ffmpeg, ffprobe] {
                    component.revalidate().map_err(|_| {
                        DomainError::new(
                            "COMPONENT_CHANGED",
                            "Reviewed component identity changed before acceptance",
                        )
                    })?;
                }
                if self.pending.load(Ordering::Acquire) >= 128 {
                    return Err(DomainError::new(
                        "RESOURCE_LIMIT",
                        "Durable job queue budget reached",
                    ));
                }
                let id = Uuid::new_v4().to_string();
                let job = Job {
                    native_nvidia_closure: None,
                    remux_progress: None,
                    progress: None,
                    file_times: None,
                    id: id.clone(),
                    creator: context.principal.clone(),
                    plan,
                    state: JobState::Queued,
                    prepared_argv: None,
                    prepared_stages: Vec::new(),
                    owned_staging: None,
                    artifact: None,
                    verification: None,
                    error: None,
                };
                let authorization = ExecutionAuthorization {
                    principal: context.principal.clone(),
                    profile: context.profile,
                    revision: policy.as_ref().map_or(0, |profile| profile.revision),
                };
                let response = self.store.commit_with_clock(
                    &context.principal,
                    &request,
                    || self.clock.now(),
                    json!({"job_id":id,"state":"queued"}),
                    &[
                        (named("job", &id)?, value(&job)?),
                        (named("job-auth", &id)?, value(&authorization)?),
                    ],
                )?;
                if let Err(error) = self.schedule(id) {
                    tracing::error!(code=%error.code,"Job acceptance is durable; restart the owner to resume the retained queued job");
                }
                return Ok(response);
            }
            "jobs.inspect" => {
                let input: IdInput = commands::parse(params)?;
                let job = self.store.inspect_execution(&input.id)?;
                self.object_action(
                    &context,
                    ObjectKind::Job,
                    job.id(),
                    job.creator(),
                    ObjectAction::Read,
                )?;
                match job {
                    nw_domain::media_execution::StoredJob::Legacy(job) => {
                        value(&self.job_view(&context, &job)?)?
                    }
                    nw_domain::media_execution::StoredJob::MediaV1(job) => {
                        self.media_job_view(&job)
                    }
                    nw_domain::media_execution::StoredJob::MediaV2(job) => {
                        self.mixed_job_view(&job)
                    }
                }
            }
            "jobs.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Jobs,
                &cancellation,
            )?,
            "jobs.cancel" => {
                let input: IdInput = commands::parse(params)?;
                let execution = self.store.inspect_execution(&input.id)?;
                self.object_action(
                    &context,
                    ObjectKind::Job,
                    execution.id(),
                    execution.creator(),
                    ObjectAction::Control,
                )?;
                let media_cancel = match execution {
                    nw_domain::media_execution::StoredJob::MediaV1(job) => {
                        Some(self.store.cancel_media_with_clock(
                            &context.principal,
                            &request,
                            &job.id,
                            || self.clock.now(),
                        )?)
                    }
                    nw_domain::media_execution::StoredJob::MediaV2(job) => {
                        Some(self.store.cancel_mixed_with_clock(
                            &context.principal,
                            &request,
                            &job.id,
                            || self.clock.now(),
                        )?)
                    }
                    nw_domain::media_execution::StoredJob::Legacy(_) => None,
                };
                if let Some(response) = media_cancel {
                    if let Some(token) = self
                        .cancellations
                        .lock()
                        .map_err(|_| lock_error())?
                        .get(&input.id)
                    {
                        token.cancel();
                    }
                    return Ok(response);
                }
                let mut job = self.store.inspect_job(&input.id)?;
                self.object_action(
                    &context,
                    ObjectKind::Job,
                    &job.id,
                    &job.creator,
                    ObjectAction::Control,
                )?;
                if job.state == JobState::Publishing {
                    return Err(DomainError::new(
                        "CANCELLATION_TOO_LATE",
                        "The durable publication fence has committed",
                    ));
                }
                if job.state == JobState::Queued {
                    job.state = JobState::Cancelled;
                }
                let response = self.store.commit_with_clock(&context.principal, &request, || self.clock.now(), json!({"job_id":job.id,"state":job.state,"cancel_requested":!job.state.terminal()}), &[(named("cancel", &job.id)?, json!(true)), (named("job", &job.id)?, value(&job)?)])?;
                if let Some(token) = self
                    .cancellations
                    .lock()
                    .map_err(|_| lock_error())?
                    .get(&job.id)
                {
                    token.cancel();
                }
                return Ok(response);
            }
            _ => {
                return Err(DomainError::new(
                    "UNKNOWN_COMMAND",
                    "Registered operation has no handler",
                ));
            }
        };
        Ok(Response::success(&request.request_id, result))
    }
    fn schedule(self: &Arc<Self>, id: String) -> Result<()> {
        let token = CancellationToken::new();
        let mut tokens = self.cancellations.lock().map_err(|_| lock_error())?;
        if tokens.contains_key(&id) {
            return Ok(());
        }
        tokens.insert(id.clone(), token);
        self.pending.fetch_add(1, Ordering::AcqRel);
        if self.dispatcher.try_send(id.clone()).is_err() {
            tokens.remove(&id);
            self.pending.fetch_sub(1, Ordering::AcqRel);
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Fixed job dispatcher is at capacity",
            ));
        }
        Ok(())
    }
    async fn run_legacy_scheduled(
        self: &Arc<Self>,
        id: String,
        token: CancellationToken,
        required_nvidia: bool,
    ) -> bool {
        let service = self.clone();
        let start = service.clone();
        let job_id = id.clone();
        let started = tokio::task::spawn_blocking(move || {
            let _guard = start.mutation.lock().map_err(|_| lock_error())?;
            let job = start.store.inspect_job(&job_id)?;
            if job.state.terminal() {
                return Ok(None);
            }
            start.store.execution_allowed(&job_id)?;
            start.validate_job_paths(&job)?;
            start
                .store
                .transition_job(&job_id, JobState::Queued, JobState::Running)
                .map(Some)
        })
        .await;
        let outcome = match started {
            Ok(Ok(Some(job))) => {
                let observer_service = service.clone();
                let observer_id = id.clone();
                let observer: Observer = Arc::new(move |event| {
                    let service = observer_service.clone();
                    let id = observer_id.clone();
                    Box::pin(async move {
                        tokio::task::spawn_blocking(move || service.execution_event(&id, event))
                            .await
                            .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))?
                    })
                });
                match service.engine() {
                    Ok(engine) => {
                        if required_nvidia {
                            #[cfg(all(windows, target_arch = "x86_64"))]
                            {
                                engine
                                    .execute_nvidia_observed(&job.plan, token, &id, observer)
                                    .await
                                    .map(|_| ())
                            }
                            #[cfg(not(all(windows, target_arch = "x86_64")))]
                            {
                                Err(nw_domain::avc_export::unavailable_gpu_route())
                            }
                        } else {
                            engine
                                .execute_observed(&job.plan, token, &id, observer)
                                .await
                                .map(|_| ())
                        }
                    }
                    Err(error) => Err(error),
                }
            }
            Ok(Ok(None)) => Ok(()),
            Ok(Err(error)) => Err(error),
            Err(error) => Err(DomainError::new("WORKER_FAILED", error.to_string())),
        };
        let uncertain = required_nvidia
            && outcome
                .as_ref()
                .is_err_and(scheduler::process_lifetime_uncertain);
        if uncertain {
            service.quarantine_execution();
        }
        let finish = service.clone();
        let finish_id = id.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _guard = finish.mutation.lock().map_err(|_| lock_error())?;
            let job = finish.store.inspect_job(&finish_id)?;
            if !job.state.terminal() {
                if job.state == JobState::Publishing {
                    if !uncertain {
                        finish.reconcile(&job)?;
                    }
                } else {
                    finish.store.update_job(&finish_id, |job| {
                        match outcome {
                            Ok(()) if required_nvidia => {
                                job.state = JobState::Failed;
                                job.error = Some(DomainError::new(
                                    "VERIFICATION_REQUIRED",
                                    "NVIDIA execution produced no verified artifact",
                                ));
                            }
                            Ok(()) => {
                                job.state = JobState::Skipped;
                                job.verification =
                                    Some("Explicit no-match policy produced no artifact".into());
                            }
                            Err(error) => {
                                job.state = if error.code == "CANCELLED" {
                                    JobState::Cancelled
                                } else {
                                    JobState::Failed
                                };
                                job.error = Some(error);
                            }
                        }
                        Ok(())
                    })?;
                }
            }
            finish
                .cancellations
                .lock()
                .map_err(|_| lock_error())?
                .remove(&finish_id);
            let _ = finish.events.send(finish_id);
            Ok::<_, DomainError>(())
        })
        .await;
        uncertain
    }
    fn cancel_revoked(&self) -> Result<()> {
        let tokens = self
            .cancellations
            .lock()
            .map_err(|_| lock_error())?
            .iter()
            .map(|(id, token)| (id.clone(), token.clone()))
            .collect::<Vec<_>>();
        for (id, token) in tokens {
            if self.store.execution_allowed(&id).is_err() {
                let job = self.store.inspect_execution(&id)?;
                let publishing = match &job {
                    nw_domain::media_execution::StoredJob::Legacy(job) => {
                        job.state == JobState::Publishing
                    }
                    nw_domain::media_execution::StoredJob::MediaV1(job) => {
                        job.state == nw_domain::media_execution::MediaJobState::Publishing
                    }
                    nw_domain::media_execution::StoredJob::MediaV2(job) => {
                        job.state == nw_domain::media_execution::MediaJobState::Publishing
                    }
                };
                if !publishing && !job.terminal() {
                    token.cancel();
                }
            }
        }
        Ok(())
    }
    pub(super) fn prepare_cleanup(
        &self,
        context: &Context,
        input: CleanInput,
        now: u64,
    ) -> Result<Plan> {
        self.prepare_native_copy(
            context,
            &input.asset_id,
            &input.output,
            input.execution_limits,
            |engine, asset, output| {
                engine.clean_plan_with_file_times_at(
                    asset,
                    output,
                    &input.intent,
                    input.file_times,
                    &context.principal,
                    now,
                )
            },
        )
    }

    fn prepare_copy_review(
        &self,
        context: &Context,
        command: &str,
        params: Value,
        now: u64,
    ) -> Result<Plan> {
        let input = match command {
            "media.encode" => {
                let input: nw_domain::avc_export::EncodeInput = commands::parse(params)?;
                if input.settings.required_gpu().is_some() {
                    return Err(nw_domain::avc_export::unavailable_gpu_route());
                }
                return self.compile_encode(context, input, now);
            }
            nw_domain::video_signaling::COMMAND => {
                let input: nw_domain::video_signaling::Input = commands::parse(params)?;
                return self.prepare_native_copy(
                    context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, source, output| {
                        engine.video_signaling_plan_at(
                            source,
                            output,
                            input.patch,
                            &context.principal,
                            now,
                        )
                    },
                );
            }
            "subtitles.burn" => {
                use nw_domain::subtitle_burn::{BurnInput, SubtitleInput, SubtitleSource};
                let input: BurnInput = commands::parse(params)?;
                let subtitle = match &input.subtitle {
                    SubtitleInput::Embedded { stream_index } => SubtitleSource::Embedded {
                        stream_index: *stream_index,
                    },
                    SubtitleInput::External { asset_id } => {
                        let source: Asset = self
                            .store
                            .get(&named("asset", asset_id)?)?
                            .ok_or_else(DomainError::object_not_found)?;
                        self.object(context, &source.id, &source.creator)?;
                        self.path(context, Path::new(&source.identity.path), false)?;
                        SubtitleSource::External {
                            source: Box::new(source),
                        }
                    }
                };
                let asset = input.asset_id.clone();
                let output_path = input.output.clone();
                return self.prepare_native_copy(
                    context,
                    &asset,
                    &output_path,
                    Default::default(),
                    |engine, source, output| {
                        engine.subtitle_burn_plan_at(
                            source,
                            output,
                            input,
                            subtitle,
                            &context.principal,
                            now,
                        )
                    },
                );
            }
            "streams.add" => {
                let input: nw_domain::track_append::AppendInput = commands::parse(params)?;
                if !(1..=nw_domain::track_append::MAX_ADDED_INPUTS).contains(&input.additions.len())
                {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Add 1–4 external audio or subtitle inputs",
                    ));
                }
                let inputs = self.resolve_additions(context, &input.additions)?;
                return self.prepare_native_copy(
                    context,
                    &input.target,
                    &input.output,
                    Default::default(),
                    |engine, primary, output| {
                        engine.append_tracks_plan_at(
                            primary,
                            inputs,
                            output,
                            &context.principal,
                            now,
                        )
                    },
                );
            }
            "streams.replace" => {
                let input: nw_domain::track_append::ReplaceInput = commands::parse(params)?;
                input.validate()?;
                let additions = self.resolve_additions(context, &input.additions)?;
                return self.prepare_native_copy(
                    context,
                    &input.target,
                    &input.output,
                    Default::default(),
                    |engine, primary, output| {
                        let intent = input.primary_intent(&primary.probe.streams)?;
                        engine.replace_tracks_plan_at(
                            primary,
                            additions,
                            output,
                            &intent,
                            &context.principal,
                            now,
                        )
                    },
                );
            }
            "jobs.plan" => {
                let input: nw_domain::config_import::PlanInput = commands::parse(params)?;
                if self
                    .policy(context)?
                    .is_some_and(|policy| !policy.allows_command("streams.clean"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "The configuration job also requires current streams.clean access",
                    ));
                }
                let (declared_input, output) = input.job_document.copy_paths()?;
                let declared_input = self.path(context, declared_input, false)?;
                return self.prepare_native_copy(
                    context,
                    &input.asset_id,
                    &files::path_text(output)?,
                    Default::default(),
                    |engine, asset, output| {
                        if Path::new(&asset.identity.path) != declared_input.as_path() {
                            return Err(DomainError::new(
                                "JOB_SOURCE_MISMATCH",
                                "The configuration input path must identify the selected registered source",
                            ));
                        }
                        let intent = input.job_document.copy_intent(&asset.probe.streams)?;
                        engine.clean_plan_with_file_times_at(
                            asset, output, &intent, nw_domain::file_times::FileTimeRequest::default(),
                            &context.principal, now,
                        )
                    },
                );
            }
            "streams.extract" => {
                let input: commands::ExtractInput = commands::parse(params)?;
                return self.prepare_native_copy(
                    context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, asset, output| {
                        engine.extract_plan_at(
                            asset,
                            output,
                            input.stream_index,
                            &context.principal,
                            now,
                        )
                    },
                );
            }
            "chapters.remove" => {
                commands::parse::<nw_domain::chapters::RemoveInput>(params)?.into_cleanup()
            }
            "chapters.import" => {
                commands::parse::<nw_domain::chapters::ImportInput>(params)?.into_cleanup()?
            }
            "disposition.patch" => {
                commands::parse::<nw_domain::dispositions::PatchInput>(params)?.into_cleanup()
            }
            "metadata.patch" => {
                commands::parse::<nw_domain::metadata::PatchInput>(params)?.into_cleanup()
            }
            _ => commands::parse::<CleanInput>(params)?,
        };
        self.prepare_cleanup(context, input, now)
    }

    fn resolve_additions(
        &self,
        context: &Context,
        additions: &[nw_domain::track_append::Addition],
    ) -> Result<Vec<nw_domain::track_append::AddedInput>> {
        additions
            .iter()
            .cloned()
            .map(|addition| {
                let source: Asset = self
                    .store
                    .get(&named("asset", &addition.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(context, &source.id, &source.creator)?;
                self.path(context, Path::new(&source.identity.path), false)?;
                addition.resolve(source)
            })
            .collect()
    }

    fn prepare_picture_retime(
        &self,
        context: &Context,
        input: nw_domain::video_retime::RetimeInput,
        command: &str,
        cancel: &CancellationToken,
        runtime: &tokio::runtime::Handle,
    ) -> Result<Plan> {
        let access = || -> Result<()> {
            if self.policy(context)?.is_some_and(|profile| {
                !profile.allows_command(command) || !profile.allows_command("media.retime")
            }) {
                return Err(DomainError::new(
                    "PERMISSION_DENIED",
                    "Picture-retime review requires current media.retime access",
                ));
            }
            Ok(())
        };
        access()?;
        let frozen: Asset = self
            .store
            .get(&named("asset", &input.asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &frozen.id, &frozen.creator)?;
        self.path(context, Path::new(&frozen.identity.path), false)?;
        self.path(context, Path::new(&input.output), true)?;
        let _permit = self
            .batch_preflights
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                DomainError::new("RESOURCE_LIMIT", "Picture retime review capacity is full")
            })?;
        let (stamp, retime) = runtime.block_on(self.engine()?.inspect_video_retime(
            &frozen,
            &input,
            cancel.clone(),
        ))?;
        let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Picture retime review cancelled",
            ));
        }
        access()?;
        stamp.revalidate()?;
        let plan = self.prepare_native_copy(
            context,
            &input.asset_id,
            &input.output,
            Default::default(),
            |engine, current, output| {
                if current.identity != frozen.identity
                    || current.source_object != frozen.source_object
                {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Original retime input changed during observation",
                    ));
                }
                engine.video_retime_plan_at(
                    current,
                    output,
                    retime,
                    &context.principal,
                    self.clock.now()?,
                )
            },
        )?;
        stamp.revalidate()?;
        Ok(plan)
    }

    fn registered_join_inputs(&self, context: &Context, ids: &[String]) -> Result<Vec<Asset>> {
        ids.iter()
            .map(|id| {
                let source: Asset = self
                    .store
                    .get(&named("asset", id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(context, &source.id, &source.creator)?;
                self.path(context, Path::new(&source.identity.path), false)?;
                Ok(source)
            })
            .collect()
    }

    fn prepare_native_copy(
        &self,
        context: &Context,
        asset_id: &str,
        output: &str,
        limits: nw_domain::execution::CleanupLimits,
        compile: impl FnOnce(&Engine, Asset, &Path) -> Result<Plan>,
    ) -> Result<Plan> {
        self.admit_execution_limits(context, &limits)?;
        let asset: Asset = self
            .store
            .get(&named("asset", asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.prepare_captured_copy(context, asset, output, limits, compile)
    }

    fn prepare_captured_copy(
        &self,
        context: &Context,
        asset: Asset,
        output: &str,
        limits: nw_domain::execution::CleanupLimits,
        compile: impl FnOnce(&Engine, Asset, &Path) -> Result<Plan>,
    ) -> Result<Plan> {
        self.object(context, &asset.id, &asset.creator)?;
        self.path(context, Path::new(&asset.identity.path), false)?;
        let output = self.path(context, Path::new(output), true)?;
        let mut plan = compile(self.engine()?, asset, &output)?;
        plan.execution_limits = Some(limits);
        let rights = plan
            .required_rights
            .as_mut()
            .ok_or_else(|| DomainError::new("INVALID_PLAN", "Planner omitted execution rights"))?;
        rights.data_root = self.store.root_id().into();
        if Path::new(&plan.source.identity.path).starts_with(self.root.join("assets")) {
            rights.source_read.purpose = nw_domain::plans::SourcePurpose::CreatorBoundManaged {
                principal: context.principal.clone(),
            };
        }
        plan.creation_audit
            .as_mut()
            .ok_or_else(|| DomainError::new("INVALID_PLAN", "Planner omitted creation audit"))?
            .policy_revision = self.policy(context)?.as_ref().map_or(0, |p| p.revision);
        plan.hash = nw_engine::plan_digest(&plan)?;
        Ok(plan)
    }
    fn admit_probe_timeout(
        &self,
        context: &Context,
        probe: nw_domain::execution::DeadlinePolicy,
    ) -> Result<()> {
        self.admit_execution_limits(
            context,
            &nw_domain::execution::CleanupLimits {
                probe,
                ..nw_domain::execution::CleanupLimits::default()
            },
        )
    }
    fn admit_execution_limits(
        &self,
        context: &Context,
        limits: &nw_domain::execution::CleanupLimits,
    ) -> Result<()> {
        limits.validate()?;
        if limits.has_disabled() && self.policy(context)?.is_some() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Disabled cleanup deadlines require protected native-owner authority",
            ));
        }
        Ok(())
    }
    fn validate_job_paths(&self, job: &Job) -> Result<()> {
        let authorization: ExecutionAuthorization = self
            .store
            .get(&named("job-auth", &job.id)?)?
            .ok_or_else(|| {
            DomainError::new(
                "PERMISSION_DENIED",
                "Durable execution authority is missing",
            )
        })?;
        let context = Context {
            principal: authorization.principal,
            profile: authorization.profile,
        };
        self.guard_nvidia_submission(&context, &job.plan)?;
        self.admit_execution_limits(
            &context,
            &job.plan.execution_limits.clone().unwrap_or_default(),
        )?;
        self.plan_source_path(&context, &job.plan)?;
        self.path(&context, Path::new(&job.plan.output), true)?;
        files::revalidate_output(&job.plan.output)?;
        nw_engine::output_parent_stamp(&job.plan)?.revalidate()?;
        Ok(())
    }
    fn execution_event(&self, id: &str, event: ExecutionEvent) -> Result<()> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        match event {
            ExecutionEvent::NativeNvidiaClosed(closure) => {
                // This records settled resources even after cancellation or
                // revoked authority. It grants no execution or publication right.
                self.store.update_job(id, |job| {
                    if closure.job_id != job.id
                        || closure.plan_sha256 != job.plan.hash
                        || job.state != JobState::Running
                        || nvidia::required_device(&job.plan).is_none()
                        || job.plan.nvidia_binding.is_none()
                        || job.owned_staging.is_none()
                        || job.native_nvidia_closure.is_some()
                        || closure.active_processes != 0
                        || !closure.outputs_joined
                        || !closure.coordinator_joined
                        || !closure.reservation_released
                    {
                        return Err(DomainError::new(
                            "INVALID_JOB_TRANSITION",
                            "Native NVIDIA closure does not match the active owned attempt",
                        ));
                    }
                    job.native_nvidia_closure = Some(closure);
                    Ok(())
                })?;
            }
            ExecutionEvent::RemuxProgress(progress) => {
                self.store.execution_allowed(id)?;
                progress.validate()?;
                let job = self.store.inspect_job(id)?;
                self.validate_job_paths(&job)?;
                if !matches!(
                    job.plan.resolution.action,
                    nw_domain::mux::CleanAction::Remux
                ) || job.state != JobState::Running
                {
                    return Err(DomainError::new(
                        "INVALID_PROGRESS",
                        "Remux progress requires an active reviewed remux stage",
                    ));
                }
                self.store.update_job(id, |job| {
                    if job
                        .remux_progress
                        .as_ref()
                        .is_some_and(|previous| previous.process_progress_ended)
                    {
                        return Err(DomainError::new(
                            "INVALID_PROGRESS",
                            "Final process progress cannot be rewritten",
                        ));
                    }
                    job.remux_progress = Some(progress);
                    Ok(())
                })?;
            }
            ExecutionEvent::Progress(progress) => {
                self.store.execution_allowed(id)?;
                progress.validate()?;
                let job = self.store.inspect_job(id)?;
                self.validate_job_paths(&job)?;
                if !matches!(
                    job.plan.resolution.action,
                    nw_domain::mux::CleanAction::CopyUnchanged
                ) || progress.total_bytes != job.plan.source.identity.bytes
                    || !matches!(job.state, JobState::Running | JobState::Verifying)
                {
                    return Err(DomainError::new(
                        "INVALID_PROGRESS",
                        "Stage progress does not match the active reviewed job",
                    ));
                }
                self.store.update_job(id, |job| {
                    if let Some(previous) = &job.progress {
                        let order = |stage| match stage {
                            nw_domain::execution::ProgressStage::CopyBytes => 0,
                            nw_domain::execution::ProgressStage::VerifyStagingBytes => 1,
                            nw_domain::execution::ProgressStage::VerifySourceBytes => 2,
                        };
                        if order(progress.stage) < order(previous.stage)
                            || (progress.stage == previous.stage
                                && progress.completed_bytes.parse::<u64>().unwrap_or(0)
                                    < previous.completed_bytes.parse::<u64>().unwrap_or(0))
                        {
                            return Err(DomainError::new(
                                "INVALID_PROGRESS",
                                "Stage progress cannot move backwards",
                            ));
                        }
                    }
                    job.progress = Some(progress);
                    Ok(())
                })?;
            }
            ExecutionEvent::StagingIntent(intent) => {
                self.store.execution_allowed(id)?;
                if intent.job_id != id {
                    return Err(DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "Staging intent must match its accepted job",
                    ));
                }
                self.store.update_job(id, |job| {
                    if job.owned_staging.is_some() {
                        return Err(DomainError::new(
                            "INVALID_JOB_TRANSITION",
                            "An accepted attempt already has staging intent",
                        ));
                    }
                    job.owned_staging = Some(intent);
                    Ok(())
                })?;
            }
            ExecutionEvent::Prepared(argv) => {
                self.store.execution_allowed(id)?;
                self.validate_job_paths(&self.store.inspect_job(id)?)?;
                self.store.update_job(id, |job| {
                    if job.prepared_stages.len() >= 32 {
                        return Err(DomainError::new(
                            "RESOURCE_LIMIT",
                            "Job prepared-stage budget reached",
                        ));
                    }
                    if job.prepared_argv.is_none() {
                        job.prepared_argv = Some(argv.clone());
                    }
                    job.prepared_stages.push(argv);
                    Ok(())
                })?;
            }
            ExecutionEvent::Verifying => {
                self.store.execution_allowed(id)?;
                self.store
                    .transition_job(id, JobState::Running, JobState::Verifying)?;
            }
            ExecutionEvent::Fence(publication) => {
                self.validate_job_paths(&self.store.inspect_job(id)?)?;
                self.store.publication_fence(&publication)?;
            }
            ExecutionEvent::Published(artifact, verification) => {
                self.store.published(id, artifact, verification)?;
            }
            ExecutionEvent::FileTimes(outcome) => {
                self.store.execution_allowed(id)?;
                let job = self.store.inspect_job(id)?;
                let expected = job.plan.file_times.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "Legacy plan has no file timestamp assertion",
                    )
                })?;
                if job.state != JobState::Verifying
                    || expected.request() != outcome.policy
                    || outcome.warnings.len() > 4
                    || serde_json::to_vec(&outcome).map_err(files::io_error)?.len() > 16 * 1024
                {
                    return Err(DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "File timestamp fact exceeds its verified stage contract",
                    ));
                }
                if let nw_domain::file_times::FileTimePlan::RequireReviewed { times } = expected
                    && (outcome.desired.as_ref() != Some(times)
                        || outcome.observed.as_ref() != Some(times)
                        || outcome.preserved != Some(true)
                        || !outcome.warnings.is_empty())
                {
                    return Err(DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "Required file timestamp assertion did not succeed",
                    ));
                }
                self.store.update_job(id, |job| {
                    if job.file_times.is_some() {
                        return Err(DomainError::new(
                            "INVALID_JOB_TRANSITION",
                            "File timestamp facts are immutable",
                        ));
                    }
                    job.file_times = Some(outcome);
                    Ok(())
                })?;
            }
        }
        let _ = self.events.send(id.into());
        Ok(())
    }
    fn reconcile(&self, job: &Job) -> Result<()> {
        let parent = match nw_engine::output_parent_stamp(&job.plan) {
            Ok(parent) => parent,
            Err(error) => {
                self.store.update_job(&job.id, |job| {
                    job.state = JobState::Interrupted;
                    job.error = Some(error);
                    Ok(())
                })?;
                return Ok(());
            }
        };
        parent.revalidate()?;
        let destination = nw_platform::claims::Destination::reviewed(
            Path::new(&job.plan.output),
            &parent.object_identity()?,
        )?;
        let claims = nw_platform::claims::DestinationClaims::try_acquire(vec![destination])?;
        let publication: Option<Publication> = self.store.get(&named("publication", &job.id)?)?;
        if let Some(publication) = publication
            && Path::new(&publication.output)
                .try_exists()
                .map_err(files::io_error)?
            && Path::new(&publication.proof)
                .try_exists()
                .map_err(files::io_error)?
            && files::same_object(
                Path::new(&publication.proof),
                Path::new(&publication.output),
            )?
        {
            let actual =
                files::identity(Path::new(&publication.output), &CancellationToken::new())?;
            if actual.sha256 == publication.identity.sha256
                && actual.bytes == publication.identity.bytes
            {
                claims.revalidate()?;
                parent.revalidate()?;
                self.store
                    .published(&job.id, actual, publication.verified)?;
                return Ok(());
            }
        }
        self.store.update_job(&job.id, |job| { job.state = JobState::Interrupted; job.error = Some(DomainError::new("PUBLICATION_UNCONFIRMED", "Owned hard-link identity and verified bytes did not prove publication; unrelated outputs were preserved")); Ok(()) })?;
        Ok(())
    }
    fn recover(&self) -> Result<()> {
        self.store.visit_executions(|execution| {
            match execution {
                nw_domain::media_execution::StoredJob::Legacy(job) => {
                    if self.recover_nvidia_reservation(&job) {
                        return Ok(());
                    }
                    if job.state == JobState::Publishing {
                        self.reconcile(&job)?;
                    } else if !job.state.terminal() && job.state != JobState::Queued {
                        self.store.update_job(&job.id, |job| {
                            job.state = JobState::Interrupted;
                            job.error = Some(DomainError::new("OWNER_INTERRUPTED", "Owner stopped during execution; no PID was reused and no filename was assumed to be an artifact"));
                            Ok(())
                        })?;
                    }
                }
                nw_domain::media_execution::StoredJob::MediaV1(job) => {
                    use nw_domain::media_execution::MediaJobState;
                    if job.error.as_ref().is_some_and(scheduler::process_lifetime_uncertain) {
                        self.quarantine_execution();
                    } else if job.state == MediaJobState::Publishing {
                        self.reconcile_media(&job)?;
                    } else if !job.state.terminal() && job.state != MediaJobState::Queued {
                        let uncertain = job.stages.iter().any(|stage| !stage.invocations.is_empty());
                        if uncertain {
                            self.quarantine_execution();
                        }
                        self.store.update_media_job(&job.id, |job| {
                            job.state = MediaJobState::Interrupted;
                            job.error = Some(if uncertain {
                                DomainError::new("TREE_TERMINATION_UNCERTAIN", "Owner stopped after a media invocation without retained confirmation of process reap")
                            } else {
                                DomainError::new("OWNER_INTERRUPTED", "Owner stopped before a media invocation was launched")
                            });
                            Ok(())
                        })?;
                    }
                }
                nw_domain::media_execution::StoredJob::MediaV2(job) => self.recover_mixed_job(&job)?,
            }
            Ok(())
        })
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        // Release MVCC transactions before Store/root ownership fields are dropped.
        self.snapshots
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear_project_reads();
        self.project_writers
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}
struct Pending(Arc<AtomicUsize>);
impl Drop for Pending {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn disabled_deadlines_require_owner_at_review_and_submission() {
        use nw_domain::execution::{CleanupLimits, DeadlinePolicy};
        let (_root, service, context, request, _source) = preflight_fixture().await;
        let limits = CleanupLimits {
            operation: DeadlinePolicy::Disabled,
            ..CleanupLimits::default()
        };
        assert_eq!(
            service
                .admit_execution_limits(&context, &limits)
                .unwrap_err()
                .code,
            "PERMISSION_DENIED"
        );
        service
            .admit_execution_limits(&service.owner(), &limits)
            .unwrap();
        let id = request.params["plan_id"].as_str().unwrap();
        let mut plan: Plan = service
            .store
            .get(&named("plan", id).unwrap())
            .unwrap()
            .unwrap();
        plan.execution_limits = Some(limits);
        plan.hash = nw_engine::plan_digest(&plan).unwrap();
        service
            .store
            .put(&named("plan", id).unwrap(), &plan)
            .unwrap();
        let mut request = request;
        request.params["plan_hash"] = json!(plan.hash);
        let response = service.dispatch(context, request).await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, "PERMISSION_DENIED");
        assert!(service.store.list::<Job>("job/", 8).unwrap().is_empty());
    }
    #[tokio::test]
    async fn parameter_errors_obey_the_result_budget_as_well_as_successful_queries() {
        let root = tempfile::tempdir().unwrap();
        let service = Service::open(root.path().join("data"), None).await.unwrap();
        let request = Request::query("logs.status", json!({("x".repeat(600 * 1024)):true}));
        let encoded = serde_json::to_vec(&request).unwrap();
        assert!(encoded.len() < commands::MAX_COMMAND_BYTES);
        commands::decode_json(&encoded).unwrap();
        let response = service.dispatch(service.owner(), request).await;
        assert!(!response.ok);
        assert_eq!(response.error.as_ref().unwrap().code, "RESOURCE_LIMIT");
        assert!(serde_json::to_vec(&response).unwrap().len() <= commands::MAX_RESULT_BYTES);
    }
    pub(super) async fn preflight_fixture()
    -> (tempfile::TempDir, Arc<Service>, Context, Request, PathBuf) {
        use nw_domain::{mux::*, records::MediaProbe};
        let root = tempfile::tempdir().unwrap();
        let programs = root.path().join("programs");
        std::fs::create_dir(&programs).unwrap();
        let ffmpeg = programs.join("ffmpeg");
        let ffprobe = programs.join("ffprobe");
        // Synthetic components are hashed for plan identity; no media executable is launched.
        std::fs::write(&ffmpeg, b"preflight identity fixture").unwrap();
        std::fs::write(&ffprobe, b"preflight identity fixture").unwrap();
        let service = Service::open(root.path().join("data"), Some((ffmpeg, ffprobe)))
            .await
            .unwrap();
        let canonical_root =
            files::path_text(&std::fs::canonicalize(root.path()).unwrap()).unwrap();
        let profile = AccessProfile {
            schema_version: 2,
            id: "preflight".into(),
            name: "preflight".into(),
            principal: "preflight-principal".into(),
            revision: 1,
            enabled: true,
            client_sessions: false,
            mode: ProfileMode::Operate,
            owned_object_access: true,
            allowed_command_ids: ["jobs.submit".into(), "access.replay_scope.create".into()].into(),
            object_grants: Vec::new(),
            read_roots: vec![canonical_root.clone()],
            write_roots: vec![canonical_root],
        };
        service.store.put("profile/preflight", &profile).unwrap();
        let context = service.profile_context("preflight").unwrap();
        let source = root.path().join("source.mkv");
        std::fs::write(&source, b"synthetic preflight bytes, not a media container").unwrap();
        let asset = Asset {
            source_object: Some(files::source_object(&source).unwrap()),
            id: "preflight-asset".into(),
            creator: context.principal.clone(),
            display_name: "source.mkv".into(),
            identity: files::identity(&source, &CancellationToken::new()).unwrap(),
            probe: MediaProbe {
                probe_timeout: None,
                stream_details: Default::default(),
                streams: vec![
                    Stream {
                        index: 0,
                        kind: StreamKind::Video,
                        codec: "ffv1".into(),
                        tags: Default::default(),
                        dispositions: Default::default(),
                    },
                    Stream {
                        index: 1,
                        kind: StreamKind::Audio,
                        codec: "pcm_s16le".into(),
                        tags: Default::default(),
                        dispositions: Default::default(),
                    },
                ],
                format: "synthetic-preflight".into(),
                container_duration: None,
                global_tags: Default::default(),
                chapters: json!([]),
                verification_scope: "Synthetic preflight race, not actual media evidence".into(),
            },
        };
        let intent = CleanIntent {
            audio_selection: Selection {
                selector: Selector::All,
                no_match: NoMatch::SkipFile,
            },
            subtitle_selection: Selection {
                selector: Selector::All,
                no_match: NoMatch::AllowEmpty,
            },
            audio_order: Vec::new(),
            subtitle_order: Vec::new(),
            stream_tag_patches: Vec::new(),
            disposition_patches: Vec::new(),
            metadata_patch: None,
            chapter_import: None,
            preservation: Preservation::default(),
        };
        let output = root.path().join("output.mkv");
        let mut plan = service
            .engine()
            .unwrap()
            .clean_plan_at(
                asset,
                &output,
                &intent,
                &context.principal,
                service.clock.now().unwrap(),
            )
            .unwrap();
        plan.required_rights.as_mut().unwrap().data_root = service.store.root_id().into();
        plan.hash = nw_engine::plan_digest(&plan).unwrap();
        service
            .store
            .put(&named("plan", &plan.id).unwrap(), &plan)
            .unwrap();
        let mut request = Request::query(
            "jobs.submit",
            json!({"plan_id":plan.id,"plan_hash":plan.hash}),
        );
        request.replay_scope = Some(
            service
                .store
                .issue_scope(&context.principal, service.clock.now().unwrap())
                .unwrap(),
        );
        request.idempotency_key = Some("preflight-race".into());
        (root, service, context, request, output)
    }
    #[tokio::test]
    async fn selection_report_requires_current_asset_and_path_rights_and_rejects_mixed_disclosure()
    {
        let (_root, service, context, request, _) = preflight_fixture().await;
        let plan = service
            .store
            .get_plan(request.params["plan_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        let mut profile: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
        profile
            .allowed_command_ids
            .insert("streams.clean.report".into());
        service.store.put("profile/preflight", &profile).unwrap();
        let asset = plan.source.clone();
        service.store.put("asset/preflight-asset", &asset).unwrap();
        let mut foreign = asset.clone();
        foreign.id = "foreign-report-asset".into();
        foreign.creator = "another-principal".into();
        foreign.display_name = "PRIVATE-REPORT-FILENAME".into();
        service
            .store
            .put("asset/foreign-report-asset", &foreign)
            .unwrap();
        let intent = json!({
            "audio_selection":{"selector":{"mode":"all"},"no_match":"skip_file"},
            "subtitle_selection":{"selector":{"mode":"none"},"no_match":"allow_empty"},
            "preservation":nw_domain::mux::Preservation::default()
        });
        let query = |ids: Value| {
            Request::query(
                "streams.clean.report",
                json!({"asset_ids":ids,"intent":intent}),
            )
        };
        let response = service
            .dispatch(context.clone(), query(json!([asset.id])))
            .await;
        assert!(response.ok, "{response:?}");
        let report = response.result.unwrap();
        assert_eq!(report["resolved_files"], 1);
        assert_eq!(
            report["files"][0]["selected_original_indices"],
            json!([0, 1])
        );
        let foreign_response = service
            .dispatch(context.clone(), query(json!([asset.id, foreign.id])))
            .await;
        let absent_response = service
            .dispatch(
                context.clone(),
                query(json!([asset.id, "missing-report-asset"])),
            )
            .await;
        assert_eq!(
            foreign_response.error.as_ref().unwrap().code,
            "OBJECT_NOT_FOUND"
        );
        assert_eq!(
            serde_json::to_value(foreign_response.error).unwrap(),
            serde_json::to_value(absent_response.error).unwrap()
        );
        assert!(foreign_response.result.is_none());
        profile.revision += 1;
        profile.read_roots.clear();
        service.store.put("profile/preflight", &profile).unwrap();
        let denied = service
            .dispatch(context.clone(), query(json!([asset.id])))
            .await;
        assert_eq!(denied.error.unwrap().code, "PATH_DENIED");
        profile.revision += 1;
        profile.allowed_command_ids.remove("streams.clean.report");
        service.store.put("profile/preflight", &profile).unwrap();
        let denied = service.dispatch(context, query(json!([asset.id]))).await;
        assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");
    }
    #[tokio::test]
    async fn captured_managed_purpose_cannot_be_delegated_or_borrow_creator_rights() {
        let (root, service, context, request, _) = preflight_fixture().await;
        let mut plan = service
            .store
            .get_plan(request.params["plan_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        let managed = service
            .root
            .join("assets")
            .join("synthetic-managed")
            .join("source.mkv");
        std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
        std::fs::copy(root.path().join("source.mkv"), &managed).unwrap();
        plan.source.identity = files::identity(&managed, &CancellationToken::new()).unwrap();
        plan.source.source_object = Some(files::source_object(&managed).unwrap());
        let rights = plan.required_rights.as_mut().unwrap();
        rights.source_read.object = plan.source.source_object.clone();
        rights.source_read.identity = plan.source.identity.clone();
        rights.source_read.purpose = nw_domain::plans::SourcePurpose::CreatorBoundManaged {
            principal: context.principal.clone(),
        };
        plan.hash = nw_engine::plan_digest(&plan).unwrap();
        let purpose = format!(
            "managed-read/{}/{}",
            hex::encode(Sha256::digest(plan.source.identity.path.as_bytes())),
            context.principal
        );
        service.store.put(&purpose, &true).unwrap();
        assert!(service.plan_source_path(&context, &plan).is_ok());
        let mut policy: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
        policy.name = "second".into();
        policy.id = "second".into();
        policy.principal = "second-principal".into();
        policy.object_grants = vec![nw_domain::access::ObjectGrant {
            kind: ObjectKind::Plan,
            id: plan.id.clone(),
            actions: [ObjectAction::Read, ObjectAction::Submit].into(),
        }];
        service.store.put("profile/second", &policy).unwrap();
        let second = service.profile_context("second").unwrap();
        assert!(
            service
                .object_action(
                    &second,
                    ObjectKind::Plan,
                    &plan.id,
                    &plan.creator,
                    ObjectAction::Submit
                )
                .is_ok()
        );
        assert_eq!(
            service.plan_source_path(&second, &plan).unwrap_err().code,
            "INVALID_PLAN"
        );
        let mut own: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
        own.owned_object_access = false;
        own.revision += 1;
        service.store.put("profile/preflight", &own).unwrap();
        assert_eq!(
            service.plan_source_path(&context, &plan).unwrap_err().code,
            "OBJECT_NOT_FOUND"
        );
        assert!(!Path::new(&plan.output).exists());
    }
    #[tokio::test]
    async fn reviewed_native_rights_revalidate_current_roots_without_rehashing_audit() {
        let (_root, service, context, request, _) = preflight_fixture().await;
        let mut plan = service
            .store
            .get_plan(request.params["plan_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        let hash = plan.hash.clone();
        let mut policy: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
        policy.revision += 1;
        policy.allowed_command_ids.insert("commands.list".into());
        service.store.put("profile/preflight", &policy).unwrap();
        assert!(service.plan_source_path(&context, &plan).is_ok());
        assert_eq!(nw_engine::plan_digest(&plan).unwrap(), hash);
        policy.read_roots.clear();
        policy.revision += 1;
        service.store.put("profile/preflight", &policy).unwrap();
        assert_eq!(
            service.plan_source_path(&context, &plan).unwrap_err().code,
            "PATH_DENIED"
        );
        assert_eq!(nw_engine::plan_digest(&plan).unwrap(), hash);
        plan.required_rights.as_mut().unwrap().data_root = "other-root".into();
        assert_eq!(
            service
                .plan_source_path(&service.owner(), &plan)
                .unwrap_err()
                .code,
            "INVALID_PLAN"
        );
        plan.schema_version = 1;
        plan.required_rights = None;
        plan.creation_audit = None;
        assert_eq!(
            service
                .plan_source_path(&service.owner(), &plan)
                .unwrap_err()
                .code,
            "INVALID_PLAN"
        );
    }
    #[tokio::test]
    async fn raw_plan_compatibility_errors_are_not_disclosed_before_object_authority() {
        let (_root, service, context, request, _) = preflight_fixture().await;
        let id = request.params["plan_id"].as_str().unwrap();
        let mut raw: Value = service
            .store
            .get(&named("plan", id).unwrap())
            .unwrap()
            .unwrap();
        raw["schema_version"] = json!(99);
        service
            .store
            .put(&named("plan", id).unwrap(), &raw)
            .unwrap();
        let mut policy: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
        policy.owned_object_access = false;
        service.store.put("profile/preflight", &policy).unwrap();
        assert_eq!(
            service
                .read_plan(&context, id, ObjectAction::Read)
                .unwrap_err()
                .code,
            "OBJECT_NOT_FOUND"
        );
        assert_eq!(
            service
                .read_plan(&context, "absent", ObjectAction::Read)
                .unwrap_err()
                .code,
            "OBJECT_NOT_FOUND"
        );
        assert_eq!(
            service
                .read_plan(&service.owner(), id, ObjectAction::Read)
                .unwrap_err()
                .code,
            "INVALID_PLAN"
        );
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn output_directory_replacement_during_preflight_cannot_accept_a_job() {
        let (root, service, context, mut request, _) = preflight_fixture().await;
        let parent = root.path().join("reviewed-exports");
        std::fs::create_dir(&parent).unwrap();
        let parent = std::fs::canonicalize(parent).unwrap();
        let output = parent.join("output.mkv");
        let mut plan = service
            .store
            .get_plan(request.params["plan_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        plan.output = files::path_text(&output).unwrap();
        let rights = plan.required_rights.as_mut().unwrap();
        rights.output_create.path = plan.output.clone();
        rights.output_create.parent_object = Some(
            files::DirectoryStamp::capture_resolved(&parent)
                .unwrap()
                .object_identity()
                .unwrap(),
        );
        plan.hash = nw_engine::plan_digest(&plan).unwrap();
        request.params["plan_hash"] = json!(plan.hash);
        service
            .store
            .put(&named("plan", &plan.id).unwrap(), &plan)
            .unwrap();
        let (started, ready) = std::sync::mpsc::channel();
        let (resume, waiting) = std::sync::mpsc::channel();
        let waiting = Mutex::new(waiting);
        *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
            started.send(()).unwrap();
            waiting
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        }));
        let worker = service.clone();
        let task = tokio::spawn(async move { worker.dispatch(context, request).await });
        tokio::task::spawn_blocking(move || {
            ready
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        })
        .await
        .unwrap();
        std::fs::rename(&parent, parent.with_file_name("retained-exports")).unwrap();
        std::fs::create_dir(&parent).unwrap();
        resume.send(()).unwrap();
        let rejected = task.await.unwrap();
        assert!(!rejected.ok);
        assert_eq!(rejected.error.unwrap().code, "TARGET_CHANGED");
        assert!(service.store.list::<Job>("job/", 4096).unwrap().is_empty());
        assert!(!output.exists());
    }
    #[tokio::test]
    async fn policy_revocation_is_not_held_behind_expensive_preflight() {
        let (_root, service, context, request, output) = preflight_fixture().await;
        let (started, ready) = std::sync::mpsc::channel();
        let (resume, waiting) = std::sync::mpsc::channel();
        let waiting = Mutex::new(waiting);
        *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
            started.send(()).unwrap();
            waiting
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        }));
        let worker = service.clone();
        let task = tokio::spawn(async move { worker.dispatch(context, request).await });
        tokio::task::spawn_blocking(move || {
            ready
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        })
        .await
        .unwrap();
        let owner = service.owner();
        let scope = service
            .store
            .issue_scope(&owner.principal, service.clock.now().unwrap())
            .unwrap();
        let changed = tokio::time::timeout(std::time::Duration::from_secs(5), mutate(&service, &owner, &scope, "access.profiles.update", json!({"name":"preflight","expected_revision":1,"enabled":false,"mode":"operate","owned_object_access":true,"allowed_command_ids":[],"object_grants":[],"read_roots":[],"write_roots":[]}))).await;
        resume.send(()).unwrap();
        let response = task.await.unwrap();
        assert!(changed.expect("Revocation was blocked by preflight").ok);
        assert_eq!(response.error.unwrap().code, "PERMISSION_DENIED");
        assert!(service.store.list::<Job>("job/", 4096).unwrap().is_empty());
        assert!(!output.exists());
    }
    #[tokio::test]
    async fn a_receipt_accepted_during_preflight_wins_over_its_later_source_failure() {
        let (root, service, context, request, _output) = preflight_fixture().await;
        let (started, ready) = std::sync::mpsc::channel();
        let (resume, waiting) = std::sync::mpsc::channel();
        let waiting = Mutex::new(waiting);
        let entered = AtomicUsize::new(0);
        *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
            if entered.fetch_add(1, Ordering::AcqRel) == 0 {
                started.send(()).unwrap();
                waiting
                    .lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
            }
        }));
        let worker = service.clone();
        let effective = context.clone();
        let original = request.clone();
        let first = tokio::spawn(async move { worker.dispatch(effective, original).await });
        tokio::task::spawn_blocking(move || {
            ready
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        })
        .await
        .unwrap();
        let accepted = service.dispatch(context, request).await;
        assert!(accepted.ok, "{accepted:?}");
        std::fs::remove_file(root.path().join("source.mkv")).unwrap();
        resume.send(()).unwrap();
        let repeated = first.await.unwrap();
        assert!(repeated.ok, "{repeated:?}");
        assert_eq!(accepted.receipt_id, repeated.receipt_id);
        assert_eq!(accepted.result, repeated.result);
        assert_eq!(service.store.list::<Job>("job/", 4096).unwrap().len(), 1);
        let id = accepted.result.unwrap()["job_id"]
            .as_str()
            .unwrap()
            .to_owned();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !service.store.inspect_job(&id).unwrap().state.terminal() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
    #[tokio::test]
    async fn delegated_metadata_read_hides_native_paths_and_does_not_grant_submit_or_control() {
        use nw_domain::{
            access::ObjectGrant,
            mux::{CleanAction, CleanResolution, Preservation},
            records::{FileIdentity, MediaProbe},
        };
        let root = tempfile::tempdir().unwrap();
        let service = Service::open(root.path().join("data"), None).await.unwrap();
        let reader = service.profile_context("browser").unwrap();
        let owner = service.owner();
        let identity = FileIdentity {
            path: files::path_text(&root.path().join("private/source.mkv")).unwrap(),
            bytes: "100".into(),
            sha256: "00".repeat(32),
        };
        let asset = Asset {
            source_object: None,
            id: "private-asset".into(),
            creator: owner.principal.clone(),
            display_name: "source.mkv".into(),
            identity: identity.clone(),
            probe: MediaProbe {
                probe_timeout: None,
                stream_details: Default::default(),
                streams: Vec::new(),
                format: "metadata-view-only".into(),
                container_duration: None,
                global_tags: Default::default(),
                chapters: json!([]),
                verification_scope: "Synthetic metadata view, no media execution".into(),
            },
        };
        let plan = Plan {
            video_signaling: None,
            audio_normalization: Vec::new(),
            packet_cut: None,
            subtitle_burn: None,
            audio_edit: None,
            media_join: None,
            video_retime: None,
            avc_export: None,
            nvidia_binding: None,
            added_tracks: Vec::new(),
            execution_limits: None,
            file_times: None,
            schema_version: 1,
            required_rights: None,
            creation_audit: None,
            id: "private-plan".into(),
            creator: owner.principal.clone(),
            hash: "synthetic-not-executable".into(),
            source: asset,
            output: files::path_text(&root.path().join("private/export.mkv")).unwrap(),
            ffmpeg: identity.clone(),
            ffprobe: identity.clone(),
            resolution: CleanResolution {
                action: CleanAction::CopyUnchanged,
                streams: Vec::new(),
                outcomes: Vec::new(),
                reasons: Vec::new(),
                warnings: Vec::new(),
                preservation: Preservation::default(),
                metadata_patch: None,
                chapter_import: None,
            },
            argv_template: vec![identity.path.clone()],
            created_at: "1".into(),
            expires_at: "2".into(),
            verification_scope: "Synthetic metadata view".into(),
        };
        let job = Job {
            native_nvidia_closure: None,
            remux_progress: None,
            progress: None,
            file_times: Some(nw_domain::file_times::FileTimeOutcome {
                policy: nw_domain::file_times::FileTimeRequest::PreserveBestEffort,
                desired: None,
                observed: None,
                preserved: Some(false),
                warnings: vec![DomainError::new(
                    "FILE_TIMES_NOT_PRESERVED",
                    "PRIVATE-FILE-TIME-DIAGNOSTIC",
                )],
                scope: nw_domain::file_times::SCOPE.into(),
            }),
            id: "private-job".into(),
            creator: owner.principal.clone(),
            plan: plan.clone(),
            state: JobState::Succeeded,
            prepared_argv: Some(vec![identity.path.clone()]),
            prepared_stages: vec![vec![identity.path.clone()]],
            owned_staging: None,
            artifact: Some(identity.clone()),
            verification: Some("Synthetic metadata view".into()),
            error: None,
        };
        service.store.put("plan/private-plan", &plan).unwrap();
        service.store.put("job/private-job", &job).unwrap();
        let request = Request::query("jobs.inspect", json!({"id":job.id}));
        let legacy = service.dispatch(owner.clone(), request.clone()).await;
        assert!(legacy.ok, "{legacy:?}");
        assert!(
            legacy
                .result
                .unwrap()
                .get("native_nvidia_closure")
                .is_none()
        );

        // Inject a settled record to exercise projection privacy independently
        // of the Windows GPU runner, which proves native closure separately.
        let recorded = nw_domain::execution::NativeNvidiaClosure {
            job_id: job.id.clone(),
            plan_sha256: job.plan.hash.clone(),
            active_processes: 0,
            outputs_joined: true,
            coordinator_joined: true,
            reservation_released: true,
            native_cancellation: false,
        };
        service
            .store
            .update_job(&job.id, |job| {
                job.native_nvidia_closure = Some(recorded.clone());
                Ok(())
            })
            .unwrap();
        let owner_view = service.dispatch(owner.clone(), request.clone()).await;
        assert!(owner_view.ok, "{owner_view:?}");
        assert_eq!(
            owner_view.result.unwrap()["native_nvidia_closure"],
            json!(recorded)
        );

        let mut policy: AccessProfile = service.store.get("profile/browser").unwrap().unwrap();
        policy.owned_object_access = false;
        policy.object_grants = vec![
            ObjectGrant {
                kind: ObjectKind::Job,
                id: job.id.clone(),
                actions: [ObjectAction::Read].into(),
            },
            ObjectGrant {
                kind: ObjectKind::Plan,
                id: plan.id.clone(),
                actions: [ObjectAction::Read].into(),
            },
        ];
        service.store.put("profile/browser", &policy).unwrap();
        let observed = service.dispatch(reader.clone(), request).await;
        assert!(observed.ok, "{observed:?}");
        let observed = observed.result.unwrap();
        assert!(observed["prepared_stages"].is_null());
        assert!(observed.get("native_nvidia_closure").is_none());
        assert_eq!(
            observed["file_times"]["warnings"][0]["code"],
            "FILE_TIMES_NOT_PRESERVED"
        );
        assert!(observed["file_times"]["warnings"][0]["message"].is_null());
        assert!(
            !observed
                .to_string()
                .contains("PRIVATE-FILE-TIME-DIAGNOSTIC")
        );
        assert!(observed["artifact"]["path"].is_null());
        assert!(observed["plan"]["source_path"].is_null());
        assert!(observed["plan"]["output_path"].is_null());
        assert!(!observed.to_string().contains(&identity.path));
        let submit = service
            .dispatch(
                reader.clone(),
                Request::query(
                    "jobs.submit",
                    json!({"plan_id":plan.id,"plan_hash":plan.hash}),
                ),
            )
            .await;
        // Durable operations need a replay scope before performing the object lookup.
        assert_eq!(submit.error.unwrap().code, "REPLAY_SCOPE_INVALID");
        let scope = service
            .store
            .issue_scope(&reader.principal, service.clock.now().unwrap())
            .unwrap();
        for (command, params) in [
            (
                "jobs.submit",
                json!({"plan_id":plan.id,"plan_hash":plan.hash}),
            ),
            ("jobs.cancel", json!({"id":job.id})),
        ] {
            let mut request = Request::query(command, params);
            request.replay_scope = Some(scope.clone());
            request.idempotency_key = Some(command.into());
            assert_eq!(
                service
                    .dispatch(reader.clone(), request)
                    .await
                    .error
                    .unwrap()
                    .code,
                "OBJECT_NOT_FOUND"
            );
        }
        policy.object_grants.clear();
        policy.revision += 1;
        service.store.put("profile/browser", &policy).unwrap();
        assert_eq!(
            service
                .dispatch(
                    reader.clone(),
                    Request::query("jobs.inspect", json!({"id":job.id}))
                )
                .await
                .error
                .unwrap()
                .code,
            "OBJECT_NOT_FOUND"
        );
        assert_eq!(
            service
                .dispatch(reader, Request::query("jobs.list", json!({})))
                .await
                .result
                .unwrap()["total_count"],
            0
        );
    }
    #[tokio::test]
    async fn an_oversized_plan_response_does_not_fill_retained_plan_history() {
        use nw_domain::mux::*;
        let root = tempfile::tempdir().unwrap();
        let component = std::env::current_exe().unwrap();
        // This fixture only plans; neither synthetic executable is launched as media software.
        let service = Service::open(
            root.path().join("data"),
            Some((component.clone(), component)),
        )
        .await
        .unwrap();
        let owner = service.owner();
        let source = root.path().join("source.mkv");
        std::fs::write(&source, b"Plan response budget fixture").unwrap();
        let mut streams = vec![Stream {
            index: 0,
            kind: StreamKind::Video,
            codec: "ffv1".into(),
            tags: Default::default(),
            dispositions: Default::default(),
        }];
        streams.extend((1..=64).map(|index| Stream {
            index,
            kind: StreamKind::Audio,
            codec: "pcm_s16le".into(),
            tags: Default::default(),
            dispositions: Default::default(),
        }));
        let asset = Asset {
            source_object: Some(files::source_object(&source).unwrap()),
            id: "plan-budget-asset".into(),
            creator: owner.principal.clone(),
            display_name: "source.mkv".into(),
            identity: files::identity(&source, &CancellationToken::new()).unwrap(),
            probe: nw_domain::records::MediaProbe {
                probe_timeout: None,
                streams,
                stream_details: Default::default(),
                format: "matroska,webm".into(),
                container_duration: None,
                global_tags: Default::default(),
                chapters: json!([]),
                verification_scope: "Synthetic planner-only fixture".into(),
            },
        };
        service
            .store
            .put("asset/plan-budget-asset", &asset)
            .unwrap();
        let intent = CleanIntent {
            audio_selection: Selection {
                selector: Selector::All,
                no_match: NoMatch::SkipFile,
            },
            subtitle_selection: Selection {
                selector: Selector::All,
                no_match: NoMatch::AllowEmpty,
            },
            audio_order: Vec::new(),
            subtitle_order: Vec::new(),
            preservation: Preservation::default(),
            disposition_patches: Vec::new(),
            metadata_patch: None,
            chapter_import: None,
            stream_tag_patches: (1..=64)
                .map(|index| StreamTagPatch {
                    kind: StreamKind::Audio,
                    source_indices: vec![index],
                    original_languages: Vec::new(),
                    language: TagPatch::Keep,
                    title: TagPatch::Set {
                        value: "x".repeat(4000),
                    },
                })
                .collect(),
        };
        let request = Request::query(
            "streams.clean",
            json!({"asset_id":asset.id,"output":root.path().join("output.mkv"),"intent":intent}),
        );
        assert!(serde_json::to_vec(&request).unwrap().len() < commands::MAX_COMMAND_BYTES);
        let response = service.dispatch(owner, request).await;
        assert_eq!(response.error.unwrap().code, "RESOURCE_LIMIT");
        assert!(service.store.list::<Plan>("plan/", 512).unwrap().is_empty());
        assert!(!root.path().join("output.mkv").exists());
    }
    #[tokio::test]
    async fn a_waiting_request_cannot_accept_a_profile_snapshot_from_before_revocation() {
        let directory = tempfile::tempdir().unwrap();
        let service = Service::open(directory.path().to_owned(), None)
            .await
            .unwrap();
        let mut profile = AccessProfile {
            schema_version: 2,
            id: "waiting-reader".into(),
            name: "waiting-reader".into(),
            principal: "waiting-principal".into(),
            revision: 1,
            enabled: true,
            client_sessions: false,
            mode: ProfileMode::Operate,
            owned_object_access: true,
            allowed_command_ids: ["access.replay_scope.create".into()].into(),
            object_grants: Default::default(),
            read_roots: Vec::new(),
            write_roots: Vec::new(),
        };
        service
            .store
            .put("profile/waiting-reader", &profile)
            .unwrap();
        let context = service.profile_context("waiting-reader").unwrap();
        let guard = service.mutation.lock().unwrap();
        let (started, ready) = std::sync::mpsc::channel();
        let request_service = service.clone();
        let runtime = tokio::runtime::Handle::current();
        let worker = std::thread::spawn(move || {
            let _entered = runtime.enter();
            started.send(()).unwrap();
            request_service.dispatch_sync(
                context,
                Request::query("access.replay_scope.create", json!({})),
                CancellationToken::new(),
            )
        });
        ready
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        profile.enabled = false;
        profile.revision = 2;
        service
            .store
            .put("profile/waiting-reader", &profile)
            .unwrap();
        drop(guard);
        assert_eq!(
            worker.join().unwrap().unwrap_err().code,
            "PERMISSION_DENIED"
        );
    }
    async fn mutate(
        service: &Arc<Service>,
        context: &Context,
        scope: &str,
        id: &str,
        params: Value,
    ) -> Response {
        let mut request = Request::query(id, params);
        request.replay_scope = Some(scope.into());
        request.idempotency_key = Some(Uuid::new_v4().to_string());
        service.dispatch(context.clone(), request).await
    }
    #[tokio::test]
    async fn profile_replay_precedes_current_revision_and_revocation_invalidates_credentials() {
        presentation_events::tests::clearing_preserves_history_and_newer_events().await;
        let root = tempfile::tempdir().unwrap();
        let service = Service::open(root.path().to_owned(), None).await.unwrap();
        let owner = service.owner();
        let scope = service
            .store
            .issue_scope(&owner.principal, nw_platform::epoch_seconds())
            .unwrap();
        let mut create = Request::query(
            "access.profiles.put",
            json!({"name":"operator","expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,"allowed_command_ids":["commands.list"],"object_grants":[],"read_roots":[],"write_roots":[]}),
        );
        create.replay_scope = Some(scope.clone());
        create.idempotency_key = Some("stable-create".into());
        let accepted = service.dispatch(owner.clone(), create.clone()).await;
        assert!(accepted.ok, "{:?}", accepted.error);
        let token = service.credential("operator").unwrap();
        let release_context = service.profile_context("operator").unwrap();
        let principal = service.authenticate(&token).unwrap().principal;
        let changed = mutate(&service, &owner, &scope, "access.profiles.put", json!({"name":"operator","expected_revision":1,"enabled":false,"mode":"operate","owned_object_access":true,"allowed_command_ids":[],"object_grants":[],"read_roots":[],"write_roots":[]})).await;
        assert!(changed.ok);
        assert!(service.authenticate(&token).is_err());
        assert!(
            service
                .release_private_credential(&token, &release_context)
                .is_err()
        );
        let replay = service.dispatch(owner.clone(), create.clone()).await;
        assert_eq!(accepted.receipt_id, replay.receipt_id);
        assert_eq!(replay.result.unwrap()["revision"], 1);
        let current: AccessProfile = service.store.get("profile/operator").unwrap().unwrap();
        assert_eq!(current.revision, 2);
        assert!(!current.enabled);
        assert_eq!(current.principal, principal);
        create.params["enabled"] = json!(false);
        assert_eq!(
            service.dispatch(owner, create).await.error.unwrap().code,
            "IDEMPOTENCY_CONFLICT"
        );

        // Project edits must use the same acceptance, scoped replay and restart path.
        // A finite authored source exercises exact editing without pretending to decode media.
        let owner = service.owner();
        let create_project: Request = serde_json::from_value(json!({
            "api_version":1,"request_id":Uuid::new_v4().to_string(),
            "command":{"id":"projects.create","version":1},
            "params":{"name":"Project core replay"},
            "replay_scope":scope,"idempotency_key":"project-core-create"
        }))
        .unwrap();
        let created = service
            .dispatch(owner.clone(), create_project.clone())
            .await;
        assert!(created.ok, "projects.create: {:?}", created.error);
        let created_result = created.result.clone().unwrap();
        let project_id = created_result["project_id"].as_str().unwrap().to_owned();
        let bin_id = created_result["root_bin_id"].as_str().unwrap().to_owned();
        assert!(!project_id.is_empty());
        assert!(!bin_id.is_empty());
        assert_ne!(project_id, bin_id);
        assert_eq!(created_result["revision"], "0");
        assert_eq!(
            created_result["history"],
            json!({"can_undo":false,"can_redo":false})
        );
        assert!(created.receipt_id.is_some());
        let duplicate = service.dispatch(owner.clone(), create_project).await;
        assert!(duplicate.ok, "{:?}", duplicate.error);
        assert_eq!(duplicate.receipt_id, created.receipt_id);
        assert_eq!(duplicate.result, created.result);

        let editor_created = mutate(
            &service,
            &owner,
            &scope,
            "access.profiles.put",
            json!({"name":"project-editor","expected_revision":null,"enabled":true,
                "mode":"operate","owned_object_access":false,
                "allowed_command_ids":["access.replay_scope.create","projects.create",
                    "projects.inspect","sequences.inspect","sequences.create","clips.place","clips.move",
                    "clips.split","clips.remove","history.undo","history.redo"],
                "object_grants":[{"kind":"project","id":project_id,"actions":["read","edit"]}],
                "read_roots":[],"write_roots":[]}),
        )
        .await;
        assert!(editor_created.ok, "{:?}", editor_created.error);
        let editor = service.profile_context("project-editor").unwrap();
        let editor_principal = editor.principal.clone();
        let bootstrap: Request = serde_json::from_value(json!({
            "api_version":1,"request_id":Uuid::new_v4().to_string(),
            "command":{"id":"access.replay_scope.create","version":1},"params":{}
        }))
        .unwrap();
        let bootstrapped = service.dispatch(editor.clone(), bootstrap).await;
        assert!(bootstrapped.ok, "{:?}", bootstrapped.error);
        let editor_scope = bootstrapped.result.unwrap()["replay_scope"]
            .as_str()
            .unwrap()
            .to_owned();
        let project_request = |id: &str, params: Value, durable: Option<(&str, &str)>| {
            let mut wire = json!({"api_version":1,"request_id":Uuid::new_v4().to_string(),
                "command":{"id":id,"version":1},"project":{"id":project_id},"params":params});
            if let Some((revision, key)) = durable {
                wire["project"]["expected_revision"] = json!(revision);
                wire["replay_scope"] = json!(editor_scope);
                wire["idempotency_key"] = json!(key);
            }
            serde_json::from_value::<Request>(wire).unwrap()
        };
        let successful = |response: Response| {
            assert!(response.ok, "{:?}", response.error);
            response.result.unwrap()
        };
        let next_revision = |result: &Value, previous: &str| {
            assert_eq!(result["base_revision"], previous);
            let revision = result["revision"].as_str().unwrap();
            let value = revision.parse::<u64>().unwrap();
            assert_eq!(revision, value.to_string());
            assert_eq!(value, previous.parse::<u64>().unwrap() + 1);
            revision.to_owned()
        };
        let summary = service
            .dispatch(
                editor.clone(),
                project_request("projects.inspect", json!({"projection":"summary"}), None),
            )
            .await;
        assert!(summary.receipt_id.is_none());
        let summary = successful(summary);
        assert_eq!(summary["project_revision"], "0");
        assert_eq!(summary["project_id"], project_id);
        assert_eq!(summary["root_bin_id"], bin_id);
        let mut snapshot = summary["snapshot_id"].as_str().unwrap().to_owned();
        let mut revision = "0".to_owned();
        let sequence = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "sequences.create",
                        json!({"name":"Project core sequence",
                            "settings":{"width":64,"height":48,
                                "frame_rate":{"num":"4","den":"1"},
                                "sample_rate":48000,"audio_layout":"stereo"},
                            "tracks":[{"kind":"video","name":"Video"}]}),
                        Some((&revision, "project-sequence")),
                    ),
                )
                .await,
        );
        revision = next_revision(&sequence, &revision);
        let sequence_id = sequence["created"]["sequence_id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(sequence["created"]["tracks"].as_array().unwrap().len(), 1);
        let track_id = sequence["created"]["tracks"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(sequence["created"]["tracks"][0]["kind"], "video");
        let placed = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "clips.place",
                        json!({"sequence_id":sequence_id,"track_id":track_id,
                            "source":{"kind":"solid_color","rgba":[0,0,0,1],
                                "duration":{"num":"4","den":"1"}},
                            "source_range":{"start":{"num":"0","den":"1"},
                                "end":{"num":"2","den":"1"}},
                            "sequence_start":{"num":"0","den":"1"},"collision":"reject"}),
                        Some((&revision, "project-place")),
                    ),
                )
                .await,
        );
        revision = next_revision(&placed, &revision);
        assert_eq!(placed["created"]["clip_ids"].as_array().unwrap().len(), 1);
        let left_id = placed["created"]["clip_ids"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let source_id = placed["created"]["source_id"].as_str().unwrap().to_owned();
        let first_page = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({"projection":"bin_page",
                        "bin_id":bin_id,"limit":1,"replace_snapshot":snapshot}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(first_page["project_revision"], revision);
        assert_eq!(first_page["total_count"], 2);
        assert_eq!(first_page["items"].as_array().unwrap().len(), 1);
        assert!(first_page["items"][0].get("payload_json").is_none());
        snapshot = first_page["snapshot_id"].as_str().unwrap().to_owned();
        let cursor = first_page["next_cursor"].as_str().unwrap().to_owned();
        let bin_revision = revision.clone();
        let split = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "clips.split",
                        json!({"clip_id":left_id,
                        "at_sequence":{"num":"1","den":"2"},"link_policy":"expand"}),
                        Some((&revision, "project-split")),
                    ),
                )
                .await,
        );
        revision = next_revision(&split, &revision);
        assert_eq!(split["created"]["clip_ids"].as_array().unwrap().len(), 1);
        let right_id = split["created"]["clip_ids"][0].as_str().unwrap().to_owned();
        assert_ne!(right_id, left_id);
        let second_page = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({"projection":"bin_page",
                        "bin_id":bin_id,"limit":1,"revision":bin_revision,"cursor":cursor}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(second_page["snapshot_id"], snapshot);
        assert_eq!(second_page["project_revision"], bin_revision);
        assert_eq!(second_page["items"].as_array().unwrap().len(), 1);
        assert!(second_page["next_cursor"].is_null());
        let mut bin_ids = vec![
            first_page["items"][0]["id"].as_str().unwrap().to_owned(),
            second_page["items"][0]["id"].as_str().unwrap().to_owned(),
        ];
        bin_ids.sort();
        let mut expected_bin_ids = vec![sequence_id.clone(), source_id.clone()];
        expected_bin_ids.sort();
        assert_eq!(bin_ids, expected_bin_ids);
        let left = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({"projection":"entity",
                        "entity_id":left_id,"replace_snapshot":snapshot}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(left["project_revision"], revision);
        assert_eq!(left["entity"]["id"], left_id);
        assert_eq!(left["entity"]["source_id"], source_id);
        assert_eq!(
            left["entity"]["sequence_start"],
            json!({"num":"0","den":"1"})
        );
        assert_eq!(left["entity"]["duration"], json!({"num":"1","den":"2"}));
        assert_eq!(
            left["entity"]["source_range"],
            json!({
            "start":{"num":"0","den":"1"},"end":{"num":"1","den":"2"}})
        );
        snapshot = left["snapshot_id"].as_str().unwrap().to_owned();
        let right = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({"projection":"entity",
                        "entity_id":right_id,"revision":revision}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(right["project_revision"], revision);
        assert_eq!(right["entity"]["id"], right_id);
        assert_eq!(right["entity"]["source_id"], source_id);
        assert_eq!(
            right["entity"]["sequence_start"],
            json!({"num":"1","den":"2"})
        );
        assert_eq!(right["entity"]["duration"], json!({"num":"3","den":"2"}));
        assert_eq!(
            right["entity"]["source_range"],
            json!({
            "start":{"num":"1","den":"2"},"end":{"num":"2","den":"1"}})
        );
        let right_source = right["entity"]["source_range"].clone();
        let right_duration = right["entity"]["duration"].clone();
        let move_params = json!({"clip_ids":[right_id],"delta":{"num":"1","den":"4"},
            "collision":"reject","link_policy":"expand"});
        let stale_revision = revision.clone();
        let moved = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "clips.move",
                        move_params.clone(),
                        Some((&revision, "project-move")),
                    ),
                )
                .await,
        );
        revision = next_revision(&moved, &revision);
        let stale = service
            .dispatch(
                editor.clone(),
                project_request(
                    "clips.move",
                    move_params.clone(),
                    Some((&stale_revision, "project-stale-fresh-key")),
                ),
            )
            .await;
        assert!(!stale.ok);
        assert!(stale.receipt_id.is_none());
        assert_eq!(stale.error.unwrap().code, "STALE_REVISION");
        let after_stale = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({
                    "projection":"entity","entity_id":right_id,"replace_snapshot":snapshot}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(after_stale["project_revision"], revision);
        assert_eq!(
            after_stale["entity"]["sequence_start"],
            json!({"num":"3","den":"4"})
        );
        assert_eq!(after_stale["entity"]["source_range"], right_source);
        assert_eq!(after_stale["entity"]["duration"], right_duration);
        snapshot = after_stale["snapshot_id"].as_str().unwrap().to_owned();
        let remove_request = project_request(
            "clips.remove",
            json!({"clip_ids":[right_id],
            "mode":"lift","link_policy":"expand"}),
            Some((&revision, "project-remove")),
        );
        let removed = service
            .dispatch(editor.clone(), remove_request.clone())
            .await;
        assert!(removed.ok, "{:?}", removed.error);
        assert!(removed.receipt_id.is_some());
        revision = next_revision(removed.result.as_ref().unwrap(), &revision);
        let missing = service
            .dispatch(
                editor.clone(),
                project_request(
                    "projects.inspect",
                    json!({
                "projection":"entity","entity_id":right_id,"replace_snapshot":snapshot}),
                    None,
                ),
            )
            .await;
        assert!(!missing.ok);
        assert!(missing.receipt_id.is_none());
        assert_eq!(missing.error.unwrap().code, "OBJECT_NOT_FOUND");
        for (command, key, present) in [
            ("history.undo", "project-undo-remove", true),
            ("history.redo", "project-redo-remove", false),
            ("history.undo", "project-undo-again", true),
        ] {
            let changed = successful(
                service
                    .dispatch(
                        editor.clone(),
                        project_request(command, json!({}), Some((&revision, key))),
                    )
                    .await,
            );
            revision = next_revision(&changed, &revision);
            assert_eq!(changed["history"]["can_redo"], present);
            let inspected = service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({
                    "projection":"entity","entity_id":right_id,"replace_snapshot":snapshot}),
                        None,
                    ),
                )
                .await;
            assert!(inspected.receipt_id.is_none());
            if present {
                let inspected = successful(inspected);
                assert_eq!(inspected["project_revision"], revision);
                assert_eq!(inspected["entity"]["id"], right_id);
                assert_eq!(
                    inspected["entity"]["sequence_start"],
                    json!({"num":"3","den":"4"})
                );
                assert_eq!(inspected["entity"]["source_range"], right_source);
                assert_eq!(inspected["entity"]["duration"], right_duration);
                snapshot = inspected["snapshot_id"].as_str().unwrap().to_owned();
            } else {
                assert!(!inspected.ok);
                assert_eq!(inspected.error.unwrap().code, "OBJECT_NOT_FOUND");
            }
        }
        let branched = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "clips.move",
                        move_params,
                        Some((&revision, "project-branch-move")),
                    ),
                )
                .await,
        );
        revision = next_revision(&branched, &revision);
        assert_eq!(revision, "9");
        assert_eq!(branched["history"]["can_redo"], false);
        let no_redo = service
            .dispatch(
                editor.clone(),
                project_request(
                    "history.redo",
                    json!({}),
                    Some((&revision, "project-redo-cleared")),
                ),
            )
            .await;
        assert!(!no_redo.ok);
        assert!(no_redo.receipt_id.is_none());
        assert_eq!(no_redo.error.unwrap().code, "NOTHING_TO_REDO");
        let retry = service
            .dispatch(editor.clone(), remove_request.clone())
            .await;
        assert!(retry.ok, "{:?}", retry.error);
        assert_eq!(retry.receipt_id, removed.receipt_id);
        assert_eq!(retry.result, removed.result);
        let retained = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({
                    "projection":"entity","entity_id":right_id,"replace_snapshot":snapshot}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(retained["project_revision"], revision);
        assert_eq!(retained["entity"]["id"], right_id);
        assert_eq!(
            retained["entity"]["sequence_start"],
            json!({"num":"1","den":"1"})
        );
        assert_eq!(retained["entity"]["source_range"], right_source);
        assert_eq!(retained["entity"]["duration"], right_duration);

        // Restart must retain both current entities and the earlier accepted receipt.
        drop(service);
        let service = Service::open(root.path().to_owned(), None).await.unwrap();
        let editor = service.profile_context("project-editor").unwrap();
        assert_eq!(editor.principal, editor_principal);
        let restart_retry = service.dispatch(editor.clone(), remove_request).await;
        assert!(restart_retry.ok, "{:?}", restart_retry.error);
        assert_eq!(restart_retry.receipt_id, removed.receipt_id);
        assert_eq!(restart_retry.result, removed.result);
        let restarted = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({
                    "projection":"entity","entity_id":right_id}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(restarted["project_revision"], revision);
        assert_eq!(restarted["entity"], retained["entity"]);
        let restarted_summary = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "projects.inspect",
                        json!({"projection":"summary",
                    "revision":revision}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(restarted_summary["project_revision"], revision);
        assert_eq!(restarted_summary["history"]["can_redo"], false);
        let tracks = successful(
            service
                .dispatch(
                    editor.clone(),
                    project_request(
                        "sequences.inspect",
                        json!({
                    "sequence_id":sequence_id,"projection":"track_page","limit":1,
                    "revision":revision}),
                        None,
                    ),
                )
                .await,
        );
        assert_eq!(tracks["project_revision"], revision);
        assert_eq!(tracks["snapshot_id"], restarted_summary["snapshot_id"]);
        assert_eq!(tracks["items"].as_array().unwrap().len(), 1);
        assert!(tracks["next_cursor"].is_null());
        let discovered_track = tracks["items"][0]["id"].as_str().unwrap().to_owned();
        assert_eq!(discovered_track, track_id);
        assert_eq!(tracks["items"][0]["kind"], "video");
        let viewport = successful(
            service
                .dispatch(editor.clone(), project_request("sequences.inspect", json!({
                    "sequence_id":sequence_id,"projection":"viewport","track_ids":[discovered_track],
                    "range":{"start":{"num":"0","den":"1"},"end":{"num":"3","den":"1"}},
                    "limit":2,"revision":revision}), None))
                .await,
        );
        assert_eq!(viewport["project_revision"], revision);
        assert_eq!(viewport["snapshot_id"], tracks["snapshot_id"]);
        assert_eq!(viewport["items"].as_array().unwrap().len(), 2);
        assert!(viewport["next_cursor"].is_null());
        assert_eq!(viewport["items"][0]["id"], left_id);
        assert_eq!(viewport["items"][0]["track_id"], discovered_track);
        assert_eq!(
            viewport["items"][0]["sequence_start"],
            json!({"num":"0","den":"1"})
        );
        assert_eq!(
            viewport["items"][0]["duration"],
            json!({"num":"1","den":"2"})
        );
        assert_eq!(viewport["items"][1]["id"], right_id);
        assert_eq!(viewport["items"][1]["track_id"], discovered_track);
        assert_eq!(
            viewport["items"][1]["sequence_start"],
            json!({"num":"1","den":"1"})
        );
        assert_eq!(viewport["items"][1]["duration"], right_duration);
        assert!(viewport["items"][1].get("payload_json").is_none());
        let boundary_viewport = successful(
            service
                .dispatch(editor, project_request("sequences.inspect", json!({
                    "sequence_id":sequence_id,"projection":"viewport","track_ids":[discovered_track],
                    "range":{"start":{"num":"1","den":"2"},"end":{"num":"3","den":"1"}},
                    "limit":2,"revision":revision}), None))
                .await,
        );
        assert_eq!(boundary_viewport["project_revision"], revision);
        assert_eq!(boundary_viewport["snapshot_id"], viewport["snapshot_id"]);
        assert_eq!(boundary_viewport["items"].as_array().unwrap().len(), 1);
        assert_eq!(boundary_viewport["items"][0]["id"], right_id);
        // This fixture has no engine; a compiler must report that missing component.
        let render = project_request(
            "timeline.render",
            json!({"sequence_id":sequence_id,"revision":revision,
                "range":{"start":{"num":"0","den":"1"},
                    "end":{"num":"5","den":"2"}},
                "output":{"container":"matroska","video_codec":"ffv1",
                    "audio_codec":"pcm_s16le","audio":"silence",
                    "destination":{"kind":"download"}}}),
            None,
        );
        let render_request_id = render.request_id.clone();
        let reviewed = service.dispatch(service.owner(), render).await;
        assert!(!reviewed.ok);
        assert_eq!(
            reviewed.error.as_ref().unwrap().code,
            "COMPONENT_UNAVAILABLE",
            "TIMELINE_RENDER_COMPONENT_BOUNDARY_MISSING"
        );
        assert_eq!(reviewed.request_id, render_request_id);
        assert!(reviewed.receipt_id.is_none());
        assert!(reviewed.result.is_none());
    }
    #[tokio::test]
    async fn file_grants_and_object_rights_are_checked_independently() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.bin");
        std::fs::write(&source, b"unit fixture").unwrap();
        let service = Service::open(root.path().join("data"), None).await.unwrap();
        let owner = service.owner();
        let mut asset = Asset {
            source_object: None,
            display_name: String::new(),
            id: "owned-asset".into(),
            creator: owner.principal.clone(),
            identity: files::identity(&source, &CancellationToken::new()).unwrap(),
            probe: nw_domain::records::MediaProbe {
                probe_timeout: None,
                stream_details: Default::default(),
                streams: vec![],
                format: "unit-only".into(),
                container_duration: None,
                global_tags: Default::default(),
                chapters: json!([]),
                verification_scope: "authorization fixture only".into(),
            },
        };
        service.store.put("asset/owned-asset", &asset).unwrap();
        let scope = service
            .store
            .issue_scope(&owner.principal, nw_platform::epoch_seconds())
            .unwrap();
        let profile = json!({"name":"reader","expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,"allowed_command_ids":["assets.list","streams.clean"],"object_grants":[],"read_roots":[root.path().to_str().unwrap()],"write_roots":[root.path().to_str().unwrap()]});
        assert!(
            mutate(&service, &owner, &scope, "access.profiles.put", profile)
                .await
                .ok
        );
        let reader = service.profile_context("reader").unwrap();
        assert_eq!(
            service
                .dispatch(reader.clone(), Request::query("assets.list", json!({})))
                .await
                .result
                .unwrap()["items"],
            json!([])
        );
        let intent = nw_domain::mux::CleanIntent {
            audio_selection: nw_domain::mux::Selection {
                selector: nw_domain::mux::Selector::All,
                no_match: nw_domain::mux::NoMatch::SkipFile,
            },
            subtitle_selection: nw_domain::mux::Selection {
                selector: nw_domain::mux::Selector::All,
                no_match: nw_domain::mux::NoMatch::AllowEmpty,
            },
            audio_order: vec![],
            subtitle_order: vec![],
            stream_tag_patches: vec![],
            disposition_patches: vec![],
            metadata_patch: None,
            chapter_import: None,
            preservation: nw_domain::mux::Preservation::default(),
        };
        let params =
            json!({"asset_id":asset.id,"output":root.path().join("out.mkv"),"intent":intent});
        let denied = service
            .dispatch(
                reader.clone(),
                Request::query("streams.clean", params.clone()),
            )
            .await
            .error
            .unwrap();
        assert_eq!(denied.code, "OBJECT_NOT_FOUND");
        let mut missing = params.clone();
        missing["asset_id"] = json!("absent-asset");
        let absent = service
            .dispatch(reader.clone(), Request::query("streams.clean", missing))
            .await
            .error
            .unwrap();
        assert_eq!(
            serde_json::to_value(&denied).unwrap(),
            serde_json::to_value(&absent).unwrap(),
            "An object lookup must not disclose whether an unauthorized ID exists"
        );
        asset.creator = reader.principal.clone();
        service.store.put("asset/owned-asset", &asset).unwrap();
        assert!(mutate(&service, &owner, &scope, "access.profiles.put", json!({"name":"reader","expected_revision":1,"enabled":true,"mode":"operate","owned_object_access":true,"allowed_command_ids":["streams.clean"],"object_grants":[],"read_roots":[],"write_roots":[]})).await.ok);
        assert_eq!(
            service
                .dispatch(reader, Request::query("streams.clean", params))
                .await
                .error
                .unwrap()
                .code,
            "PATH_DENIED"
        );
    }
    #[tokio::test]
    async fn staging_and_proof_namespaces_are_not_general_media_paths() {
        let root = tempfile::tempdir().unwrap();
        let service = Service::open(root.path().join("data"), None).await.unwrap();
        let owner = service.owner();
        for name in [
            ".numera-job-fixture",
            ".numera-owned-fixture",
            ".NUMERA-PROOF-fixture",
        ] {
            let directory = root.path().join(name);
            std::fs::create_dir(&directory).unwrap();
            let source = directory.join("source.mkv");
            std::fs::write(&source, b"Owned namespace boundary fixture").unwrap();
            assert_eq!(
                service.path(&owner, &source, false).unwrap_err().code,
                "PATH_DENIED"
            );
            assert_eq!(
                service
                    .path(&owner, &directory.join("new.mkv"), true)
                    .unwrap_err()
                    .code,
                "PATH_DENIED"
            );
            assert_eq!(
                service
                    .path(&owner, &directory.join("absent.mkv"), false)
                    .unwrap_err()
                    .code,
                "PATH_DENIED"
            );
        }
        let ordinary = root.path().join("ordinary.mkv");
        std::fs::write(&ordinary, b"Ordinary file boundary fixture").unwrap();
        assert!(service.path(&owner, &ordinary, false).is_ok());
        assert!(
            service
                .path(&owner, &root.path().join("ordinary-output.mkv"), true)
                .is_ok()
        );
    }
    #[tokio::test]
    async fn reattachment_cannot_issue_for_a_replacement_profile_principal() {
        let root = tempfile::tempdir().unwrap();
        let service = Service::open(root.path().to_owned(), None).await.unwrap();
        let (first, context) = service
            .credential_for_origin_bound("agent", None, None)
            .unwrap();
        assert_eq!(
            service.authenticate(&first).unwrap().principal,
            context.principal
        );
        let mut profile: AccessProfile = service.store.get("profile/agent").unwrap().unwrap();
        profile.principal = Uuid::new_v4().to_string();
        profile.revision += 1;
        service.store.put("profile/agent", &profile).unwrap();
        let before = service
            .store
            .rows::<Credential>("credential/", 10000)
            .unwrap()
            .len();
        assert_eq!(
            service
                .credential_for_origin_bound("agent", None, Some(&context.principal))
                .unwrap_err()
                .code,
            "PRINCIPAL_CHANGED"
        );
        assert_eq!(
            service
                .store
                .rows::<Credential>("credential/", 10000)
                .unwrap()
                .len(),
            before
        );
        assert!(service.authenticate(&first).is_err());
    }
    #[tokio::test]
    async fn public_credentials_are_bound_to_origin_and_owner_epoch() {
        let root = tempfile::tempdir().unwrap();
        let first = Service::open(root.path().to_owned(), None).await.unwrap();
        let token = first
            .credential_for_origin("agent", Some("http://127.0.0.1:1578".into()))
            .unwrap();
        let principal = first
            .authenticate_at(&token, Some("http://127.0.0.1:1578"), true)
            .unwrap()
            .principal;
        assert!(first.authenticate(&token).is_err());
        assert!(
            first
                .authenticate_at(&token, Some("http://127.0.0.1:1579"), true)
                .is_err()
        );
        let context = first.profile_context("agent").unwrap();
        assert!(first.release_private_credential(&token, &context).is_err());
        let private = first.credential("agent").unwrap();
        let survivor = first.credential("agent").unwrap();
        assert!(
            first
                .release_private_credential(&private, &first.owner())
                .is_err()
        );
        assert!(
            first
                .release_private_credential(&private, &first.profile_context("browser").unwrap(),)
                .is_err()
        );
        assert!(first.authenticate(&private).is_ok());
        let mut mismatched_profile = context.clone();
        mismatched_profile.profile = Some("browser".into());
        assert!(
            first
                .release_private_credential(&private, &mismatched_profile)
                .is_err()
        );
        assert!(first.authenticate(&private).is_ok());
        first
            .release_private_credential(&private, &context)
            .unwrap();
        assert!(first.authenticate(&private).is_err());
        assert!(
            first
                .release_private_credential(&private, &context)
                .is_err()
        );
        assert!(first.authenticate(&survivor).is_ok());
        drop(first);
        let second = Service::open(root.path().to_owned(), None).await.unwrap();
        assert_eq!(
            second.profile_context("agent").unwrap().principal,
            principal
        );
        assert!(
            second
                .authenticate_at(&token, Some("http://127.0.0.1:1578"), true)
                .is_err()
        );
        assert!(
            second
                .release_private_credential(&survivor, &context)
                .is_err()
        );
        let current = second.credential("agent").unwrap();
        second
            .release_private_credential(&current, &context)
            .unwrap();
        assert!(second.authenticate(&current).is_err());
    }
    #[tokio::test]
    async fn broad_owner_authority_cannot_publish_media_into_component_namespaces() {
        let root = tempfile::tempdir().unwrap();
        let programs = root.path().join("programs");
        std::fs::create_dir(&programs).unwrap();
        let a = programs.join("ffmpeg");
        let b = programs.join("ffprobe");
        std::fs::write(&a, b"unexecuted path-policy fixture").unwrap();
        std::fs::write(&b, b"unexecuted path-policy fixture").unwrap();
        let service = Service::open(root.path().join("data"), Some((a, b)))
            .await
            .unwrap();
        assert_eq!(
            service
                .path(
                    &service.owner(),
                    &programs.join("untrusted-output.mkv"),
                    true
                )
                .unwrap_err()
                .code,
            "PATH_DENIED"
        );
        assert!(
            service
                .path(
                    &service.owner(),
                    &std::fs::canonicalize(root.path().join("data/exports"))
                        .unwrap()
                        .join("allowed.mkv"),
                    true
                )
                .is_ok()
        );
        assert!(!programs.join("untrusted-output.mkv").exists());
    }
}
