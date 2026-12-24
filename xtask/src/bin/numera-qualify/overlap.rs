//! Measures and cancels real candidate NVENC processes under the native supervisor.
use crate::{
    decode::{h264_fixture, h264_pixels, h264_stream},
    nvenc::{measure_mirror, paced_args},
    preflight_contract::{
        MEMORY_COUNTER, MEMORY_SCOPE, OVERLAP_FILE_LIMIT as FILE_LIMIT,
        OVERLAP_FRAMES as CONTROL_FRAMES, OVERLAP_INPUT, OVERLAP_SAMPLE_LIMIT, OVERLAP_SCOPE,
        device_memory_args, parse_device_memory,
    },
    windows::{hash_bytes, hash_file, nvidia_program, run},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{DomainError, avc_export::NvidiaBinding, execution::DeadlinePolicy};
use nw_platform::{
    files::DirectoryStamp,
    process::{
        AsyncChunkSink, ClosedSession, MediaProcessSession, RunOutput, SeekableInvocationSpec,
        SessionCharge, SessionFailure, SessionOutput, SessionPolicy, SessionResult, Settlement,
        SinkFuture, StdoutMode,
        wddm_probe::{WddmCapture, WddmPreflightTarget},
    },
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const FIXTURE_LIMIT: u64 = 1024 * 1024;
const FILE_SHARE_READ: u32 = 1;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub(super) use crate::preflight_contract::{
    COMPONENT_MEMORY as DEVICE_MEMORY_CASE, COMPONENT_OVERLAP as CANCELLATION_CASE,
};

#[derive(Default)]
struct Progress {
    frames: AtomicU32,
    active: Arc<AtomicBool>,
    finished: AtomicBool,
}

struct ProgressSink {
    progress: Arc<Progress>,
    pending: Vec<u8>,
    frames: u32,
}

fn progress_error(message: &str) -> DomainError {
    DomainError::new("INVALID_COMPONENT_PROGRESS", message)
}

impl ProgressSink {
    fn line(&mut self) -> nw_domain::Result<()> {
        let line = std::str::from_utf8(&self.pending)
            .map_err(|_| progress_error("FFmpeg progress is not UTF-8"))?;
        let (key, value) = line
            .trim_ascii()
            .split_once('=')
            .ok_or_else(|| progress_error("FFmpeg progress field is malformed"))?;
        match key {
            "frame" => {
                self.frames = value
                    .trim_ascii()
                    .parse()
                    .map_err(|_| progress_error("FFmpeg progress frame count is malformed"))?;
                if self.frames as usize > CONTROL_FRAMES {
                    return Err(progress_error("FFmpeg exceeded the fixed frame count"));
                }
            }
            "progress" => match value {
                "continue" => {
                    self.progress.frames.store(self.frames, Ordering::Release);
                    self.progress
                        .active
                        .store(self.frames > 0, Ordering::Release);
                }
                "end" => {
                    self.progress.frames.store(self.frames, Ordering::Release);
                    self.progress.active.store(false, Ordering::Release);
                }
                _ => return Err(progress_error("FFmpeg progress state is unknown")),
            },
            _ => {}
        }
        self.pending.clear();
        Ok(())
    }
}

impl AsyncChunkSink for ProgressSink {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
        Box::pin(async move {
            for &byte in bytes {
                if byte == b'\n' {
                    self.line()?;
                } else {
                    if self.pending.len() >= 512 {
                        return Err(progress_error("FFmpeg emitted an oversized progress field"));
                    }
                    self.pending.push(byte);
                }
            }
            Ok(())
        })
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(async {
            self.progress.active.store(false, Ordering::Release);
            Ok(())
        })
    }
}

struct Demand {
    output: PathBuf,
    argv: Vec<String>,
    progress: Arc<Progress>,
    stop: CancellationToken,
}

pub(super) struct QualificationCharge;

impl SessionCharge for QualificationCharge {
    // The native registry retains the Job and input. This external harness
    // process has no application scheduler ticket or GPU admission to release.
    fn mark_uncertain(&mut self) {}

    fn release(self: Box<Self>, _: &ClosedSession) {}
}

impl Demand {
    fn new(output: PathBuf) -> Result<Self> {
        let argv = paced_args(&output)?;
        Ok(Self {
            output,
            argv,
            progress: Arc::new(Progress::default()),
            stop: CancellationToken::new(),
        })
    }

    async fn execute(
        &self,
        ffmpeg: &Path,
        executable_sha256: [u8; 32],
        input: File,
        policy: SessionPolicy,
        observer: Option<WddmPreflightTarget>,
    ) -> (SessionResult<SessionOutput>, Option<WddmCapture>) {
        let stdout = StdoutMode::Binary {
            sink: Box::new(ProgressSink {
                progress: self.progress.clone(),
                pending: Vec::new(),
                frames: 0,
            }),
            byte_limit: 64 * 1024,
        };
        let invocation = SeekableInvocationSpec {
            program: ffmpeg.to_owned(),
            args: self.argv.clone(),
            executable_sha256,
            profile_id: "owner-direct-nvenc-overlap-v1".into(),
            compute: None,
        };
        let result = if let Some(observer) = observer {
            let (result, capture) = MediaProcessSession::run_wddm_preflight(
                input,
                invocation,
                stdout,
                policy,
                Box::new(QualificationCharge),
                self.stop.clone(),
                observer,
            )
            .await;
            (result, Some(capture))
        } else {
            let session = MediaProcessSession::spawn_seekable(
                input,
                invocation,
                stdout,
                policy,
                Box::new(QualificationCharge),
                self.stop.clone(),
            )
            .await;
            (
                match session {
                    Ok(session) => session.finish().await,
                    Err(failure) => Err(failure),
                },
                None,
            )
        };
        self.progress.active.store(false, Ordering::Release);
        self.progress.finished.store(true, Ordering::Release);
        result
    }
}

fn held_fixture(path: &Path, identity: &Value) -> Result<File> {
    let bytes = identity["bytes"]
        .as_u64()
        .filter(|bytes| (1..=FIXTURE_LIMIT).contains(bytes))
        .context("Invalid encoded fixture length")?;
    let sha256 = identity["sha256"]
        .as_str()
        .context("Missing encoded fixture SHA-256")?;
    // The encodes each open their own read-only cursor. Sharing permits CPU
    // oracle reads and prevents writers and file replacement while held.
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .security_qos_flags(0)
        .open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file()
            && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && metadata.len() == bytes,
        "The held NVENC input differs from its admitted regular fixture"
    );
    let mut digest = Sha256::new();
    let mut reader = (&mut file).take(bytes + 1);
    let mut buf = [0u8; 64 * 1024];
    let mut copied = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
        copied += n as u64;
    }
    ensure!(
        copied == bytes && hex::encode(digest.finalize()) == sha256,
        "The held NVENC fixture differs from the candidate bytes"
    );
    file.rewind()?;
    Ok(file)
}

pub(super) fn witnessed_result(
    result: SessionResult<SessionOutput>,
) -> Result<(nw_domain::Result<RunOutput>, ClosedSession)> {
    let (output, closed) = match result {
        Ok(SessionOutput { output, closed }) => (Ok(output), closed),
        Err(SessionFailure {
            cause,
            settlement: Settlement::Closed(closed),
        }) => (Err(cause), closed),
        Err(failure) => anyhow::bail!(
            "Native session retained resources after {}",
            failure.cause.code
        ),
    };
    ensure!(
        proved_native_closure(&closed),
        "Native session did not prove that a spawned Windows Job closed ({})",
        output
            .as_ref()
            .err()
            .map_or("completed", |error| error.code.as_str())
    );
    Ok((output, closed))
}

fn proved_native_closure(closed: &ClosedSession) -> bool {
    closed.child_spawned()
        && closed.child_reaped()
        && closed.outputs_joined()
        && closed.namespace_cleaned()
        && closed.coordinator_joined()
}

pub(super) fn closure_receipt(closed: &ClosedSession) -> Value {
    json!({
        "session_id": closed.id().get(),
        "child_spawned": closed.child_spawned(),
        "child_reaped": closed.child_reaped(),
        "outputs_joined": closed.outputs_joined(),
        "namespace_cleaned": closed.namespace_cleaned(),
        "coordinator_joined": closed.coordinator_joined(),
    })
}

async fn device_memory(nvidia: &Path, device: &NvidiaBinding) -> Result<u64> {
    let query = device_memory_args(device);
    let raw = String::from_utf8(run(nvidia, &query, 2, 8192).await?)?;
    parse_device_memory(&raw, device)
}

fn staged_bytes(path: &Path) -> Result<u64> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file(),
                "Unexpected staging entry for NVENC output"
            );
            let bytes = metadata.len();
            ensure!(
                bytes <= FILE_LIMIT,
                "NVENC output exceeded the staged file limit"
            );
            Ok(bytes)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

struct Monitor {
    overlap: Option<(u128, u32, u32)>,
    overlap_vram_bytes: Option<u64>,
    samples: Vec<Value>,
    observed_staged_bytes: u64,
}

async fn monitor_inner(
    nvidia: &Path,
    device: &NvidiaBinding,
    clock: Instant,
    cancelled: &Demand,
    control: &Demand,
) -> Result<Monitor> {
    let mut monitor = Monitor {
        overlap: None,
        overlap_vram_bytes: None,
        samples: Vec::new(),
        observed_staged_bytes: 0,
    };
    for _ in 0..OVERLAP_SAMPLE_LIMIT {
        let active_before = cancelled.progress.active.load(Ordering::Acquire)
            && control.progress.active.load(Ordering::Acquire);
        let memory = device_memory(nvidia, device).await.ok();
        let elapsed = clock.elapsed().as_millis();
        let cancel_frames = cancelled.progress.frames.load(Ordering::Acquire);
        let control_frames = control.progress.frames.load(Ordering::Acquire);
        let overlap = active_before
            && cancelled.progress.active.load(Ordering::Acquire)
            && control.progress.active.load(Ordering::Acquire);
        let pending_bytes = staged_bytes(&cancelled.output)? + staged_bytes(&control.output)?;
        monitor.observed_staged_bytes = monitor.observed_staged_bytes.max(pending_bytes);
        monitor.samples.push(json!({
            "elapsed_ms":elapsed, "device_used_bytes":memory, "staged_file_bytes":pending_bytes,
            "both_encodes_active":overlap, "cancel_frames":cancel_frames, "control_frames":control_frames
        }));
        if overlap && monitor.overlap.is_none() {
            monitor.overlap = Some((elapsed, cancel_frames, control_frames));
            monitor.overlap_vram_bytes = memory;
            cancelled.stop.cancel();
        }
        if cancelled.progress.finished.load(Ordering::Acquire)
            && control.progress.finished.load(Ordering::Acquire)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    ensure!(
        monitor.overlap.is_some(),
        "Both GPU encodes were not observed active (cancel-side frames {}, control frames {})",
        cancelled.progress.frames.load(Ordering::Acquire),
        control.progress.frames.load(Ordering::Acquire)
    );
    Ok(monitor)
}

async fn monitor(
    nvidia: &Path,
    device: &NvidiaBinding,
    clock: Instant,
    cancelled: &Demand,
    control: &Demand,
) -> Result<Monitor> {
    let observed = tokio::time::timeout(
        Duration::from_secs(18),
        monitor_inner(nvidia, device, clock, cancelled, control),
    )
    .await
    .context("The bounded NVENC monitor expired")
    .and_then(|sample| sample);
    if observed.is_err() {
        cancelled.stop.cancel();
        control.stop.cancel();
    }
    observed
}

fn control_benchmark_bytes(stderr: &str) -> Option<u64> {
    // The pinned Windows FFmpeg benchmark takes PeakPagefileUsage from
    // GetProcessMemoryInfo. Its "maxrss" label is not a Windows RSS reading.
    stderr.lines().find_map(|line| {
        let kib: u64 = line
            .trim_ascii()
            .strip_prefix("bench: maxrss=")?
            .strip_suffix("KiB")?
            .parse()
            .ok()?;
        (kib > 0).then(|| kib.checked_mul(1024)).flatten()
    })
}

pub(super) async fn exercise(
    ffmpeg: &Path,
    ffprobe: &Path,
    fixture_root: &Path,
    output: &Path,
    device: &NvidiaBinding,
    image_digests: (&str, &str),
    fixture_record: &Value,
) -> Result<([Value; 2], Option<WddmCapture>)> {
    let (ffmpeg_sha256, harness_sha256) = image_digests;
    let nvidia = nvidia_program()?;
    let root = output.join("nvenc-supervised");
    fs::create_dir(&root)?;
    let fixture_directory = DirectoryStamp::capture_resolved(fixture_root)?;
    let fixture = h264_fixture(fixture_root);
    let fixture_identity = &fixture_record["encoded"];
    let cancelled_input = held_fixture(&fixture, fixture_identity)?;
    let control_input = held_fixture(&fixture, fixture_identity)?;
    fixture_directory.revalidate()?;
    let reference = h264_pixels(ffmpeg, &fixture).await?;
    ensure!(
        fixture_record["cpu_reference_sha256"] == hash_bytes(&reference)
            && fixture_record["decoded_bytes"] == reference.len(),
        "The CPU reference differs from the candidate fixture oracle"
    );
    fixture_directory.revalidate()?;
    let mut executable_sha256 = [0; 32];
    hex::decode_to_slice(ffmpeg_sha256, &mut executable_sha256)
        .context("Invalid admitted FFmpeg SHA-256")?;
    let policy = SessionPolicy::byte_fixture()
        .with_stage_deadline(DeadlinePolicy::Finite { seconds: 25 })?;
    let cancelled = Demand::new(root.join("cancelled-private.mkv"))?;
    let control = Demand::new(root.join("control.mkv"))?;
    let mut harness_digest = [0; 32];
    hex::decode_to_slice(harness_sha256, &mut harness_digest)
        .context("Invalid admitted qualification harness SHA-256")?;
    let peer_closed = Arc::new(AtomicBool::new(false));
    let observer = WddmPreflightTarget {
        harness_sha256: harness_digest,
        gpu: device.device.clone(),
        active_progress: control.progress.active.clone(),
        peer_closed: peer_closed.clone(),
    };
    let baseline = device_memory(&nvidia, device).await.ok();
    let clock = Instant::now();
    let cancelled_run = async {
        let (result, _) = cancelled
            .execute(ffmpeg, executable_sha256, cancelled_input, policy, None)
            .await;
        if let Err(SessionFailure {
            cause,
            settlement: Settlement::Closed(closed),
        }) = &result
            && cause.code == "CANCELLED"
            && proved_native_closure(closed)
        {
            peer_closed.store(true, Ordering::Release);
        }
        result
    };
    let (cancelled_result, (control_result, wddm), observations) = tokio::join!(
        cancelled_run,
        control.execute(
            ffmpeg,
            executable_sha256,
            control_input,
            policy,
            Some(observer)
        ),
        monitor(&nvidia, device, clock, &cancelled, &control),
    );

    // Discard staging only after both owned Jobs are proved closed. A
    // retained coordinator may still hold its file or native operations.
    let (cancelled_result, cancelled_closure) = witnessed_result(cancelled_result)?;
    let (control_result, control_closure) = witnessed_result(control_result)?;
    let partial_bytes = staged_bytes(&cancelled.output);
    if cancelled.output.try_exists()? {
        fs::remove_file(&cancelled.output)?;
    }
    let partial_bytes = partial_bytes?;
    let observations = observations?;
    let (cancel_request_ms, cancelled_frames, control_frames) = observations
        .overlap
        .context("Missing overlapping NVENC frame evidence")?;
    ensure!(
        cancelled_frames > 0
            && control_frames > 0
            && matches!(cancelled_result, Err(ref error) if error.code == "CANCELLED")
            && !cancelled.output.try_exists()?,
        "The owned component session did not record active cancellation and staging cleanup"
    );
    let surviving =
        control_result.map_err(|error| anyhow::anyhow!("NVENC control failed ({})", error.code))?;
    ensure!(
        control.progress.frames.load(Ordering::Acquire) as usize == CONTROL_FRAMES,
        "The independent NVENC control did not finish all planned frames"
    );
    let final_device_bytes = device_memory(&nvidia, device).await.ok();
    let stream = h264_stream(ffprobe, &control.output, CONTROL_FRAMES).await?;
    let pixels = h264_pixels(ffmpeg, &control.output).await?;
    let assessed = measure_mirror(&reference, &pixels)?;
    let (bytes, digest) = hash_file(&control.output)?;
    ensure!(
        bytes <= FILE_LIMIT,
        "The completed NVENC control exceeds the staged file limit"
    );
    let plan = paced_args(Path::new("<private-stage>"))?;
    let input_digest = &fixture_identity["sha256"];
    let resource_complete = baseline.is_some()
        && observations.overlap_vram_bytes.is_some()
        && final_device_bytes.is_some();
    let resources = if resource_complete {
        "supported_and_passed"
    } else {
        "not_run"
    };
    let cases = [
        json!({
            "id":CANCELLATION_CASE, "status":"supported_and_passed", "scope":OVERLAP_SCOPE,
            "ffmpeg_sha256":ffmpeg_sha256, "input_transport":OVERLAP_INPUT,
            "fixture_sha256":input_digest, "command_plan_sha256":hash_bytes(&serde_json::to_vec(&plan)?),
            "cancellation":{"requested_ms":cancel_request_ms,
                "cancelled_frames_observed":cancelled_frames,"control_frames_observed":control_frames,
                "code":"CANCELLED","native_windows_job_closure":closure_receipt(&cancelled_closure),
                "discarded_private_bytes":partial_bytes,"cancelled_output_retained":false},
            "control":{"bytes":bytes,"sha256":digest,"stream":stream,"packet_count":CONTROL_FRAMES,
                "native_windows_job_closure":closure_receipt(&control_closure),
                "first_six_frames_mirror_oracle":assessed}
        }),
        json!({
            "id":DEVICE_MEMORY_CASE, "status":resources, "scope":MEMORY_SCOPE,
            "fixture_sha256":input_digest,
            "device_total_bytes":device.memory_mib*1024*1024,
            "device_before_bytes":baseline,"device_after_bytes":final_device_bytes,
            "overlap_device_used_bytes":observations.overlap_vram_bytes,
            "device_samples":observations.samples,
            "sampled_staged_file_bytes_max":observations.observed_staged_bytes,
            "control_process_ffmpeg_benchmark_bytes":control_benchmark_bytes(&surviving.stderr_tail),
            "control_process_ffmpeg_benchmark_counter":MEMORY_COUNTER,
            "whole_process_tree_rss_bytes":null,
            "reason":(!resource_complete).then_some("NVIDIA did not return all required before, overlap and after device-wide samples")
        }),
    ];
    Ok((cases, wddm))
}
