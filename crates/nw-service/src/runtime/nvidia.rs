//! Local-owner review and restart boundaries for required NVIDIA routes.
use super::*;
use nw_domain::avc_export::{Encode, EncodeInput, NvencProfile, NvidiaBinding, NvidiaDeviceId};

#[cfg(test)]
mod recovery_cases;

pub(super) fn required_device(plan: &Plan) -> Option<&NvidiaDeviceId> {
    plan.required_nvidia_encode().map(|(device, _)| device)
}

fn unavailable_submission() -> DomainError {
    DomainError::new(
        "GPU_ROUTE_UNAVAILABLE",
        "Required NVIDIA submission needs verified Windows process-tree settlement",
    )
}

fn verified_gpu_mirror(plan: &Plan) -> bool {
    plan.avc_export
        .as_ref()
        .is_some_and(Encode::gpu_verified_quality)
}

fn verified_gpu_mirror_stage_count(job: &Job) -> Option<usize> {
    let stages = job.prepared_stages.get(1..)?;
    let pure = nw_domain::file_times::strip_verified_metadata_stage(
        stages,
        job.plan.file_times.as_ref(),
        job.owned_staging
            .as_ref()
            .map(|stage| stage.payload.as_str()),
    )?;
    let expected = nw_engine::expected_verified_gpu_mirror_stages(&job.plan).ok()?;
    (expected.starts_with(pure) && (stages.len() == pure.len() || pure.len() == expected.len()))
        .then_some(pure.len())
}

pub(super) fn require_verified_mirror_publication(job: &Job) -> Result<()> {
    if verified_gpu_mirror(&job.plan) && verified_gpu_mirror_stage_count(job) != Some(4) {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            "NVIDIA mirror publication needs all four trusted verifier stages",
        ));
    }
    Ok(())
}

fn matches_post_encode_stages(job: &Job) -> bool {
    if verified_gpu_mirror(&job.plan) {
        return verified_gpu_mirror_stage_count(job).is_some();
    }
    let mut stages = job
        .prepared_stages
        .iter()
        .skip(1)
        .skip_while(|args| args.first() == Some(&job.plan.ffprobe.path));
    let Some(actual) = stages.next() else {
        return true;
    };
    let (Some(policy), Some(staging)) = (&job.plan.file_times, &job.owned_staging) else {
        return false;
    };
    stages.next().is_none()
        && nw_engine::expected_file_time_stage(policy, &staging.payload).is_ok_and(|expected| {
            expected.is_some_and(|expected| actual.as_slice() == expected.as_slice())
        })
}

fn reservation_uncertain(state: &JobState, error: Option<&DomainError>, settled: bool) -> bool {
    error.is_some_and(scheduler::process_lifetime_uncertain)
        || (requires_encode_settlement(state) && !settled)
}

fn requires_encode_settlement(state: &JobState) -> bool {
    matches!(
        state,
        JobState::Running | JobState::Verifying | JobState::Publishing
    )
}

impl Service {
    fn settled_running_nvidia_encode(&self, job: &Job) -> bool {
        job.prepared_stages.len() == 1 && self.matches_nvidia_encode_closure(job)
    }

    fn matches_nvidia_encode_closure(&self, job: &Job) -> bool {
        job.artifact.is_none()
            && job.verification.is_none()
            && self.matches_nvidia_encode_identity(job)
    }

    fn matches_nvidia_encode_identity(&self, job: &Job) -> bool {
        let plan = &job.plan;
        let (Some(closure), Some(staging), Some(prepared)) = (
            &job.native_nvidia_closure,
            &job.owned_staging,
            job.prepared_stages.first(),
        ) else {
            return false;
        };
        // The store has decoded and checked the reviewed v2 plan digest, including its binding.
        if plan.schema_version != 2
            || plan.nvidia_binding.is_none()
            || plan
                .execution_limits
                .as_ref()
                .is_some_and(|limits| limits.operation.disabled())
            || job.creator != plan.creator
            || job.creator != self.owner().principal
            || !plan.required_rights.as_ref().is_some_and(|rights| {
                rights.data_root == self.store.root_id()
                    && rights.source_read.object.is_some()
                    && rights.output_create.parent_object.is_some()
            })
            || nw_domain::projects::validate_id(&job.id).is_err()
            || closure.job_id != job.id
            || closure.plan_sha256 != plan.hash
            || closure.active_processes != 0
            || !closure.outputs_joined
            || !closure.coordinator_joined
            || !closure.reservation_released
        {
            return false;
        }
        let directory = Path::new(&staging.directory);
        let output = Path::new(&plan.output);
        if staging.job_id != job.id
            || !output.is_absolute()
            || directory.parent() != output.parent()
            || directory.join("payload.mkv").to_str() != Some(staging.payload.as_str())
            || !directory
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(".numera-job-"))
                .is_some_and(|suffix| Uuid::parse_str(suffix).is_ok())
            || job.prepared_argv.as_ref() != Some(prepared)
        {
            return false;
        }
        nw_engine::expected_native_encode_argv(plan, directory, &staging.payload)
            .is_ok_and(|expected| &expected == prepared)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn require_completed_h264_mirror(&self, context: &Context, job: &Job) -> Result<()> {
        self.require_nvidia_owner(context)?;
        let plan = &job.plan;
        if job.state != JobState::Succeeded
            || job.error.is_some()
            || job.artifact.is_none()
            || job.verification.as_ref().is_none_or(String::is_empty)
            || plan.avc_export.as_ref().and_then(Encode::nvenc_profile)
                != Some(NvencProfile::H264NvencCqp18)
            || !self.matches_nvidia_encode_identity(job)
            || !matches_post_encode_stages(job)
            || require_verified_mirror_publication(job).is_err()
            || job
                .native_nvidia_closure
                .as_ref()
                .is_none_or(|closure| closure.native_cancellation)
        {
            return Err(DomainError::new(
                "GPU_ROUTE_UNAVAILABLE",
                "Use a completed strict H.264 NVIDIA mirror job with settled native custody",
            ));
        }
        self.guard_nvidia_submission(context, plan)?;
        self.plan_source_path(context, plan)?;
        Ok(())
    }

    fn settled_nvidia_encode_phase(&self, job: &Job) -> bool {
        match job.state {
            JobState::Running => self.settled_running_nvidia_encode(job),
            JobState::Verifying => {
                self.matches_nvidia_encode_closure(job) && matches_post_encode_stages(job)
            }
            JobState::Publishing => {
                self.matches_nvidia_encode_closure(job)
                    && matches_post_encode_stages(job)
                    && require_verified_mirror_publication(job).is_ok()
            }
            _ => false,
        }
    }

    pub(super) fn require_settled_nvidia_encode(&self, job: &Job) -> Result<()> {
        if required_device(&job.plan).is_none() || !requires_encode_settlement(&job.state) {
            return Ok(());
        }
        if reservation_uncertain(
            &job.state,
            job.error.as_ref(),
            self.settled_nvidia_encode_phase(job),
        ) {
            return Err(DomainError::new(
                "GPU_RESERVATION_UNCERTAIN",
                "The native NVIDIA encode lacks matching durable settlement for this stage",
            ));
        }
        if job
            .native_nvidia_closure
            .as_ref()
            .is_some_and(|closure| closure.native_cancellation)
        {
            return Err(DomainError::new(
                "CANCELLED",
                "The settled native NVIDIA encode was cancelled",
            ));
        }
        if let Some(error) = &job.error {
            return Err(error.clone());
        }
        Ok(())
    }

    pub(super) fn require_nvidia_owner(&self, context: &Context) -> Result<()> {
        if self.policy(context)?.is_some() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "A required NVIDIA device must be selected by the local owner",
            ));
        }
        Ok(())
    }

    fn observe_required_nvidia(
        &self,
        device: &NvidiaDeviceId,
        profile: NvencProfile,
        verified_mirror: bool,
        cancel: &CancellationToken,
    ) -> Result<nw_platform::process::NvidiaDeviceObservation> {
        let observed = tokio::runtime::Handle::current().block_on(
            self.with_dispatch_launch_admission(async {
                if verified_mirror {
                    #[cfg(all(windows, target_arch = "x86_64"))]
                    return nw_platform::process::observe_nvidia_ada_device(
                        device.as_str(),
                        cancel.clone(),
                    )
                    .await;
                    #[cfg(not(all(windows, target_arch = "x86_64")))]
                    return Err(unavailable_submission());
                }
                match profile {
                    NvencProfile::H264NvencCqp18CudaTranspose
                    | NvencProfile::HevcMainNvencCqp18
                    | NvencProfile::HevcMain10NvencCqp18
                    | NvencProfile::Av1MainNvencCqp { .. }
                    | NvencProfile::Av1Main10NvencCqp { .. } => {
                        #[cfg(all(windows, target_arch = "x86_64"))]
                        {
                            let engine = self.engine()?;
                            match profile {
                                NvencProfile::H264NvencCqp18CudaTranspose => {
                                    engine
                                        .require_cuda_transpose_component(cancel.clone())
                                        .await?;
                                }
                                NvencProfile::Av1MainNvencCqp { .. }
                                | NvencProfile::Av1Main10NvencCqp { .. } => {
                                    engine.require_av1_nvenc_components(cancel.clone()).await?;
                                }
                                _ => engine.require_hevc_nvenc_component(cancel.clone()).await?,
                            }
                            nw_platform::process::observe_nvidia_ada_device(
                                device.as_str(),
                                cancel.clone(),
                            )
                            .await
                        }
                        #[cfg(not(all(windows, target_arch = "x86_64")))]
                        Err(unavailable_submission())
                    }
                    _ => {
                        nw_platform::process::observe_nvidia_device(device.as_str(), cancel.clone())
                            .await
                    }
                }
            }),
        );
        if observed
            .as_ref()
            .is_err_and(scheduler::process_lifetime_uncertain)
        {
            self.quarantine_execution();
        }
        observed.map_err(|error| {
            if error.code == "COMPUTE_UNAVAILABLE" {
                DomainError::new("GPU_ROUTE_UNAVAILABLE", error.message)
                    .field("settings.compute.device")
            } else {
                error
            }
        })
    }

    pub(super) fn compile_encode(
        &self,
        context: &Context,
        input: EncodeInput,
        now: u64,
    ) -> Result<Plan> {
        self.prepare_native_copy(
            context,
            &input.asset_id,
            &input.output,
            Default::default(),
            |engine, source, output| {
                engine.avc_plan_at(source, output, input.settings, &context.principal, now)
            },
        )
    }

    pub(super) fn review_encode(
        &self,
        context: &Context,
        request_id: &str,
        input: EncodeInput,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        if let Some(profile) = input.settings.nvenc_profile() {
            self.require_nvidia_owner(context)?;
            if profile.native_profile().is_none() {
                input.settings.validate()?;
                return Err(DomainError::new(
                    "GPU_ROUTE_UNAVAILABLE",
                    "The selected NVIDIA profile has no approved native encoder",
                )
                .field("settings.compute.profile"));
            }
        }
        let plan = self.compile_encode(context, input, now)?;
        self.retain_nvidia_review(context, request_id, plan, cancel)
    }

    pub(super) fn retain_nvidia_review(
        &self,
        context: &Context,
        request_id: &str,
        mut plan: Plan,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        let requested = plan
            .required_nvidia_encode()
            .map(|(device, profile)| (device.clone(), profile));
        let _retain_guard = if let Some((device, profile)) = requested {
            // This query has no mutation guard. Device I/O must finish before
            // taking the short lock used to retain the observed review.
            let observation = self
                .observe_required_nvidia(&device, profile, verified_gpu_mirror(&plan), cancel)
                .map_err(|error| {
                    if plan.subtitle_burn.is_some()
                        && error.field.as_deref() == Some("settings.compute.device")
                    {
                        error.field("compute.device")
                    } else {
                        error
                    }
                })?;
            let binding = NvidiaBinding {
                device: NvidiaDeviceId::parse(&observation.uuid)?,
                driver: observation.driver,
                memory_mib: observation.memory_mib,
            };
            binding.validate_for(&device)?;
            let guard = self.mutation.lock().map_err(|_| lock_error())?;
            if cancel.is_cancelled() {
                return Err(DomainError::new("CANCELLED", "NVIDIA review cancelled"));
            }
            if self.execution_quarantined.load(Ordering::Acquire) {
                return Err(unavailable_submission());
            }
            self.require_nvidia_owner(context)?;
            self.plan_source_path(context, &plan)?;
            for source in plan.external_sources() {
                self.object(context, &source.id, &source.creator)?;
                self.path(context, Path::new(&source.identity.path), false)?;
            }
            self.path(context, Path::new(&plan.output), true)?;
            nw_engine::output_parent_stamp(&plan)?.revalidate()?;
            plan.nvidia_binding = Some(binding);
            plan.hash = nw_engine::plan_digest(&plan)?;
            self.engine()?.validate_plan(&plan)?;
            Some(guard)
        } else {
            None
        };
        let mut review = self.plan_review(context, &plan)?;
        if plan.nvidia_binding.is_some()
            && let Err(refusal) = self.guard_nvidia_submission(context, &plan)
        {
            review.resolution.warnings.push(refusal.message);
        }
        let response = Response::success(request_id, value(&review)?).bounded();
        if response.ok {
            self.store.put(&named("plan", &plan.id)?, &plan)?;
        }
        Ok(response)
    }

    pub(super) fn revalidate_nvidia_binding(
        &self,
        plan: &Plan,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let Some((device, profile)) = plan.required_nvidia_encode() else {
            return Ok(());
        };
        let approved = plan
            .nvidia_binding
            .as_ref()
            .ok_or_else(unavailable_submission)?;
        approved.validate_for(device)?;
        let current =
            self.observe_required_nvidia(device, profile, verified_gpu_mirror(plan), cancel)?;
        if current.uuid != approved.device.as_str()
            || current.driver != approved.driver
            || current.memory_mib != approved.memory_mib
        {
            return Err(DomainError::new(
                "GPU_DEVICE_CHANGED",
                "The NVIDIA device or driver changed. Review the export again.",
            ));
        }
        Ok(())
    }

    pub(super) fn guard_nvidia_submission(&self, context: &Context, plan: &Plan) -> Result<()> {
        let Some((device, profile)) = plan.required_nvidia_encode() else {
            return Ok(());
        };
        self.require_nvidia_owner(context)?;
        if !cfg!(all(windows, target_arch = "x86_64")) || profile.native_profile().is_none() {
            return Err(unavailable_submission());
        }
        let rights = nw_domain::plans::validate_requirements(plan)?;
        if plan.creator != context.principal
            || rights.data_root != self.store.root_id()
            || rights.source_read.object.is_none()
            || rights.output_create.parent_object.is_none()
        {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "The required NVIDIA job needs its reviewed owner root and native file identities",
            ));
        }
        if let Some(limits) = &plan.execution_limits {
            limits.validate()?;
            if limits.has_disabled() {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "The required NVIDIA job needs finite probe and operation deadlines",
                ));
            }
        }
        plan.nvidia_binding
            .as_ref()
            .ok_or_else(unavailable_submission)?
            .validate_for(device)?;
        let engine = self.engine()?;
        if plan.ffmpeg != engine.ffmpeg || plan.ffprobe != engine.ffprobe {
            return Err(DomainError::new(
                "COMPONENT_CHANGED",
                "Execution engine does not match the reviewed component identities",
            ));
        }
        Ok(())
    }

    pub(super) fn recover_nvidia_reservation(&self, job: &Job) -> bool {
        // The original encoder must settle before any verifier starts. Later
        // phases preserve its proof alongside the reviewed CPU probe stages.
        let retained = required_device(&job.plan).is_some()
            && reservation_uncertain(
                &job.state,
                job.error.as_ref(),
                self.settled_nvidia_encode_phase(job),
            );
        if retained {
            self.quarantine_execution();
            tracing::error!(job_id=%job.id, "NVIDIA execution capacity remains charged pending process-tree settlement");
        }
        retained
    }
}

#[cfg(test)]
pub(super) async fn exercise_admission_boundaries(service: &Arc<Service>, scope: &str) {
    let owner = service.owner();
    let mut profile = Request::query(
        "access.profiles.put",
        json!({"name":"scoped-nvidia","expected_revision":null,"enabled":true,"mode":"operate",
            "owned_object_access":true,"allowed_command_ids":["media.encode","media.preview_frame"],"object_grants":[],
            "read_roots":[],"write_roots":[]}),
    );
    profile.replay_scope = Some(scope.into());
    profile.idempotency_key = Some("scoped-nvidia-profile".into());
    assert!(service.dispatch(owner, profile).await.ok);
    let device = "GPU-8932f937-d72c-4106-c12f-20bd9faed9f6";
    let strict = Request::query(
        "media.encode",
        json!({"asset_id":"unresolved-asset","output":"required-device.mkv","settings":{
            "video_stream":0,"container":"matroska","preset":"balanced","audio":{"kind":"drop"},
            "compute":{"mode":"gpu_required","device":device,"stages":["encode"],
                "profile":"h264_nvenc_cqp18"}
        }}),
    );
    let denied = service
        .dispatch(service.profile_context("scoped-nvidia").unwrap(), strict)
        .await;
    let error = denied.error.unwrap();
    assert_eq!(error.code, "PERMISSION_DENIED");
    assert!(error.message.contains("local owner"));

    let preview = json!({"asset_id":"unresolved-asset","stream_index":0,"frame":0});
    let mut required_decode = preview.clone();
    required_decode["compute"] = json!({
        "mode":"gpu_required","device":device,"stages":["decode"],
        "profile":"h264_nvdec_8bit_matroska"
    });
    let cases = [
        (service.owner(), preview, "OBJECT_NOT_FOUND"),
        (
            service.profile_context("scoped-nvidia").unwrap(),
            required_decode.clone(),
            "PERMISSION_DENIED",
        ),
        (
            service.owner(),
            required_decode.clone(),
            if cfg!(all(windows, target_arch = "x86_64")) {
                "OBJECT_NOT_FOUND"
            } else {
                "GPU_ROUTE_UNAVAILABLE"
            },
        ),
        (
            service.owner(),
            {
                required_decode["compute"]["stages"] = json!(["encode"]);
                required_decode
            },
            "VALIDATION_ERROR",
        ),
    ];
    for (context, params, code) in cases {
        let reply = service
            .dispatch(context, Request::query("media.preview_frame", params))
            .await;
        assert!(reply.result.is_none());
        assert_eq!(reply.error.unwrap().code, code);
    }

    let device = NvidiaDeviceId::parse(device).unwrap();
    let mut binding = NvidiaBinding {
        device: device.clone(),
        driver: "570.00".into(),
        memory_mib: 12282,
    };
    assert!(binding.validate_for(&device).is_ok());
    binding.driver = "569.99".into();
    assert_eq!(
        binding.validate_for(&device).unwrap_err().code,
        "GPU_ROUTE_UNAVAILABLE"
    );

    assert!(!reservation_uncertain(&JobState::Queued, None, false));
    assert!(!reservation_uncertain(&JobState::Succeeded, None, false));
    assert!(reservation_uncertain(&JobState::Running, None, false));
    assert!(reservation_uncertain(&JobState::Verifying, None, false));
    assert!(reservation_uncertain(&JobState::Publishing, None, false));
    assert!(!reservation_uncertain(&JobState::Verifying, None, true));
    assert!(!reservation_uncertain(&JobState::Publishing, None, true));
    let uncertain = DomainError::new("TREE_SETTLEMENT_UNCERTAIN", "Test process-tree response");
    assert!(reservation_uncertain(
        &JobState::Failed,
        Some(&uncertain),
        false
    ));
    recovery_cases::exercise().await;
}
