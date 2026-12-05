//! Local-owner admission for required one-frame NVIDIA decode.
use super::*;
#[cfg(all(windows, target_arch = "x86_64"))]
use nw_domain::avc_export::NvidiaDeviceId;
use nw_domain::preview::{self, FrameInput, nvdec};

impl Service {
    pub(super) fn source_nvdec_preview(
        &self,
        context: &Context,
        input: &FrameInput,
        compute: &nvdec::ComputePolicy,
        cancel: CancellationToken,
    ) -> Result<preview::Frame> {
        if self.policy(context)?.is_some() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Required NVIDIA decode must be selected by the local owner",
            ));
        }
        let device = nvdec::device_id(compute.device().as_str())?;
        if input.frame != 0 {
            return Err(DomainError::new(
                "INVALID_RANGE",
                "Required NVIDIA decode admits only the first original frame",
            ));
        }
        if self.execution_quarantined.load(Ordering::Acquire) {
            return Err(nvdec::unavailable());
        }

        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            self.required_nvdec_frame(context, input, device, compute.profile(), cancel)
        }
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        {
            let _ = (device, cancel);
            Err(nvdec::unavailable())
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn required_nvdec_frame(
        &self,
        context: &Context,
        input: &FrameInput,
        device: NvidiaDeviceId,
        profile: nvdec::Profile,
        cancel: CancellationToken,
    ) -> Result<preview::Frame> {
        use nw_domain::avc_export::NvidiaBinding;

        let (asset, source) = self.analysis_source(context, &input.asset_id)?;
        profile.source_bytes(&asset, input.stream_index)?;
        let original = Path::new(&asset.identity.path);
        if self.path(context, original, false)? != original {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered original now resolves to a different native path",
            ));
        }
        let engine = self.engine()?;
        let root_id = self.store.root_id();
        let observation_id = Uuid::new_v4().to_string();
        let phase = cancel.child_token();
        let decoded = tokio::runtime::Handle::current().block_on(async {
            let work = async {
                let found = nw_platform::process::observe_nvidia_device(
                    device.as_str(),
                    phase.clone(),
                )
                .await
                .map_err(|error| {
                    if error.code == "COMPUTE_UNAVAILABLE" {
                        nvdec::unavailable()
                    } else {
                        error
                    }
                })?;
                let binding = NvidiaBinding {
                    device: nvdec::device_id(&found.uuid)?,
                    driver: found.driver,
                    memory_mib: found.memory_mib,
                };
                binding.validate_for(&device).map_err(|error| error.field("compute.device"))?;
                engine
                    .preview_required_nvdec(
                        &asset,
                        input,
                        binding,
                        root_id,
                        &observation_id,
                        phase.clone(),
                    )
                    .await
            };
            tokio::pin!(work);
            tokio::select! {
                result = &mut work => result,
                () = tokio::time::sleep(std::time::Duration::from_secs(30)) => {
                    phase.cancel();
                    match work.await {
                        Err(error) if error.code != "CANCELLED" => Err(error),
                        _ if cancel.is_cancelled() => Err(DomainError::new("CANCELLED", "Required NVIDIA decode was cancelled")),
                        _ => Err(DomainError::new("PROCESS_TIMEOUT", "Required NVIDIA decode exceeded its total budget")),
                    }
                }
            }
        });
        if decoded
            .as_ref()
            .is_err_and(scheduler::process_lifetime_uncertain)
        {
            self.quarantine_execution();
        }
        let (pixels, receipt) = decoded?;
        let _delivery = lock_media_mutation(&self.mutation, &cancel, || Ok(()))?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Required NVIDIA decode was cancelled",
            ));
        }
        if self.policy(context)?.is_some() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Native owner authority is required",
            ));
        }
        if self.path(context, original, false)? != original {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered original path changed",
            ));
        }
        source.revalidate()?;
        Ok(preview::Frame {
            asset_id: asset.id,
            source_sha256: asset.identity.sha256,
            stream_index: input.stream_index,
            frame: input.frame,
            width: preview::WIDTH,
            height: preview::HEIGHT,
            rgba_base64: STANDARD.encode(pixels),
            native_nvdec: Some(receipt),
        })
    }
}
