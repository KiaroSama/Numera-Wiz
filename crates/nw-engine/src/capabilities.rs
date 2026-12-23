//! Inspect component declarations and exercise fixed encode/decode paths.
mod cache;
pub(super) use cache::ComponentCapabilities;
#[cfg(test)]
pub(super) use cache::verify_cancelled_identity_keeps_worker_charged;
#[cfg(all(windows, target_arch = "x86_64"))]
mod nvidia;
use crate::{Engine, blocking, media};
use nw_domain::{
    DomainError, Result,
    capabilities::{
        AdvertisedComponents, BuildLicense, CapabilityReport, ClearResult, NvencObservations,
        Observation, RefreshInput,
    },
    media::ComponentIdentity,
    records::FileIdentity,
};
use nw_platform::{files::io_error, process};
use std::{
    io::{Seek, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
enum VideoProbe {
    Ffv1,
    H264Nvenc,
    HevcNvenc,
}

impl VideoProbe {
    fn codecs(self) -> (&'static str, &'static str) {
        match self {
            Self::Ffv1 => ("ffv1", "ffv1"),
            Self::H264Nvenc => ("h264_nvenc", "h264"),
            Self::HevcNvenc => ("hevc_nvenc", "hevc"),
        }
    }
}

fn declared_license(notice: &str) -> Option<BuildLicense> {
    let notice = notice
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if notice.contains("has nonfree parts compiled in.") {
        return Some(BuildLicense::Nonfree);
    }
    let (_, terms) = notice.split_once("under the terms of the GNU ")?;
    let (lesser, terms) = terms
        .strip_prefix("Lesser ")
        .map_or((false, terms), |terms| (true, terms));
    let terms = terms.strip_prefix(
        "General Public License as published by the Free Software Foundation; either version ",
    )?;
    let (version, _) =
        terms.split_once(" of the License, or (at your option) any later version.")?;
    match (lesser, version) {
        (false, "2") => Some(BuildLicense::Gpl2),
        (false, "3") => Some(BuildLicense::Gpl3),
        (true, "2.1") => Some(BuildLicense::Lgpl21),
        (true, "3") => Some(BuildLicense::Lgpl3),
        _ => None,
    }
}

fn refresh_timeout() -> DomainError {
    DomainError::new(
        "PROCESS_TIMEOUT",
        "Capability refresh exceeded its 15-second budget",
    )
}

impl Engine {
    pub async fn inspect_capabilities(
        &self,
        cancel: CancellationToken,
    ) -> Result<CapabilityReport> {
        self.capability_identities(&cancel).await?;
        let cache = self.lock_capabilities(&cancel).await?;
        let current = self.empty_capability_report();
        Ok(cache
            .report
            .as_ref()
            .filter(|report| report.fingerprint == current.fingerprint)
            .cloned()
            .unwrap_or(current))
    }

    pub async fn refresh_capabilities(
        &self,
        input: RefreshInput,
        cancel: CancellationToken,
    ) -> Result<CapabilityReport> {
        let report = if input.components {
            self.refresh_components(input.force, cancel.clone()).await?
        } else {
            self.inspect_capabilities(cancel.clone()).await?
        };
        if input.devices {
            self.refresh_nvenc(report, cancel).await
        } else {
            Ok(report)
        }
    }

    async fn refresh_components(
        &self,
        force: bool,
        cancel: CancellationToken,
    ) -> Result<CapabilityReport> {
        let phase = cancel.child_token();
        let deadline = Instant::now() + Duration::from_secs(15);
        let refresh = self.observe_capabilities(force, phase.clone(), deadline);
        tokio::pin!(refresh);
        tokio::select! {
            biased;
            () = tokio::time::sleep_until(deadline) => {
                phase.cancel();
                // Keep process supervision alive until its native children settle.
                match refresh.await {
                    Err(error) if error.code != "CANCELLED" => Err(error),
                    _ => Err(refresh_timeout()),
                }
            }
            result = &mut refresh => result,
        }
    }

    async fn observe_capabilities(
        &self,
        force: bool,
        cancel: CancellationToken,
        deadline: Instant,
    ) -> Result<CapabilityReport> {
        let _refresh = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(cache::cancelled()),
            guard = self.component_capabilities.refresh.lock() => guard,
        };
        let epoch = self.lock_capabilities(&cancel).await?.epoch.clone();
        self.capability_identities(&cancel).await?;
        let mut report = self.empty_capability_report();
        {
            let cache = self.lock_capabilities(&cancel).await?;
            if !force
                && let Some(cached) = cache.report.as_ref()
                && cached.fingerprint == report.fingerprint
            {
                return Ok(cached.clone());
            }
        }
        let listing = |flag: &'static str, kind| media::listing(self, flag, kind, cancel.clone());
        let encoders = listing("-encoders", media::Listing::Codecs).await?;
        let decoders = listing("-decoders", media::Listing::Codecs).await?;
        let filters = listing("-filters", media::Listing::Filters).await?;
        let demuxers = listing("-demuxers", media::Listing::Demuxers).await?;
        let muxers = listing("-muxers", media::Listing::Muxers).await?;
        let pixel_formats = listing("-pix_fmts", media::Listing::PixelFormats).await?;
        let sample_formats = listing("-sample_fmts", media::Listing::SampleFormats).await?;
        let hardware_accelerators =
            listing("-hwaccels", media::Listing::AcceleratorMethods).await?;
        report.cpu_round_trip = if encoders.contains("ffv1")
            && encoders.contains("rawvideo")
            && decoders.contains("ffv1")
            && filters.contains("color")
            && demuxers.contains("matroska")
            && muxers.contains("matroska")
            && muxers.contains("rawvideo")
        {
            self.observe_video(VideoProbe::Ffv1, cancel.clone()).await?
        } else {
            Observation::Unavailable
        };
        let hw_vec: Vec<String> = hardware_accelerators.into_iter().collect();
        let enc_vec: Vec<String> = encoders.into_iter().collect();
        let dec_vec: Vec<String> = decoders.into_iter().collect();
        let flt_vec: Vec<String> = filters.into_iter().collect();
        let gpu_report = self
            .gpu_status_from_advertised(&hw_vec, &enc_vec, &dec_vec, &flt_vec)
            .await;
        report.gpu_acceleration = Some(gpu_report);
        report.advertised = Some(AdvertisedComponents {
            license: self.observe_build_license(cancel.clone()).await?,
            encoders: enc_vec,
            decoders: dec_vec,
            filters: flt_vec,
            demuxers: demuxers.into_iter().collect(),
            muxers: muxers.into_iter().collect(),
            pixel_formats: pixel_formats.into_iter().collect(),
            sample_formats: sample_formats.into_iter().collect(),
            hardware_accelerators: hw_vec,
        });
        self.capability_identities(&cancel).await?;
        let mut cache = self.lock_capabilities(&cancel).await?;
        if Instant::now() >= deadline {
            return Err(refresh_timeout());
        }
        if cancel.is_cancelled() {
            return Err(cache::cancelled());
        }
        if Arc::ptr_eq(&cache.epoch, &epoch) {
            // A transient failure gives the caller evidence without poisoning later refreshes.
            cache.report = (report.cpu_round_trip != Observation::Failed).then(|| report.clone());
        }
        Ok(report)
    }

    async fn capability_identities(&self, cancel: &CancellationToken) -> Result<()> {
        let ffmpeg = self.ffmpeg.clone();
        let ffprobe = self.ffprobe.clone();
        let worker_cancel = cancel.clone();
        self.component_capabilities
            .verify_identity(cancel, move || {
                media::revalidate_identities([&ffmpeg, &ffprobe], &worker_cancel)
            })
            .await
    }

    async fn observe_build_license(
        &self,
        cancel: CancellationToken,
    ) -> Result<Option<BuildLicense>> {
        let ticket = self.process_budget.acquire(&cancel).await?;
        let args = ["-hide_banner", "-L"].map(str::to_owned);
        let output = process::run_with_output_limits(
            Path::new(&self.ffmpeg.path),
            &args,
            Duration::from_secs(3),
            8192,
            8192,
            cancel,
        )
        .await;
        match ticket.finish(output) {
            Ok(output) => Ok(declared_license(&String::from_utf8_lossy(&output.stdout))
                .or_else(|| declared_license(&output.stderr_tail))),
            Err(error) if matches!(error.code.as_str(), "PROCESS_FAILED" | "PROCESS_TIMEOUT") => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    async fn refresh_nvenc(
        &self,
        mut report: CapabilityReport,
        cancel: CancellationToken,
    ) -> Result<CapabilityReport> {
        let phase = cancel.child_token();
        let work = self.observe_nvenc(phase.clone());
        tokio::pin!(work);
        let nvenc = tokio::select! {
            result = &mut work => result?,
            () = tokio::time::sleep(Duration::from_secs(23)) => {
                phase.cancel();
                return match work.await {
                    Err(error) if error.code != "CANCELLED" => Err(error),
                    _ if cancel.is_cancelled() => Err(DomainError::new("CANCELLED", "NVENC probe cancelled")),
                    _ => Err(DomainError::new("PROCESS_TIMEOUT", "NVENC probe exceeded its total budget")),
                };
            }
        };
        let observations = [nvenc.h264_nvenc, nvenc.hevc_nvenc];
        report.hardware = if observations.contains(&Observation::Exercised) {
            Observation::Exercised
        } else if observations.contains(&Observation::Failed) {
            Observation::Failed
        } else {
            Observation::Unavailable
        };
        // Device and driver state can change independently of the executable digests.
        report.nvenc = Some(nvenc);
        Ok(report)
    }

    async fn observe_nvenc(&self, cancel: CancellationToken) -> Result<NvencObservations> {
        self.capability_identities(&cancel).await?;
        let encoders =
            media::listing(self, "-encoders", media::Listing::Codecs, cancel.clone()).await?;
        let mut observations = NvencObservations {
            h264_nvenc: Observation::Unavailable,
            hevc_nvenc: Observation::Unavailable,
        };
        for (probe, result) in [
            (VideoProbe::H264Nvenc, &mut observations.h264_nvenc),
            (VideoProbe::HevcNvenc, &mut observations.hevc_nvenc),
        ] {
            if encoders.contains(probe.codecs().0) {
                *result = self.observe_video(probe, cancel.clone()).await?;
            }
        }
        self.capability_identities(&cancel).await?;
        Ok(observations)
    }

    pub async fn clear_capabilities(
        &self,
        fingerprint: &str,
        cancel: CancellationToken,
    ) -> Result<ClearResult> {
        let mut cache = self.lock_capabilities(&cancel).await?;
        let cleared = cache
            .report
            .as_ref()
            .is_some_and(|report| report.fingerprint == fingerprint);
        if cleared {
            cache.report = None;
        }
        if cleared || self.empty_capability_report().fingerprint == fingerprint {
            cache.epoch = Arc::default();
        }
        Ok(ClearResult { cleared })
    }

    fn empty_capability_report(&self) -> CapabilityReport {
        let fingerprint = nw_domain::projects::hash(
            format!(
                "numera-component-report-v1:{}:{}:{}:{}",
                std::env::consts::OS,
                std::env::consts::ARCH,
                self.ffmpeg.sha256,
                self.ffprobe.sha256
            )
            .as_bytes(),
        );
        let identity = |file: &FileIdentity| ComponentIdentity {
            sha256: file.sha256.clone(),
            bytes: file.bytes.clone(),
        };
        CapabilityReport {
            fingerprint,
            ffmpeg: identity(&self.ffmpeg),
            ffprobe: identity(&self.ffprobe),
            advertised: None,
            cpu_round_trip: Observation::Unknown,
            hardware: Observation::Unknown,
            nvenc: None,
            h264_mirror_receipt: None,
            gpu_acceleration: None,
        }
    }

    async fn lock_capabilities(
        &self,
        cancel: &CancellationToken,
    ) -> Result<tokio::sync::MutexGuard<'_, cache::CacheState>> {
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(cache::cancelled()),
            guard = self.component_capabilities.cache.lock() => Ok(guard),
        }
    }

    async fn encode_capability_frame(
        &self,
        probe: VideoProbe,
        encode: &[String],
        limit: usize,
        cancel: CancellationToken,
    ) -> Result<Vec<u8>> {
        #[cfg(all(windows, target_arch = "x86_64"))]
        if let Some(encoder) = probe.nvidia_encoder() {
            return self
                .encode_native_nvenc_probe(encoder, encode.to_vec(), limit, cancel)
                .await;
        }
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        let _ = probe;
        let ticket = self.process_budget.acquire(&cancel).await?;
        let encoded = process::run_with_output_limits(
            Path::new(&self.ffmpeg.path),
            encode,
            Duration::from_secs(5),
            limit,
            4096,
            cancel,
        )
        .await;
        Ok(ticket.finish(encoded)?.stdout)
    }

    async fn observe_video(
        &self,
        probe: VideoProbe,
        cancel: CancellationToken,
    ) -> Result<Observation> {
        match self.exercise_video(probe, cancel).await {
            Ok(true) => Ok(Observation::Exercised),
            Ok(false) => Ok(Observation::Failed),
            Err(error)
                if matches!(probe, VideoProbe::H264Nvenc | VideoProbe::HevcNvenc)
                    && error.code == "PROCESS_FAILED"
                    && is_missing_nvidia_driver(&error.message) =>
            {
                Ok(Observation::Unavailable)
            }
            Err(error) if matches!(error.code.as_str(), "PROCESS_FAILED" | "PROCESS_TIMEOUT") => {
                Ok(Observation::Failed)
            }
            Err(error) => Err(error),
        }
    }

    async fn exercise_video(&self, probe: VideoProbe, cancel: CancellationToken) -> Result<bool> {
        let ffmpeg = Path::new(&self.ffmpeg.path);
        let (encoder, decoder) = probe.codecs();
        let (source, luma_bytes, tolerance, encode_limit, decode_deadline) = match probe {
            VideoProbe::Ffv1 => ("color=black:s=16x16:r=1:d=1", 16 * 16, 0, 32 * 1024, 5),
            VideoProbe::H264Nvenc | VideoProbe::HevcNvenc => {
                ("color=black:s=256x256:r=1:d=1", 256 * 256, 2, 512 * 1024, 3)
            }
        };
        let encode = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            source,
            "-frames:v",
            "1",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            encoder,
            "-threads",
            "1",
            "-f",
            "matroska",
            "pipe:1",
        ]
        .map(String::from);
        let bytes = self
            .encode_capability_frame(probe, &encode, encode_limit, cancel.clone())
            .await?;
        let input = blocking(move || {
            let mut input = tempfile::tempfile().map_err(io_error)?;
            input.write_all(&bytes).map_err(io_error)?;
            input.rewind().map_err(io_error)?;
            Ok(input)
        })
        .await?;
        let decode = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "fd",
            "-fd",
            "0",
            "-f",
            "matroska",
            "-c:v",
            decoder,
            "-i",
            "fd:",
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(String::from);
        let ticket = self.process_budget.acquire(&cancel).await?;
        let chroma_bytes = luma_bytes / 2;
        let decoded = process::run_readonly(
            ffmpeg,
            &decode,
            Duration::from_secs(decode_deadline),
            luma_bytes + chroma_bytes,
            input,
            cancel,
        )
        .await;
        let planes = ticket.finish(decoded)?.stdout;
        Ok(
            matches!(planes.split_at_checked(luma_bytes), Some((luma, chroma))
            if chroma.len() == chroma_bytes
                && luma.iter().all(|sample| sample.abs_diff(16) <= tolerance)
                && chroma.iter().all(|sample| sample.abs_diff(128) <= tolerance)),
        )
    }
}

fn is_missing_nvidia_driver(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "cannot load libcuda",
        "cannot load nvcuda",
        "cannot load libnvidia-encode",
        "failed loading libcuda",
        "failed loading libnvidia-encode",
        "failed to initialize cuda",
        "libcuda.so",
        "libnvidia-encode",
        "nvcuda.dll",
        "no nvenc capable devices",
        "no capable devices found",
        "driver does not support the required nvenc",
        "minimum required nvidia driver",
        "nvenc_err_no_encode_device",
        "cuda_error_no_device",
        "cuda is not available",
        "open device failed",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::is_missing_nvidia_driver;

    #[test]
    fn missing_nvidia_driver_matches_ffmpeg_9_1_messages() {
        for msg in [
            "Cannot load libcuda.so.1",
            "Cannot load libnvidia-encode.so.1",
            "Failed loading nvcuda.dll",
            "No NVENC capable devices found",
            "Driver does not support the required nvenc API version",
            "Minimum required Nvidia driver is 570.0",
            "NVENC_ERR_NO_ENCODE_DEVICE",
            "failed to initialize CUDA runtime",
            "CUDA_ERROR_NO_DEVICE",
            "CUDA is not available",
            "Open device failed",
        ] {
            assert!(is_missing_nvidia_driver(msg), "expected match for: {msg}");
        }
        for msg in [
            "Invalid data found when processing input",
            "Permission denied",
            "Out of memory during encoding",
        ] {
            assert!(
                !is_missing_nvidia_driver(msg),
                "unexpected match for: {msg}"
            );
        }
    }
}
