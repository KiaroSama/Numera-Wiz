//! Measure a settled strict mirror job against its retained native files.
use super::*;
use nw_domain::capabilities::{CapabilityReport, H264MirrorPairInput};

#[cfg(all(windows, target_arch = "x86_64"))]
mod pair_review;

#[cfg(all(windows, target_arch = "x86_64"))]
use {
    nw_domain::{
        avc_export::{NvencProfile, VerifiedQualityObjective},
        capabilities::{H264_MIRROR_MEDIA_BYTES, H264MirrorCapabilityReceipt},
    },
    nw_platform::{files::PinnedMediaSource, process::ExecutablePin},
    std::time::{Duration, Instant},
};

#[cfg(all(windows, target_arch = "x86_64"))]
struct MirrorPins {
    source: PinnedMediaSource,
    output: PinnedMediaSource,
    proof: PinnedMediaSource,
    ffmpeg: ExecutablePin,
    ffprobe: ExecutablePin,
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl MirrorPins {
    fn capture(job: &Job, publication: &Publication, cancel: &CancellationToken) -> Result<Self> {
        if nw_domain::artifacts::decimal(&publication.identity.bytes)? > H264_MIRROR_MEDIA_BYTES {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "The verified mirror output exceeds 1 MiB",
            ));
        }
        let source =
            PinnedMediaSource::capture_resolved(Path::new(&job.plan.source.identity.path))?;
        let output = PinnedMediaSource::capture_resolved(Path::new(&publication.identity.path))?;
        let proof = PinnedMediaSource::capture_resolved(Path::new(&publication.proof))?;
        if output.stamp().object_identity()? != proof.stamp().object_identity()?
            || output
                .stamp()
                .identity_with_limit(cancel, H264_MIRROR_MEDIA_BYTES)?
                != publication.identity
        {
            return Err(DomainError::new(
                "ARTIFACT_CHANGED",
                "Pinned mirror output differs from the publication and retained proof",
            ));
        }
        let ffmpeg = ExecutablePin::capture_verified(&job.plan.ffmpeg, cancel)?;
        let ffprobe = ExecutablePin::capture_verified(&job.plan.ffprobe, cancel)?;
        Ok(Self {
            source,
            output,
            proof,
            ffmpeg,
            ffprobe,
        })
    }

    fn check(&self) -> Result<()> {
        self.source.stamp().revalidate()?;
        self.output.stamp().revalidate()?;
        self.proof.stamp().revalidate()?;
        self.ffmpeg.revalidate()?;
        self.ffprobe.revalidate()
    }
}

impl Service {
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    pub(in crate::runtime) fn observe_h264_mirror_capability(
        &self,
        context: &Context,
        job_id: &str,
        pair: Option<&H264MirrorPairInput>,
        _cancel: &CancellationToken,
    ) -> Result<CapabilityReport> {
        self.require_nvidia_owner(context)?;
        nw_domain::projects::validate_id(job_id)?;
        if let Some(pair) = pair {
            pair.validate()?;
        }
        Err(nw_domain::avc_export::unavailable_gpu_route())
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(in crate::runtime) fn observe_h264_mirror_capability(
        &self,
        context: &Context,
        job_id: &str,
        pair: Option<&H264MirrorPairInput>,
        cancel: &CancellationToken,
    ) -> Result<CapabilityReport> {
        self.require_nvidia_owner(context)?;
        nw_domain::projects::validate_id(job_id)?;
        if let Some(pair) = pair {
            if context.principal != self.owner().principal {
                return Err(DomainError::new(
                    "PERMISSION_DENIED",
                    "Only the local owner can review a mirror pair",
                ));
            }
            pair.validate()?;
        }
        self.require_fresh_execution()?;
        let _capacity = self.artifact_manifests.try_acquire().map_err(|_| {
            DomainError::new(
                "RESOURCE_LIMIT",
                "Two artifact verifications are already active",
            )
        })?;
        let stop = Instant::now() + Duration::from_secs(120);
        let check_budget = || {
            if Instant::now() >= stop {
                Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Mirror verification exceeded its 120 second deadline",
                ))
            } else {
                Ok(())
            }
        };
        let artifact = format!("job-{job_id}");
        let read = || -> Result<(Box<Job>, Publication)> {
            let (stored, publication) =
                self.artifact_authority(context, &artifact, "capabilities.refresh")?;
            let StoredJob::Legacy(job) = stored else {
                return Err(DomainError::object_not_found());
            };
            self.require_completed_h264_mirror(context, &job)?;
            if pair.is_some()
                && !job
                    .plan
                    .avc_export
                    .as_ref()
                    .is_some_and(nw_domain::avc_export::Encode::gpu_verified_quality)
            {
                return Err(DomainError::new(
                    "GPU_ROUTE_UNAVAILABLE",
                    "Use a completed explicit Verified NVIDIA mirror as evidence for the pair",
                ));
            }
            Ok((job, publication))
        };
        let (job, publication) = {
            let _guard = lock_media_mutation(&self.mutation, cancel, check_budget)?;
            read()?
        };
        let pins = MirrorPins::capture(&job, &publication, cancel).map_err(verification_error)?;
        let device = job
            .plan
            .nvidia_binding
            .as_ref()
            .ok_or_else(nw_domain::avc_export::unavailable_gpu_route)?;
        let closure = job
            .native_nvidia_closure
            .as_ref()
            .ok_or_else(nw_domain::avc_export::unavailable_gpu_route)?;
        let engine = self.engine()?;
        let observed = tokio::runtime::Handle::current().block_on(
            self.with_dispatch_launch_admission(async {
                check_budget()?;
                pins.check()?;
                let measured = engine
                    .confirm_h264_mirror(&job.plan, &pins.source, &pins.output, cancel.clone())
                    .await?;
                check_budget()?;
                let live = nw_platform::process::observe_nvidia_ada_device(
                    device.device.as_str(),
                    cancel.clone(),
                )
                .await?;
                if live.uuid != device.device.as_str()
                    || live.driver != device.driver
                    || live.memory_mib != device.memory_mib
                {
                    return Err(DomainError::new(
                        "GPU_DEVICE_CHANGED",
                        "The NVIDIA device or driver differs from the settled job",
                    ));
                }
                let report = engine.inspect_capabilities(cancel.clone()).await?;
                Ok((measured, report))
            }),
        );
        if observed
            .as_ref()
            .is_err_and(scheduler::process_lifetime_uncertain)
        {
            self.quarantine_execution();
        }
        let (measurement, mut report) = observed?;
        let _guard = lock_media_mutation(&self.mutation, cancel, check_budget)?;
        self.require_nvidia_owner(context)?;
        self.require_fresh_execution()?;
        let (current, current_publication) = read()?;
        require_same_publication(&publication, &current_publication)?;
        if current.plan.hash != job.plan.hash
            || current.native_nvidia_closure.as_ref() != Some(closure)
        {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "The settled mirror job changed during observation",
            ));
        }
        pins.check()?;
        check_budget()?;
        let mut receipt = H264MirrorCapabilityReceipt {
            schema_version: 1,
            objective: VerifiedQualityObjective::H264SdrMirrorV1,
            profile: NvencProfile::H264NvencCqp18,
            owner_epoch: self.epoch.clone(),
            observed_at: self.clock.now()?.to_string(),
            source_id: job.plan.source.id.clone(),
            source_sha256: job.plan.source.identity.sha256.clone(),
            output_sha256: publication.identity.sha256,
            ffmpeg_sha256: job.plan.ffmpeg.sha256.clone(),
            ffprobe_sha256: job.plan.ffprobe.sha256.clone(),
            device: device.clone(),
            closure: closure.clone(),
            measurement,
            pair_review: None,
        };
        if let Some(pair) = pair {
            receipt.pair_review =
                Some(self.review_h264_mirror_pair(context, &current, pair, &receipt)?);
            pins.check()?;
            check_budget()?;
            if cancel.is_cancelled() {
                return Err(DomainError::new(
                    "CANCELLED",
                    "H.264 mirror pair review cancelled",
                ));
            }
        }
        report.h264_mirror_receipt = Some(receipt);
        Ok(report)
    }
}
