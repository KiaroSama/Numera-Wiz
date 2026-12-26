//! The owner is the sole command authority, durable acceptor and scheduler.
const LOG_TARGET: &str = module_path!();
mod artifacts;
mod asset_presets;
mod batches;
mod binary_interchange;
mod bootstrap;
mod configured_audio;
mod job_records;
mod legacy_jobs;
mod maintenance;
mod mandate;
mod media;
mod media_jobs;
mod media_preparation;
mod nvidia;
mod owner_access;
mod path_authority;
mod presentation_events;
mod scheduler;
mod startup;
mod viewport_sessions;
pub use artifacts::ArtifactTransfer;
pub use owner_access::ArtifactFrameGrant;
mod clock;
mod command_routes;
use command_routes::DispatchInput;
mod folders;
mod project_authorization;
mod projects;
mod read_model;
mod registered_inventory;
mod review_views;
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
    collections::{BTreeSet, HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};
use tokio::sync::{Notify, Semaphore, broadcast};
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
struct ConfiguredEngine {
    engine: Engine,
    code_roots: [PathBuf; 2],
}

pub struct Service {
    pub store: Arc<Store>,
    pub epoch: String,
    engine: std::sync::OnceLock<ConfiguredEngine>,
    deferred_engine_paths: Option<(PathBuf, PathBuf)>,
    root: PathBuf,
    application_code_root: PathBuf,
    mutation: Mutex<()>,
    program_project_generation: AtomicU64,
    maintenance: std::sync::RwLock<()>,
    root_lease: Arc<nw_store::generations::RootLease>,
    credentials: Mutex<Arc<()>>,
    snapshots: Mutex<read_model::Snapshots>,
    viewports: Mutex<viewport_sessions::Sessions>,
    project_writers: Mutex<HashMap<String, nw_platform::project_lease::ProjectWriterLease>>,
    clock: clock::SessionClock,
    origins: Mutex<HashMap<String, u64>>,
    requests: Arc<Semaphore>,
    heavy: Arc<Semaphore>,
    batch_preflights: Arc<Semaphore>,
    transfers: Arc<Semaphore>,
    artifact_manifests: Semaphore,
    browser_segments: Mutex<HashMap<String, media::BrowserSegmentLease>>,
    program_monitors: Mutex<HashMap<Uuid, media::browser_segment::ProgramMonitorLease>>,
    browser_captures: Arc<Semaphore>,
    native_preview_slot: Arc<Semaphore>,
    native_preview_generation: AtomicU64,
    native_preview: Mutex<Option<Arc<media::native_preview::Session>>>,
    frame_cache: media::FrameCache,
    preferences: Mutex<nw_domain::preferences::StudioPreferences>,
    pending: Arc<AtomicUsize>,
    dispatcher: tokio::sync::mpsc::Sender<String>,
    dispatcher_receiver: Mutex<Option<scheduler::RetainedDispatcher>>,
    dispatcher_ready: std::sync::atomic::AtomicBool,
    uploads_recovered: std::sync::atomic::AtomicBool,
    dispatch_recovery_generation: AtomicU64,
    dispatch_recovery_wake: Arc<Notify>,
    #[cfg(test)]
    dispatch_faults: AtomicU64,
    execution_quarantined: Arc<std::sync::atomic::AtomicBool>,
    cold_custody_recovered: Arc<std::sync::atomic::AtomicBool>,
    execution_admission: Arc<tokio::sync::Mutex<()>>,
    cancellations: Mutex<HashMap<String, CancellationToken>>,
    media_settlements: Mutex<VecDeque<Arc<scheduler::JoinedMediaSettlement>>>,
    events: broadcast::Sender<String>,
    presentation_events: Mutex<presentation_events::Journal>,
    mandate: Mutex<Option<Box<mandate::MandateRuntime>>>,
    #[cfg(test)]
    preflight_hook: Mutex<Option<PreflightHook>>,
    #[cfg(test)]
    request_mutation_wait_hook: Mutex<Option<PreflightHook>>,
    #[cfg(test)]
    catalog_hook: Mutex<Option<read_model::CatalogHook>>,
}
pub use media::browser_segment::{
    BrowserProgramMonitorCapture, BrowserProgramTransfer, BrowserSegmentDelivery,
};
pub use media::native_preview::{NativePreviewTrack, NativePreviewTransfer};

fn lock_error() -> DomainError {
    DomainError::new("INTERNAL_ERROR", "Owner state lock was poisoned")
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
    pub async fn dispatch(self: &Arc<Self>, context: Context, request: Request) -> Response {
        Box::pin(self.dispatch_cancel(context, request, CancellationToken::new())).await
    }
    pub async fn dispatch_cancel(
        self: &Arc<Self>,
        context: Context,
        request: Request,
        cancellation: CancellationToken,
    ) -> Response {
        let id = request.request_id.clone();
        let operation = request.command.id.clone();
        let selection_digest = if operation == "projects.inspect"
            && request.params["projection"] == "entity"
            && request.params["include_adjacent"] == true
        {
            request.params["entity_id"]
                .as_str()
                .filter(|id| nw_domain::projects::validate_id(id).is_ok())
                .map(|id| nw_domain::projects::hash(id.as_bytes()))
        } else {
            None
        };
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
            // Wake the owner after dispatch_sync releases the admission and mutation guards.
            if resumes_maintenance
                && result.as_ref().is_ok_and(|response| response.ok)
                && service.dispatcher_ready.load(Ordering::Acquire)
                && service.dispatcher_receiver.lock().is_ok_and(|receiver| {
                    receiver
                        .as_ref()
                        .is_some_and(|retained| !retained.records_recovered)
                })
            {
                service.request_dispatch_recovery();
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
        if let Some(entity_sha256) = selection_digest
            && response
                .error
                .as_ref()
                .is_some_and(|error| error.code == "OBJECT_NOT_FOUND")
        {
            tracing::info!(request_id=%id, %entity_sha256, "project.selection.missing");
        }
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
        let descriptor = commands::descriptor(&request.command.id)
            .ok_or_else(|| DomainError::new("UNKNOWN_COMMAND", "Unregistered command"))?;
        let durable = matches!(descriptor.state_class, StateClass::DurableMutation);
        let guard = if durable || matches!(descriptor.state_class, StateClass::Bootstrap) {
            #[cfg(test)]
            if let Some(reached) = self
                .request_mutation_wait_hook
                .lock()
                .map_err(|_| lock_error())?
                .take()
            {
                assert!(matches!(
                    self.mutation.try_lock(),
                    Err(std::sync::TryLockError::WouldBlock)
                ));
                reached();
            }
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
                self.snapshots
                    .lock()
                    .map_err(|_| lock_error())?
                    .clear_project_reads();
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
        if let Err(error) = self.require_fresh_execution()
            && [
                "jobs.submit",
                "jobs.plan",
                "batches.submit",
                "timeline.render",
                "timeline.render_mixed",
                nw_domain::projects::mix_peak::COMMAND,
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
                nw_domain::contact_sheet::COMMAND,
                nw_domain::cover_extract::COMMAND,
                nw_domain::cover_add::COMMAND,
                nw_domain::cover_edit::REMOVE,
                nw_domain::cover_edit::REPLACE,
                nw_domain::scene_analysis::COMMAND,
                "media.analyze.audio_tracks",
                nw_domain::projects::frame_match::COMMAND,
                nw_domain::projects::reverse_match::COMMAND,
                nw_domain::projects::source_availability::COMMAND,
                "media.preview_frame",
                nw_domain::preview::OBSERVE_COMMAND,
                "previews.source_segment",
                nw_domain::preview::PROGRAM_SEGMENT_COMMAND,
                "capabilities.refresh",
                nw_domain::gpu_accel::STATUS_COMMAND,
                nw_domain::gpu_accel::CONFIGURE_COMMAND,
                nw_domain::gpu_accel::BENCHMARK_COMMAND,
                nw_domain::formats::LIST_COMMAND,
                nw_domain::preferences::GET_COMMAND,
                nw_domain::preferences::SET_COMMAND,
                nw_domain::donor_tools::QUICK_PLAN_COMMAND,
                nw_domain::donor_tools::COMPOSITE_PLAN_COMMAND,
                nw_domain::donor_tools::SPLIT_PLAN_COMMAND,
                nw_domain::donor_tools::SMART_NAME_COMMAND,
                nw_domain::donor_tools::FFMPEG_STATUS_COMMAND,
                nw_domain::donor_tools::FFMPEG_SET_PATH_COMMAND,
                nw_domain::donor_tools::STORAGE_GET_COMMAND,
                nw_domain::donor_tools::STORAGE_SET_COMMAND,
                nw_domain::effect_catalog::LIST_COMMAND,
                nw_domain::effect_catalog::INSPECT_COMMAND,
                nw_domain::effect_catalog::PLAN_COMMAND,
                nw_domain::effect_catalog::APPLY_COMMAND,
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
            return Err(error);
        }
        let runtime = tokio::runtime::Handle::current();
        let params = request.params.clone();
        self.project_commands(DispatchInput {
            context,
            request,
            cancellation,
            guard,
            policy,
            now,
            runtime,
            params,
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
mod runtime_coverage_tests;

#[cfg(test)]
mod tests {
    mod authorization;
    mod credentials;
    mod fixtures;
    mod request_acceptance;

    use fixtures::mutate;
    pub(super) use fixtures::preflight_fixture;

    #[tokio::test]
    async fn disabled_deadlines_require_owner_at_review_and_submission() {
        request_acceptance::disabled_deadlines_require_owner_at_review_and_submission().await;
    }

    #[tokio::test]
    async fn parameter_errors_obey_the_result_budget_as_well_as_successful_queries() {
        request_acceptance::parameter_errors_obey_the_result_budget_as_well_as_successful_queries()
            .await;
    }

    #[tokio::test]
    async fn selection_report_requires_current_asset_and_path_rights_and_rejects_mixed_disclosure()
    {
        authorization::selection_report_requires_current_asset_and_path_rights_and_rejects_mixed_disclosure().await;
    }

    #[tokio::test]
    async fn captured_managed_purpose_cannot_be_delegated_or_borrow_creator_rights() {
        authorization::captured_managed_purpose_cannot_be_delegated_or_borrow_creator_rights()
            .await;
    }

    #[tokio::test]
    async fn reviewed_native_rights_revalidate_current_roots_without_rehashing_audit() {
        super::media::native_preview::exercise_live_preview_deadline().await;
        super::media::review_deadline::exercise_media_review_deadline().await;
        authorization::reviewed_native_rights_revalidate_current_roots_without_rehashing_audit()
            .await;
    }

    #[tokio::test]
    async fn raw_plan_compatibility_errors_are_not_disclosed_before_object_authority() {
        authorization::raw_plan_compatibility_errors_are_not_disclosed_before_object_authority()
            .await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn output_directory_replacement_during_preflight_cannot_accept_a_job() {
        request_acceptance::output_directory_replacement_during_preflight_cannot_accept_a_job()
            .await;
    }

    #[tokio::test]
    async fn policy_revocation_is_not_held_behind_expensive_preflight() {
        request_acceptance::policy_revocation_is_not_held_behind_expensive_preflight().await;
    }

    #[tokio::test]
    async fn a_receipt_accepted_during_preflight_wins_over_its_later_source_failure() {
        request_acceptance::a_receipt_accepted_during_preflight_wins_over_its_later_source_failure(
        )
        .await;
    }

    #[tokio::test]
    async fn delegated_metadata_read_hides_native_paths_and_does_not_grant_submit_or_control() {
        authorization::delegated_metadata_read_hides_native_paths_and_does_not_grant_submit_or_control().await;
    }

    #[tokio::test]
    async fn an_oversized_plan_response_does_not_fill_retained_plan_history() {
        request_acceptance::an_oversized_plan_response_does_not_fill_retained_plan_history().await;
    }

    #[tokio::test]
    async fn a_waiting_request_cannot_accept_a_profile_snapshot_from_before_revocation() {
        request_acceptance::a_waiting_request_cannot_accept_a_profile_snapshot_from_before_revocation().await;
    }

    #[tokio::test]
    async fn profile_replay_precedes_current_revision_and_revocation_invalidates_credentials() {
        credentials::profile_replay_precedes_current_revision_and_revocation_invalidates_credentials().await;
    }

    #[tokio::test]
    async fn file_grants_and_object_rights_are_checked_independently() {
        authorization::file_grants_and_object_rights_are_checked_independently().await;
    }

    #[tokio::test]
    async fn staging_and_proof_namespaces_are_not_general_media_paths() {
        authorization::staging_and_proof_namespaces_are_not_general_media_paths().await;
    }

    #[tokio::test]
    async fn reattachment_cannot_issue_for_a_replacement_profile_principal() {
        credentials::reattachment_cannot_issue_for_a_replacement_profile_principal().await;
    }

    #[tokio::test]
    async fn public_credentials_are_bound_to_origin_and_owner_epoch() {
        credentials::public_credentials_are_bound_to_origin_and_owner_epoch().await;
    }

    #[tokio::test]
    async fn broad_owner_authority_cannot_publish_media_into_component_namespaces() {
        authorization::broad_owner_authority_cannot_publish_media_into_component_namespaces().await;
    }
}
