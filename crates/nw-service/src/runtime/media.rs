//! Authenticated finite compiler reviews do not persist new media records on old reader floors.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{
    capabilities::{CapabilityScope, ClearInput, InspectInput, RefreshInput},
    media::{self as domain, RenderInput},
};
use std::{
    future::Future,
    time::{Duration, Instant},
};

pub(super) mod browser_segment;
mod contact_sheet;
mod cover_extract;
pub(super) mod frame_cache;
mod mix_peak;
pub(super) use frame_cache::{FrameCache, FrameCacheStats};
pub(super) mod mixed;
#[cfg(test)]
mod mixed_coverage_tests;
pub(super) use browser_segment::BrowserSegmentLease;
pub(super) use browser_segment::lock_media_mutation;
#[cfg(test)]
pub(super) use mixed::exercise_mixed_pcm_budget;
pub(super) mod native_preview;
mod required_nvdec;
pub(super) mod review_deadline;
mod timeline_preview;
mod video_range;

struct StillFile {
    bytes: Vec<u8>,
    actual_frame_index: Option<u32>,
    timing: Option<nw_domain::preview::FrameTiming>,
    source_sha256: Option<String>,
    component_sha256: String,
    graph_sha256: String,
    timeline: Option<nw_domain::preview::TimelineObservation>,
}

impl Service {
    fn block_on_source_media<T>(&self, future: impl Future<Output = Result<T>>) -> Result<T> {
        tokio::runtime::Handle::current().block_on(self.with_dispatch_launch_admission(future))
    }

    fn analysis_source(
        &self,
        context: &Context,
        asset_id: &str,
    ) -> Result<(Asset, files::SourceStamp)> {
        let asset: Asset = self
            .store
            .get(&named("asset", asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        let source = self.hold_analysis_asset(context, &asset)?;
        Ok((asset, source))
    }

    fn hold_analysis_asset(&self, context: &Context, asset: &Asset) -> Result<files::SourceStamp> {
        self.object(context, &asset.id, &asset.creator)?;
        let path = self.path(context, Path::new(&asset.identity.path), false)?;
        files::SourceStamp::capture_resolved(&path)
    }

    fn complete_analysis(
        &self,
        context: &Context,
        assets: &[&Asset],
        command: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let _delivery = lock_media_mutation(&self.mutation, cancel, || Ok(()))?;
        self.revalidate_analysis_access(context, assets, command, cancel)
    }

    fn revalidate_analysis_access(
        &self,
        context: &Context,
        assets: &[&Asset],
        command: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Media analysis cancelled before delivery",
            ));
        }
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(command))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The media analysis grant changed during measurement",
            ));
        }
        for asset in assets {
            self.object(context, &asset.id, &asset.creator)?;
            self.path(context, Path::new(&asset.identity.path), false)?;
        }
        Ok(())
    }

    pub(super) fn source_volume(
        &self,
        context: &Context,
        input: nw_domain::audio_analysis::VolumeInput,
        cancel: CancellationToken,
    ) -> Result<nw_domain::audio_analysis::VolumeMeasurement> {
        let (asset, source) = self.analysis_source(context, &input.asset_id)?;
        let result = self.block_on_source_media(self.engine()?.measure_volume(
            &asset,
            source,
            input.stream_index,
            cancel.clone(),
        ))?;
        self.complete_analysis(context, &[&asset], "media.analyze.volume", &cancel)?;
        Ok(result)
    }

    pub(super) fn source_loudness(
        &self,
        context: &Context,
        input: nw_domain::audio_analysis::VolumeInput,
        cancel: CancellationToken,
    ) -> Result<nw_domain::audio_analysis::LoudnessMeasurement> {
        let (asset, source) = self.analysis_source(context, &input.asset_id)?;
        let result = self.block_on_source_media(self.engine()?.measure_loudness(
            &asset,
            source,
            input.stream_index,
            cancel.clone(),
        ))?;
        self.complete_analysis(context, &[&asset], "media.analyze.loudness", &cancel)?;
        Ok(result)
    }

    pub(super) fn compare_source_audio(
        &self,
        context: &Context,
        input: nw_domain::audio_analysis::TrackSelection,
        cancel: CancellationToken,
    ) -> Result<nw_domain::audio_analysis::AudioTrackReport> {
        let (asset, source) = self.analysis_source(context, &input.asset_id)?;
        let result = self.block_on_source_media(self.engine()?.compare_audio_tracks(
            &asset,
            source,
            &input.stream_indices,
            cancel.clone(),
        ))?;
        self.complete_analysis(context, &[&asset], "media.analyze.audio_tracks", &cancel)?;
        Ok(result)
    }

    pub(super) fn compare_source_video(
        &self,
        context: &Context,
        input: nw_domain::reference_metrics::CompareInput,
        cancel: CancellationToken,
    ) -> Result<nw_domain::reference_metrics::Comparison> {
        input.frame_ranges()?;
        let (reference, reference_stamp) =
            self.analysis_source(context, &input.reference.asset_id)?;
        let (candidate, candidate_stamp) =
            self.analysis_source(context, &input.candidate.asset_id)?;
        let assets = [&reference, &candidate];
        let result = self.block_on_source_media(self.engine()?.compare_video_windows(
            &input,
            assets,
            [reference_stamp, candidate_stamp],
            self.root.join("runtime").join("reference-quality"),
            cancel.clone(),
        ))?;
        self.complete_analysis(context, &assets, "media.analyze.reference", &cancel)?;
        Ok(result)
    }

    pub(super) fn observe_source_stream(
        &self,
        context: &Context,
        input: nw_domain::stream_observations::Input,
        cancel: CancellationToken,
    ) -> Result<nw_domain::stream_observations::Report> {
        let (asset, source) = self.analysis_source(context, &input.asset_id)?;
        let report = self.block_on_source_media(self.engine()?.observe_stream(
            &asset,
            source,
            input,
            cancel.clone(),
        ))?;
        self.complete_analysis(context, &[&asset], "media.analyze.stream", &cancel)?;
        Ok(report)
    }

    pub(super) fn source_scene_candidates(
        &self,
        context: &Context,
        input: nw_domain::scene_analysis::Input,
        cancel: CancellationToken,
    ) -> Result<nw_domain::scene_analysis::Report> {
        let (asset, source) = self.analysis_source(context, &input.asset_id)?;
        let report = self.block_on_source_media(self.engine()?.discover_source_scenes(
            &asset,
            source,
            input,
            cancel.clone(),
        ))?;
        self.complete_analysis(
            context,
            &[&asset],
            nw_domain::scene_analysis::COMMAND,
            &cancel,
        )?;
        Ok(report)
    }

    pub(super) fn source_preview(
        &self,
        context: &Context,
        input: nw_domain::preview::FrameInput,
        cancel: CancellationToken,
    ) -> Result<nw_domain::preview::Frame> {
        use nw_domain::preview;
        if let Some(compute) = &input.compute {
            return self.source_nvdec_preview(context, &input, compute, cancel);
        }
        let asset: Asset = self
            .store
            .get(&named("asset", &input.asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &asset.id, &asset.creator)?;
        let path = self.path(context, Path::new(&asset.identity.path), false)?;
        let source = files::SourceStamp::capture_resolved(&path)?;
        let pixels = self.block_on_source_media(self.engine()?.preview_registered_frame(
            &asset,
            source,
            input.stream_index,
            input.frame,
            cancel.clone(),
        ))?;
        let _delivery = lock_media_mutation(&self.mutation, &cancel, || Ok(()))?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Preview cancelled before delivery",
            ));
        }
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command("media.preview_frame"))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Source preview grant changed during decoding",
            ));
        }
        self.object(context, &asset.id, &asset.creator)?;
        self.path(context, Path::new(&asset.identity.path), false)?;
        Ok(preview::Frame {
            asset_id: asset.id,
            source_sha256: asset.identity.sha256,
            stream_index: input.stream_index,
            frame: input.frame,
            width: preview::WIDTH,
            height: preview::HEIGHT,
            rgba_base64: STANDARD.encode(pixels),
            native_nvdec: None,
        })
    }

    pub(super) fn observe_media(
        &self,
        context: &Context,
        input: nw_domain::preview::ObserveInput,
        cancel: CancellationToken,
    ) -> Result<nw_domain::preview::ObservationResult> {
        use nw_domain::preview::{
            self, InlineObservation, ObservationMetadata, ObservationResult, ObserveInput,
            ObserveTarget,
        };

        let (target, frame_selection, source_policy, display_profile, fit, encoding, delivery) =
            match input {
                ObserveInput::Still {
                    target,
                    frame_selection,
                    source_policy,
                    display_profile,
                    fit,
                    encoding,
                    delivery,
                } => (
                    target,
                    frame_selection,
                    source_policy,
                    display_profile,
                    fit,
                    encoding,
                    delivery,
                ),
                ObserveInput::Audio(input) => {
                    return self
                        .observe_audio(context, input, cancel)
                        .map(|observation| ObservationResult::Audio(Box::new(observation)));
                }
            };
        let file = match &target {
            ObserveTarget::RegisteredSource {
                asset_id,
                stream_index,
                frame_index,
            } if frame_selection == preview::FrameSelection::DecodedIndex
                && display_profile == preview::DisplayProfile::SourceMonitorRgba8 =>
            {
                let (asset, source) = self.analysis_source(context, asset_id)?;
                let engine = self.engine()?;
                let observed = self.block_on_source_media(engine.observe_registered_png(
                    &asset,
                    source,
                    *stream_index,
                    *frame_index,
                    cancel.clone(),
                ))?;
                self.complete_analysis(context, &[&asset], preview::OBSERVE_COMMAND, &cancel)?;
                StillFile {
                    bytes: observed.bytes,
                    actual_frame_index: Some(*frame_index),
                    timing: observed.timing,
                    source_sha256: Some(asset.identity.sha256),
                    component_sha256: engine.ffmpeg.sha256.clone(),
                    graph_sha256: observed.graph_sha256,
                    timeline: None,
                }
            }
            ObserveTarget::TimelineFrame {
                project_id,
                sequence_id,
                revision,
                at,
            } if frame_selection == preview::FrameSelection::ExactSequenceGrid
                && display_profile == preview::DisplayProfile::TimelineMonitorRgba8 =>
            {
                self.observe_timeline_frame(
                    context,
                    project_id,
                    preview::TimelineFrameInput {
                        sequence_id: sequence_id.clone(),
                        revision: *revision,
                        at: *at,
                    },
                    cancel,
                )?
            }
            _ => {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Choose the frame selection and display profile for this observation target",
                ));
            }
        };
        let metadata = ObservationMetadata {
            observation_id: Uuid::new_v4().to_string(),
            target,
            actual_frame_index: file.actual_frame_index,
            timing: file.timing,
            source_sha256: file.source_sha256,
            component_sha256: file.component_sha256,
            graph_sha256: file.graph_sha256,
            timeline: file.timeline,
            frame_selection,
            source_policy,
            display_profile,
            fit,
            encoding,
            delivery,
            width: preview::WIDTH,
            height: preview::HEIGHT,
            mime_type: preview::PNG_MIME_TYPE.into(),
            encoded_byte_count: file.bytes.len(),
            encoded_sha256: nw_domain::projects::hash(&file.bytes),
        };
        if serde_json::to_vec(&metadata)
            .map_err(|_| DomainError::new("SERIALIZATION_FAILED", "Invalid observation metadata"))?
            .len()
            > preview::MAX_OBSERVATION_METADATA_BYTES
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Observation metadata exceeds its 64 KiB budget",
            ));
        }
        Ok(ObservationResult::Still(Box::new(InlineObservation {
            metadata,
            png_base64: STANDARD.encode(&file.bytes),
        })))
    }

    fn observe_audio(
        &self,
        context: &Context,
        input: nw_domain::preview::AudioObservationInput,
        cancel: CancellationToken,
    ) -> Result<nw_domain::preview::InlineAudioObservation> {
        use nw_domain::preview::{self, AudioObservationMetadata, InlineAudioObservation};
        let (asset, source) = self.analysis_source(context, &input.target.asset_id)?;
        let engine = self.engine()?;
        let wave = self.block_on_source_media(engine.observe_pcm_wave(
            &asset,
            source,
            &input,
            self.root.join("runtime").join("observe-audio"),
            cancel.clone(),
        ))?;
        self.complete_analysis(context, &[&asset], preview::OBSERVE_COMMAND, &cancel)?;
        Ok(InlineAudioObservation {
            metadata: AudioObservationMetadata {
                observation_id: Uuid::new_v4().to_string(),
                target: input.target,
                range: input.range,
                sample_rate: input.sample_rate,
                channel_layout: input.channel_layout,
                frames: wave.frames,
                source_sha256: asset.identity.sha256,
                component_sha256: engine.ffmpeg.sha256.clone(),
                graph_sha256: wave.graph_sha256,
                source_policy: input.source_policy,
                encoding: input.encoding,
                delivery: input.delivery,
                mime_type: preview::WAVE_MIME_TYPE.into(),
                encoded_byte_count: wave.bytes.len(),
                encoded_sha256: nw_domain::projects::hash(&wave.bytes),
            },
            audio_base64: STANDARD.encode(wave.bytes),
        })
    }

    pub(super) fn component_capabilities(
        &self,
        command: &str,
        params: Value,
        context: &Context,
        cancel: CancellationToken,
    ) -> Result<Value> {
        let runtime = tokio::runtime::Handle::current();
        match command {
            "capabilities.inspect" => {
                let InspectInput {
                    scope: CapabilityScope::Components,
                } = commands::parse(params)?;
                value(&runtime.block_on(self.engine()?.inspect_capabilities(cancel))?)
            }
            "capabilities.refresh" => {
                let input: RefreshInput = commands::parse(params)?;
                if let Some(job) = input.h264_mirror_job.as_deref() {
                    self.require_nvidia_owner(context)?;
                    if input.devices || input.force {
                        return Err(DomainError::new(
                            "VALIDATION_ERROR",
                            "Request the completed H.264 mirror observation on its own",
                        ));
                    }
                    return value(&self.observe_h264_mirror_capability(
                        context,
                        job,
                        input.h264_mirror_pair.as_ref(),
                        &cancel,
                    )?);
                }
                if input.h264_mirror_pair.is_some() {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "A mirror pair review needs a completed H.264 mirror job ID",
                    ));
                }
                if input.devices && self.policy(context)?.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "An explicit NVENC device probe requires owner authority",
                    ));
                }
                if !input.components && !input.devices {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Select at least one capability source to refresh",
                    ));
                }
                value(
                    &self.block_on_source_media(
                        self.engine()?.refresh_capabilities(input, cancel),
                    )?,
                )
            }
            "capabilities.clear" => {
                let ClearInput {
                    namespace: CapabilityScope::Components,
                    fingerprint,
                } = commands::parse(params)?;
                if fingerprint.len() != 64
                    || !fingerprint
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Capability fingerprint must be a lowercase SHA-256 digest",
                    ));
                }
                value(&runtime.block_on(self.engine()?.clear_capabilities(&fingerprint, cancel))?)
            }
            _ => Err(DomainError::new(
                "UNKNOWN_COMMAND",
                "Unregistered capability command",
            )),
        }
    }

    pub(in crate::runtime) fn gpu_command(
        &self,
        command: &str,
        params: Value,
        cancel: CancellationToken,
    ) -> Result<Value> {
        let runtime = tokio::runtime::Handle::current();
        match command {
            nw_domain::gpu_accel::STATUS_COMMAND => {
                let input: nw_domain::gpu_accel::GpuStatusInput = commands::parse(params)?;
                let report = if input.probe {
                    self.block_on_source_media(self.engine()?.gpu_status(true, cancel))?
                } else {
                    runtime.block_on(self.engine()?.gpu_status(false, cancel))?
                };
                value(&report)
            }
            nw_domain::gpu_accel::CONFIGURE_COMMAND => {
                let input: nw_domain::gpu_accel::GpuConfigureInput = commands::parse(params)?;
                let engine = self.engine()?;
                engine.set_gpu_policy(&input)?;
                let report = runtime.block_on(engine.gpu_status(false, cancel))?;
                value(&report)
            }
            nw_domain::gpu_accel::BENCHMARK_COMMAND => {
                let input: nw_domain::gpu_accel::GpuBenchmarkInput = commands::parse(params)?;
                let report =
                    self.block_on_source_media(self.engine()?.gpu_benchmark(&input, cancel))?;
                value(&report)
            }
            _ => Err(DomainError::new(
                "UNKNOWN_COMMAND",
                "Unregistered GPU acceleration command",
            )),
        }
    }

    #[inline(never)]
    pub(super) fn effect_catalog_command(&self, command: &str, params: Value) -> Result<Value> {
        use nw_domain::effect_catalog;
        match command {
            effect_catalog::LIST_COMMAND => {
                let input: effect_catalog::ListInput = commands::parse(params)?;
                value(&effect_catalog::list(&input)?)
            }
            effect_catalog::INSPECT_COMMAND => {
                let input: effect_catalog::InspectInput = commands::parse(params)?;
                let desc = effect_catalog::lookup(&input.capability_id).ok_or_else(|| {
                    DomainError::new(
                        "OBJECT_NOT_FOUND",
                        format!("Unknown effect capability: {}", input.capability_id),
                    )
                    .field("capability_id")
                })?;
                value(&effect_catalog::EffectSummary::from(desc))
            }
            effect_catalog::PLAN_COMMAND => {
                let input: effect_catalog::PlanInput = commands::parse(params)?;
                let mut policy = self
                    .engine()
                    .map(|engine| engine.gpu_policy())
                    .unwrap_or_default();
                if let Some(prefer_gpu) = input.prefer_gpu {
                    if prefer_gpu {
                        policy.filter_offload = true;
                        if policy.mode == nw_domain::gpu_accel::GpuTuningMode::CpuOnly {
                            policy.mode = nw_domain::gpu_accel::GpuTuningMode::Balanced;
                        }
                    } else {
                        policy.mode = nw_domain::gpu_accel::GpuTuningMode::CpuOnly;
                        policy.filter_offload = false;
                    }
                }
                let lowered = nw_engine::effect_lowering::lower_effect(
                    &input.capability_id,
                    &input.params,
                    &policy,
                    input.width.unwrap_or(1920),
                    input.height.unwrap_or(1080),
                )?;
                value(&lowered)
            }
            effect_catalog::APPLY_COMMAND => {
                let input: effect_catalog::ApplyInput = commands::parse(params)?;
                let mut policy = self
                    .engine()
                    .map(|engine| engine.gpu_policy())
                    .unwrap_or_default();
                if let Some(prefer_gpu) = input.prefer_gpu {
                    if prefer_gpu {
                        policy.filter_offload = true;
                        if policy.mode == nw_domain::gpu_accel::GpuTuningMode::CpuOnly {
                            policy.mode = nw_domain::gpu_accel::GpuTuningMode::Balanced;
                        }
                    } else {
                        policy.mode = nw_domain::gpu_accel::GpuTuningMode::CpuOnly;
                        policy.filter_offload = false;
                    }
                }
                let lowered = nw_engine::effect_lowering::lower_effect(
                    &input.capability_id,
                    &input.params,
                    &policy,
                    1920,
                    1080,
                )?;
                Ok(serde_json::json!({
                    "project_id": input.project_id,
                    "clip_id": input.clip_id,
                    "capability_id": input.capability_id,
                    "status": "planned_for_clip",
                    "lowered": lowered,
                }))
            }
            _ => Err(DomainError::new(
                "UNKNOWN_COMMAND",
                "Unregistered effect catalog command",
            )),
        }
    }

    pub(super) fn media_review(
        self: &Arc<Self>,
        context: &Context,
        request: &Request,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        let started = Instant::now();
        let input: RenderInput = commands::parse(request.params.clone())?;
        let reference = request.project.as_ref().ok_or_else(|| {
            DomainError::new(
                "VALIDATION_ERROR",
                "Media review requires a project context",
            )
        })?;
        let policy = self.policy(context)?;
        if policy
            .as_ref()
            .is_some_and(|p| !p.allows_command(&request.command.id))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Media review command is not granted",
            ));
        }
        let read = self.read_project(context, &reference.id, ObjectAction::Read)?;
        let header_sha256 = nw_domain::projects::hash(read.header_raw().as_bytes());
        let revision = read.header().revision;
        let capture = domain::capture(&read, &input)?;
        drop(read);
        let deadline =
            review_deadline::ReviewDeadline::new(started + Duration::from_secs(30), cancel);
        deadline.check()?;
        let engine = self.engine()?;
        #[cfg(test)]
        self.preflight_started();
        let tools = deadline.settled(tokio::runtime::Handle::current().block_on(
            self.with_dispatch_launch_admission(
                engine.qualify_media_compiler(deadline.phase().clone()),
            ),
        ))?;
        let executable = std::env::current_exe().map_err(files::io_error)?;
        let build = deadline
            .settled(files::identity(&executable, deadline.phase()))?
            .sha256;
        let review_id = Uuid::new_v4().to_string();
        let plan = domain::compile(
            capture,
            tools,
            self.store.root_id(),
            &context.principal,
            &build,
            &review_id,
            self.clock.now()?,
        )?;
        let response = Response::success(&request.request_id, plan);
        if serde_json::to_vec(&response)
            .map_err(|_| {
                DomainError::new("SERIALIZATION_FAILED", "Media review serialization failed")
            })?
            .len()
            > commands::MAX_RESULT_BYTES
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Media review exceeds the response budget",
            ));
        }
        let current = self.read_project(context, &reference.id, ObjectAction::Read)?;
        if current.header().revision != revision
            || nw_domain::projects::hash(current.header_raw().as_bytes()) != header_sha256
        {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project changed during media review",
            ));
        }
        let current_policy = self.policy(context)?;
        if current_policy.as_ref().map_or(0, |p| p.revision)
            != policy.as_ref().map_or(0, |p| p.revision)
            || current_policy
                .as_ref()
                .is_some_and(|p| !p.allows_command(&request.command.id))
        {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Policy changed during media review",
            ));
        }
        deadline.check()?;
        Ok(response)
    }
}
