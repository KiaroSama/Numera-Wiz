//! Apply owner responses to the matching pending workspace action.
use super::*;
use nw_domain::records::JobState;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptedJob {
    job_id: String,
    state: JobState,
}

fn require_receipt(receipt: Option<&str>, action: &str) -> Result<(), String> {
    let receipt = receipt.ok_or_else(|| format!("{action} receipt is missing"))?;
    nw_domain::projects::validate_id(receipt).map_err(|_| format!("{action} receipt is invalid"))
}

pub(super) fn accepted_job(result: Value, receipt: Option<&str>) -> Result<String, String> {
    require_receipt(receipt, "Accepted job")?;
    let job: AcceptedJob =
        serde_json::from_value(result).map_err(|error| format!("Invalid accepted job: {error}"))?;
    if job.job_id.is_empty()
        || job.job_id.len() > 128
        || !job
            .job_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return Err("Accepted job identity is invalid".into());
    }
    if job.state != JobState::Queued {
        return Err("Accepted job must report its queued state".into());
    }
    Ok(job.job_id)
}

fn reviewed_job_submission(action: Action) -> bool {
    matches!(
        action,
        Action::Submit
            | Action::Project(projects::ProjectAction {
                phase: projects::Phase::ExportSubmit,
                ..
            })
    )
}

fn project_mutation(action: Action) -> bool {
    matches!(
        action,
        Action::Project(projects::ProjectAction {
            phase: projects::Phase::Create | projects::Phase::Mutation,
            ..
        })
    )
}

fn valid_scope(result: &Value) -> Option<String> {
    let token = result["replay_scope"].as_str()?;
    if token.len() > 2048 {
        return None;
    }
    let (payload, signature) = token.split_once('.')?;
    let encoded = |part: &str| {
        let alphabet = part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte));
        let tail = part.as_bytes().last().copied().unwrap_or_default();
        alphabet
            && match part.len() % 4 {
                0 => true,
                2 => b"AQgw".contains(&tail),
                3 => b"AEIMQUYcgkosw048".contains(&tail),
                _ => false,
            }
    };
    if payload.len() < 2 || signature.len() != 43 || !encoded(payload) || !encoded(signature) {
        return None;
    }
    // The signed token remains opaque. Only the owner verifies authority/signature.
    Some(token.into())
}

impl WizApp {
    pub(super) fn receive(&mut self, ctx: &egui::Context) {
        let received = self.inbox.lock().ok().and_then(|mut slot| slot.take());
        let Some(received) = received else {
            return;
        };
        if let Some(id) = &received.request_id {
            if !self.pending.as_ref().is_some_and(|pending| {
                pending.request.request_id == *id && pending.action == received.action
            }) {
                return;
            }
            #[cfg(any(target_arch = "wasm32", test))]
            if self.obsolete_program_response(received.action) {
                self.waiting = false;
                self.pending = None;
                return;
            }
            if received.action == Action::CommandCredential {
                self.waiting = false;
                self.pending = None;
                self.error = self
                    .command_workspace
                    .accept_credential_result(id, received.response)
                    .err();
                return;
            }
            if received
                .response
                .as_ref()
                .is_ok_and(|response| response.request_id != *id)
            {
                self.waiting = false;
                self.error = Some(
                    "Owner response correlation changed. Retry retains the captured request."
                        .into(),
                );
                return;
            }
        } else {
            let current = match received.action {
                Action::Intake => {
                    self.waiting
                        && !self.projects.active
                        && !self.command_workspace.open
                        && self.deferred.is_none()
                }
                Action::ProjectImportIntake(generation) => {
                    self.project_import_intake_current(generation)
                }
                _ => false,
            };
            if !current || self.pending.is_some() {
                return;
            }
        }
        self.waiting = false;
        let response = match received.response {
            Ok(response) => response,
            Err(error) => {
                self.error = Some(error);
                self.folder_request_failed(received.action);
                self.status = if matches!(
                    received.action,
                    Action::Intake | Action::ProjectImportIntake(_)
                ) {
                    "File intake did not finish. Select the file to try again.".into()
                } else {
                    "Connection interrupted. Retry retains the original request identity.".into()
                };
                return;
            }
        };
        if !response.ok && response.error.is_none() {
            self.error =
                Some("Invalid owner error acknowledgement; retry the captured request.".into());
            return;
        }
        if !response.ok {
            let completed = self.pending.take();
            if let (Action::Project(action), Some(error), Some(completed)) =
                (received.action, response.error.as_ref(), completed.as_ref())
            {
                match self.recover_project_selection(action, &completed.request, error, ctx) {
                    Ok(true) => {
                        self.deferred = None;
                        return;
                    }
                    Ok(false) => {}
                    Err(error) => {
                        self.project_request_failed(received.action);
                        self.deferred = None;
                        self.error = Some(format!("Project selection recovery failed: {error}"));
                        return;
                    }
                }
            }
            self.project_request_failed(received.action);
            if let Some(error) = response.error {
                if error.code == "SNAPSHOT_EXPIRED" {
                    match received.action {
                        Action::Assets => {
                            self.assets.clear();
                            self.assets_cursor = None;
                            self.assets_snapshot = None;
                        }
                        Action::BatchHistory => {
                            self.batch_history_expired();
                        }
                        Action::Jobs => {
                            self.jobs.clear();
                            self.jobs_cursor = None;
                            self.jobs_snapshot = None;
                        }
                        _ => {}
                    }
                    self.status =
                        "Inventory snapshot expired. Refresh to load a coherent page.".into();
                }
                if error.code == "REPLAY_SCOPE_EXPIRED" || error.code == "REPLAY_SCOPE_INVALID" {
                    self.scope = None;
                }
                self.error = Some(format!("{}: {}", error.code, error.message));
            }
            self.deferred = None;
            self.folder_request_failed(received.action);
            return;
        }
        if matches!(received.action, Action::Scope) {
            let token = response.result.as_ref().and_then(valid_scope);
            let coherent = response.receipt_id.is_none() && response.error.is_none();
            let Some(token) = token.filter(|_| coherent) else {
                self.error=Some("Invalid owner replay scope. The captured intent is retained; retry the same bootstrap request.".into());
                return;
            };
            self.scope = Some(token.clone());
            self.pending = None;
            if let Some(mut intent) = self.deferred.take() {
                intent.request.replay_scope = Some(token);
                self.dispatch(intent.request, intent.action, ctx);
            } else {
                self.error = Some(
                    "Scope arrived without a captured intent; no mutation was dispatched.".into(),
                );
            }
            return;
        }
        let completed = self.pending.take();
        let receipt = response.receipt_id.clone();
        let result = response.result.unwrap_or(Value::Null);
        let parsed: Result<(), String> = (|| {
            if response.error.is_some()
                && (reviewed_job_submission(received.action)
                    || project_mutation(received.action)
                    || matches!(received.action, Action::BatchSubmit | Action::Register))
            {
                return Err("Acceptance acknowledgement also reports an error".into());
            }
            match received.action {
                Action::Project(action) => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Project response has no captured request")?
                        .request;
                    self.receive_project(action, result, request, receipt.as_deref(), ctx)?;
                }
                Action::CommandCatalog => self.command_workspace.accept_catalog(result)?,
                Action::AssetPresets => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Asset view preset response has no captured request")?
                        .request;
                    self.receive_asset_presets(result, receipt.as_deref(), request, ctx)?;
                }
                Action::ShortcutMap => self.projects.shortcuts.accept(
                    result,
                    receipt.as_deref(),
                    completed.as_ref().is_some_and(|pending| {
                        pending.request.command.id == nw_domain::shortcuts::UPDATE
                    }),
                )?,
                Action::CommandSchema => self.command_workspace.accept_schema(result)?,
                Action::CommandCredential => {
                    return Err("Credential delivery must use its private response".into());
                }
                Action::CommandOutput => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Command response has no captured request")?
                        .request;
                    let durable = request.idempotency_key.is_some();
                    if durable && response.error.is_some() {
                        return Err("Command write acknowledgement also reports an error".into());
                    }
                    if durable && receipt.is_none() {
                        return Err("Command write acknowledgement is missing its receipt".into());
                    }
                    if let Some(project) = request.project.as_ref()
                        && project.expected_revision.is_some()
                    {
                        self.mark_project_command_stale(&project.id);
                    }
                    self.command_workspace
                        .accept_result(request, result, receipt.as_deref());
                }
                Action::ProbePath => {
                    let path = completed
                        .as_ref()
                        .and_then(|pending| pending.request.params["path"].as_str())
                        .ok_or("Probe response has no captured input path")?;
                    self.source_probe = Some(SourceProbe {
                        path: path.into(),
                        report: serde_json::to_string_pretty(&result)
                            .map_err(|error| error.to_string())?,
                    });
                }
                Action::SceneCandidates => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Scene response has no captured request")?
                        .request;
                    self.receive_scenes(result, request)?;
                }
                Action::ProjectSceneCandidates(generation) => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Scene response has no captured request")?
                        .request;
                    self.receive_project_scenes(generation, result, request)?;
                }
                Action::ProjectNote => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Project note has no captured request")?
                        .request;
                    self.receive_project_note(result, request)?;
                }
                Action::ProjectAssetLog => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Asset log has no captured request")?
                        .request;
                    self.receive_project_asset_log(result, request)?;
                }
                Action::PresentationEvents => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Event result has no captured request")?
                        .request;
                    self.accept_presentation_events(result, request)?;
                }
                Action::Assets => {
                    let page: SnapshotPage<AssetSummary> =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    self.assets = page.items;
                    self.assets_cursor = page.next_cursor;
                    self.assets_snapshot = Some(page.snapshot_id);
                }
                Action::Asset => {
                    let asset: Asset =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    self.select_asset(&asset, ctx);
                }
                Action::Intake => {
                    if response.request_id != "intake" {
                        return Err("File intake returned an unexpected acknowledgement".into());
                    }
                    // The picker already passed the focus guard when it started.
                    if let Some(request) = self.new_request("assets.register", result, None) {
                        self.dispatch_mutation(request, Action::Register, ctx);
                    }
                }
                Action::ProjectImportIntake(_) => {
                    self.receive_project_import_intake(result, receipt.as_deref())?;
                }
                Action::Output(generation) => {
                    if generation == self.generation {
                        self.output = result["output"]
                            .as_str()
                            .ok_or("Output suggestion missing")?
                            .into();
                        self.changed();
                    }
                }
                Action::Register => {
                    require_receipt(receipt.as_deref(), "Registration")?;
                    let asset: Asset =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    self.select_asset(&asset, ctx);
                    self.assets.retain(|old| old.id != asset.id);
                    if self.assets.len() < 128 {
                        self.assets.push(AssetSummary::from(&asset));
                    }
                    self.status = "Media registered. Review stream selection and output.".into();
                }
                Action::Scope => {
                    return Err("Scope continuation was not validated".into());
                }
                Action::Plan(generation) => {
                    let plan: PlanReview =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    if generation == self.generation {
                        self.plan = Some(Arc::new(plan));
                        self.status = "Plan ready for review. No media job has started.".into();
                    } else {
                        self.status =
                            "Controls changed while planning. Review a fresh plan.".into();
                    }
                }
                Action::Submit => {
                    let job = accepted_job(result, receipt.as_deref())?;
                    self.status = format!("Job accepted: {job}");
                    self.plan = None;
                    self.last_jobs = Instant::now() - Duration::from_secs(2);
                }
                Action::Jobs => {
                    let page: SnapshotPage<Value> =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    self.jobs = page
                        .items
                        .into_iter()
                        .map(jobs::JobRow::decode)
                        .collect::<Result<_, _>>()?;
                    self.jobs_cursor = page.next_cursor;
                    self.jobs_snapshot = Some(page.snapshot_id);
                    self.last_jobs = Instant::now();
                }
                Action::Cancel => {
                    self.status =
                        "Cancellation result recorded; publication state remains authoritative."
                            .into();
                    self.last_jobs = Instant::now() - Duration::from_secs(2);
                }
                Action::ArtifactManifest => {
                    #[cfg(target_arch = "wasm32")]
                    {
                        self.focus_artifact_save = true;
                    }
                    self.artifact_manifest =
                        Some(serde_json::from_value(result).map_err(|error| error.to_string())?);
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        self.save_destination.clear();
                        ctx.memory_mut(|memory| {
                            memory.request_focus(egui::Id::unique("artifact-save-destination"))
                        });
                    }
                }
                Action::SelectionReport(generation) => {
                    if generation == self.generation {
                        self.selection_report = Some(Arc::new(
                            serde_json::from_value(result).map_err(|error| error.to_string())?,
                        ));
                        self.report_page = 0;
                    }
                }
                Action::BatchSubmit => {
                    require_receipt(receipt.as_deref(), "Batch acceptance")?;
                    self.receive_batch(received.action, result)?;
                }
                Action::BatchOutput(_, _)
                | Action::BatchPlan(_)
                | Action::BatchInspect
                | Action::BatchCancel
                | Action::BatchHistory => {
                    self.receive_batch(received.action, result)?;
                }
                Action::FolderRegister
                | Action::FolderInspect
                | Action::FolderOpenAsset
                | Action::FolderBatchAsset => {
                    self.receive_folder(received.action, result, ctx)?;
                }
                Action::FolderBatchPlan(generation) => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Folder batch review has no captured request")?
                        .request;
                    self.receive_folder_batch_plan(generation, request, result)?;
                }
                Action::Inspect => {
                    if let Some(ver) = result.get("version").and_then(|v| v.as_str()) {
                        self.ffmpeg_status_text = ver.to_owned();
                    } else if result.get("available") == Some(&serde_json::Value::Bool(false)) {
                        self.ffmpeg_status_text =
                            "FFmpeg not found — configure a custom path below.".into();
                    }
                    self.inspect =
                        serde_json::to_string_pretty(&result).map_err(|error| error.to_string())?;
                }
                Action::Capabilities => {
                    let report: nw_domain::capabilities::CapabilityReport =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    if let Some(gpu) = &report.gpu_acceleration {
                        self.gpu_ui.accept_status(gpu.clone());
                    }
                    self.capability_report = Some(report);
                }
                Action::GpuStatus => {
                    let report: nw_domain::gpu_accel::GpuStatusReport =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    self.gpu_ui.accept_status(report);
                }
                Action::GpuBenchmark => {
                    let report: nw_domain::gpu_accel::GpuBenchmarkReport =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    self.gpu_ui.benchmark = Some(report);
                }
                Action::PreferencesGet => {
                    let mut prefs: nw_domain::preferences::StudioPreferences =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    prefs.clamp();
                    self.prefs = prefs;
                    self.apply_preferences_visuals_only(ctx);
                }
                Action::PreferencesSet => {
                    self.status = "Preferences saved".into();
                }
                Action::ImportConfig(generation) => {
                    if generation == self.config_import.generation {
                        self.config_import.report = Some(result);
                    }
                }
                Action::SourcePreview => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Source preview response has no captured request")?
                        .request;
                    self.accept_source_preview(request, result, ctx)?;
                }
                Action::ContactSheet => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Contact sheet response has no captured request")?
                        .request;
                    self.accept_source_contact_sheet(request, result, receipt.as_deref())?;
                }
                Action::CoverExtract => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Cover response has no captured request")?
                        .request;
                    self.accept_asset_cover(request, result, receipt.as_deref())?;
                }
                #[cfg(target_arch = "wasm32")]
                Action::SourceSegment => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Browser preview has no captured request")?
                        .request;
                    self.accept_source_segment(result, request)?;
                }
                Action::VolumeMeasurement => {
                    let measurement: VolumeMeasurement =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    if self.selected_asset().is_some_and(|asset| {
                        asset.id == measurement.asset_id
                            && asset.identity.sha256 == measurement.source_sha256
                    }) {
                        self.volume_measurement = Some(measurement);
                    }
                }
                Action::LoudnessMeasurement => {
                    let measurement: LoudnessMeasurement =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    if self.selected_asset().is_some_and(|asset| {
                        asset.id == measurement.asset_id
                            && asset.identity.sha256 == measurement.source_sha256
                    }) {
                        self.loudness_measurement = Some(measurement);
                    }
                }
                Action::CompareAudio => {
                    let report: AudioTrackReport =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    if self.selected_asset().is_some_and(|asset| {
                        asset.id == report.asset_id && asset.identity.sha256 == report.source_sha256
                    }) {
                        self.audio_track_report = Some(report);
                    }
                }
                Action::CompareVideo => self.accept_reference_result(result)?,
                Action::StreamObservations => self.accept_stream_observations(result)?,
                Action::VideoRangeEstimate => self.accept_original_range_estimate(result)?,
                Action::VideoSignalInspect => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Video declarations have no captured request")?
                        .request;
                    self.accept_declared_video(request, result, receipt.as_deref())?;
                }
                Action::WaveCues => {
                    let cues: nw_domain::chapters::WaveCueInventory =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    if self.selected_asset().is_some_and(|asset| {
                        asset.id == cues.asset_id && asset.identity.sha256 == cues.source_sha256
                    }) {
                        self.wave_cues = Some(cues);
                    }
                }
                Action::ChapterExchange => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Chapter response has no captured request")?
                        .request;
                    self.accept_chapter_exchange(request, result, receipt.as_deref())?;
                }
                Action::InventoryReport => {
                    let request = &completed
                        .as_ref()
                        .ok_or("Media report has no captured request")?
                        .request;
                    self.accept_inventory_report(request, result, receipt.as_deref())?;
                }
                Action::AleDocument => {
                    let request = &completed
                        .as_ref()
                        .ok_or("ALE response has no captured request")?
                        .request;
                    self.accept_ale(request, result, receipt.as_deref())?;
                }
                Action::ClearCapabilities => {
                    let cleared: nw_domain::capabilities::ClearResult =
                        serde_json::from_value(result).map_err(|error| error.to_string())?;
                    self.capability_report = None;
                    self.status = if cleared.cleared {
                        "Capability cache cleared."
                    } else {
                        "No matching capability cache entry."
                    }
                    .into();
                }
            }
            Ok(())
        })();
        if let Err(error) = parsed {
            self.error = Some(format!("Invalid owner response: {error}"));
            self.project_request_failed(received.action);
            self.folder_request_failed(received.action);
            if project_mutation(received.action) {
                self.pending = completed;
                self.projects.terminal_failure = false;
                self.status="Mutation acknowledgement is incomplete. Retry the exact captured intent before navigating.".into();
            } else if (reviewed_job_submission(received.action)
                || matches!(
                    received.action,
                    Action::CommandOutput
                        | Action::AssetPresets
                        | Action::BatchSubmit
                        | Action::Register
                ))
                && completed
                    .as_ref()
                    .is_some_and(|pending| pending.request.idempotency_key.is_some())
            {
                self.pending = completed;
                if received.action == Action::BatchSubmit {
                    self.status =
                        "Batch acceptance is unconfirmed. Retry the captured request.".into();
                } else if reviewed_job_submission(received.action) {
                    self.status =
                        "Job acceptance is unconfirmed. Retry the captured request.".into();
                } else if received.action == Action::Register {
                    self.status = "Registration is unconfirmed. Retry the captured request.".into();
                }
            }
            return;
        }
        if matches!(received.action, Action::FolderRegister) {
            self.refresh_assets(ctx);
        } else if matches!(
            received.action,
            Action::Submit | Action::Cancel | Action::Assets
        ) {
            self.refresh_jobs(ctx);
        }
    }
}
