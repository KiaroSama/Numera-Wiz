//! Multi-vendor GPU acceleration runtime, probing, zero-copy filter/encode helpers, and benchmarks.
pub mod benchmark;
pub mod decode;
pub mod encode;
pub mod filters;
pub mod probe;

use crate::Engine;
use nw_domain::{
    Result,
    gpu_accel::{
        GpuBackend, GpuBackendProbe, GpuBenchmarkInput, GpuBenchmarkReport, GpuConfigureInput,
        GpuPolicy, GpuStatusReport, GpuTuningMode,
    },
};
use std::sync::RwLock;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(crate) struct GpuRuntime {
    policy: RwLock<GpuPolicy>,
    cached: RwLock<Option<(String, GpuStatusReport)>>,
}

impl GpuRuntime {
    pub(crate) fn policy(&self) -> GpuPolicy {
        self.policy
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_policy(&self, input: &GpuConfigureInput) -> Result<GpuPolicy> {
        let mut guard = self
            .policy
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = input.apply_to(&guard)?;
        *guard = next.clone();
        Ok(next)
    }

    pub(crate) fn cached_for(&self, ffmpeg_sha256: &str) -> Option<GpuStatusReport> {
        self.cached.read().ok().and_then(|guard| {
            guard
                .as_ref()
                .filter(|(sha, _)| sha == ffmpeg_sha256)
                .map(|(_, r)| r.clone())
        })
    }

    pub(crate) fn store_cached(&self, ffmpeg_sha256: String, report: GpuStatusReport) {
        if let Ok(mut guard) = self.cached.write() {
            *guard = Some((ffmpeg_sha256, report));
        }
    }
}

pub(crate) fn select_active_backend(
    policy: &GpuPolicy,
    backends: &[GpuBackendProbe],
) -> (GpuBackend, bool, Option<String>) {
    if !policy.gpu_enabled() {
        return (
            GpuBackend::CpuFallback,
            false,
            Some(if policy.mode == GpuTuningMode::CpuOnly {
                "GPU acceleration disabled by cpu_only tuning mode".into()
            } else {
                "GPU acceleration disabled by preferred_backend=cpu_fallback".into()
            }),
        );
    }

    let is_usable = |probe: &GpuBackendProbe| {
        probe.available && (probe.verified_encode || probe.verified_decode)
    };
    if policy.preferred_backend.is_hardware() {
        if let Some(found) = backends
            .iter()
            .find(|probe| probe.backend == policy.preferred_backend && is_usable(probe))
        {
            return (
                found.backend,
                policy.zero_copy && found.zero_copy_supported,
                None,
            );
        }
        let reason = backends
            .iter()
            .find(|probe| probe.backend == policy.preferred_backend)
            .and_then(|probe| probe.reason.clone())
            .unwrap_or_else(|| {
                format!(
                    "Preferred backend {} is not verified on this host",
                    policy.preferred_backend.label()
                )
            });
        if !policy.allow_cpu_fallback {
            return (GpuBackend::CpuFallback, false, Some(reason));
        }
    }

    for candidate in GpuBackend::preference_order() {
        if let Some(found) = backends
            .iter()
            .find(|probe| probe.backend == candidate && is_usable(probe))
        {
            return (
                found.backend,
                policy.zero_copy && found.zero_copy_supported,
                None,
            );
        }
    }

    (
        GpuBackend::CpuFallback,
        false,
        Some(
            "No hardware GPU backend passed runtime verification; using portable CPU fallback"
                .into(),
        ),
    )
}

pub(crate) fn apply_policy_to_report(
    policy: &GpuPolicy,
    report: &GpuStatusReport,
) -> GpuStatusReport {
    let (active_backend, zero_copy_active, fallback_reason) =
        select_active_backend(policy, &report.backends);
    GpuStatusReport {
        policy: policy.clone(),
        active_backend,
        zero_copy_active,
        ui_renderer: report.ui_renderer.clone(),
        hardware_accelerators: report.hardware_accelerators.clone(),
        backends: report.backends.clone(),
        gpu_filters: report.gpu_filters.clone(),
        fallback_reason,
    }
}

pub(crate) fn ui_renderer_label() -> String {
    if cfg!(target_arch = "wasm32") {
        "egui Glow (WebGL2 Hardware Preferred)".into()
    } else {
        "egui Glow (OpenGL Hardware Preferred)".into()
    }
}

impl Engine {
    pub fn gpu_policy(&self) -> GpuPolicy {
        self.gpu.policy()
    }

    pub fn set_gpu_policy(&self, input: &GpuConfigureInput) -> Result<GpuPolicy> {
        self.gpu.set_policy(input)
    }

    pub fn cached_gpu_status(&self) -> Option<GpuStatusReport> {
        let policy = self.gpu.policy();
        self.gpu
            .cached_for(&self.ffmpeg.sha256)
            .map(|report| apply_policy_to_report(&policy, &report))
    }

    /// Return the active verified hardware backend for playback if enabled in policy.
    pub fn active_gpu_for_playback(&self) -> Option<(GpuBackend, GpuPolicy, Vec<String>)> {
        let policy = self.gpu.policy();
        if !policy.gpu_enabled() || !policy.playback_hwaccel {
            return None;
        }
        let report = self.cached_gpu_status()?;
        let backend = report.active_backend;
        backend
            .is_hardware()
            .then_some((backend, policy, report.gpu_filters))
    }

    /// Return the active verified hardware backend for decode if enabled in policy.
    pub fn active_gpu_for_decode(&self) -> Option<(GpuBackend, GpuPolicy, Vec<String>)> {
        let policy = self.gpu.policy();
        if !policy.gpu_enabled() || !policy.decode_hwaccel {
            return None;
        }
        let report = self.cached_gpu_status()?;
        let backend = report.active_backend;
        backend
            .is_hardware()
            .then_some((backend, policy, report.gpu_filters))
    }

    /// Return the active verified hardware backend for encoding if enabled in policy.
    pub fn active_gpu_for_encode(&self) -> Option<(GpuBackend, GpuPolicy, GpuBackendProbe)> {
        let policy = self.gpu.policy();
        if !policy.gpu_enabled() || !policy.encode_hwaccel {
            return None;
        }
        let report = self.cached_gpu_status()?;
        let backend = report.active_backend;
        if !backend.is_hardware() {
            return None;
        }
        let probe = report
            .backends
            .into_iter()
            .find(|item| item.backend == backend && item.verified_encode)?;
        Some((backend, policy, probe))
    }

    /// Return the active verified hardware backend for FFmpeg composition/render if enabled.
    pub fn active_gpu_for_render(&self) -> Option<(GpuBackend, GpuPolicy, Vec<String>)> {
        let policy = self.gpu.policy();
        if !policy.gpu_enabled() || !policy.render_hwaccel {
            return None;
        }
        let report = self.cached_gpu_status()?;
        let backend = report.active_backend;
        backend
            .is_hardware()
            .then_some((backend, policy, report.gpu_filters))
    }

    pub async fn gpu_status(
        &self,
        run_probes: bool,
        cancel: CancellationToken,
    ) -> Result<GpuStatusReport> {
        let policy = self.gpu.policy();
        if !run_probes && let Some(cached) = self.gpu.cached_for(&self.ffmpeg.sha256) {
            return Ok(apply_policy_to_report(&policy, &cached));
        }
        let report = probe::inspect(self, &policy, run_probes, cancel).await?;
        self.gpu
            .store_cached(self.ffmpeg.sha256.clone(), report.clone());
        Ok(report)
    }

    pub async fn gpu_status_from_advertised(
        &self,
        hardware_accelerators: &[String],
        encoders: &[String],
        decoders: &[String],
        filters: &[String],
    ) -> GpuStatusReport {
        let policy = self.gpu.policy();
        let report =
            probe::from_advertised(&policy, hardware_accelerators, encoders, decoders, filters);
        self.gpu
            .store_cached(self.ffmpeg.sha256.clone(), report.clone());
        report
    }

    pub async fn gpu_benchmark(
        &self,
        input: &GpuBenchmarkInput,
        cancel: CancellationToken,
    ) -> Result<GpuBenchmarkReport> {
        benchmark::run(self, input, cancel).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_backend(
        backend: GpuBackend,
        available: bool,
        encode: bool,
        decode: bool,
    ) -> GpuBackendProbe {
        GpuBackendProbe {
            backend,
            available,
            verified_encode: encode,
            verified_decode: decode,
            encoders: if encode {
                vec!["h264_test".into()]
            } else {
                vec![]
            },
            decoders: if decode { vec!["h264".into()] } else { vec![] },
            filters: vec![],
            zero_copy_supported: true,
            reason: (!available).then(|| "absent".into()),
        }
    }

    #[test]
    fn selection_prefers_cuda_then_vulkan_and_falls_back_cleanly() {
        let policy = GpuPolicy::default();
        let backends = vec![
            sample_backend(GpuBackend::Cuda, false, false, false),
            sample_backend(GpuBackend::Vulkan, true, true, true),
            sample_backend(GpuBackend::Qsv, true, true, false),
        ];
        let (chosen, zero_copy, reason) = select_active_backend(&policy, &backends);
        assert_eq!(chosen, GpuBackend::Vulkan);
        assert!(zero_copy);
        assert!(reason.is_none());

        let none = vec![sample_backend(GpuBackend::Cuda, false, false, false)];
        let (chosen, zero_copy, reason) = select_active_backend(&policy, &none);
        assert_eq!(chosen, GpuBackend::CpuFallback);
        assert!(!zero_copy);
        assert!(reason.unwrap().contains("CPU fallback"));
    }

    #[test]
    fn cpu_only_mode_overrides_available_hardware() {
        let policy = GpuPolicy {
            mode: GpuTuningMode::CpuOnly,
            ..Default::default()
        };
        let backends = vec![sample_backend(GpuBackend::Cuda, true, true, true)];
        let (chosen, zero_copy, reason) = select_active_backend(&policy, &backends);
        assert_eq!(chosen, GpuBackend::CpuFallback);
        assert!(!zero_copy);
        assert!(reason.unwrap().contains("cpu_only"));
    }

    #[test]
    fn runtime_policy_updates_and_resets() {
        let runtime = GpuRuntime::default();
        assert_eq!(runtime.policy().mode, GpuTuningMode::Balanced);
        let updated = runtime
            .set_policy(&GpuConfigureInput {
                mode: Some(GpuTuningMode::MaxThroughput),
                extra_hw_frames: Some(24),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(updated.mode, GpuTuningMode::MaxThroughput);
        assert_eq!(updated.extra_hw_frames, 24);
        let reset = runtime
            .set_policy(&GpuConfigureInput {
                reset: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(reset, GpuPolicy::default());
    }
}

#[cfg(test)]
mod benchmark_coverage_tests;
#[cfg(test)]
mod coverage_tests;
