//! Bounded leaf execution; arguments are never executed as shell text.
mod blocking_consumer;
#[cfg(all(test, unix))]
mod drain_cases;
mod gpu_device;
mod input_relay;
mod launch_admission;
mod media_session;
mod settlement;
#[cfg(all(windows, target_arch = "x86_64", feature = "wddm-preflight"))]
pub mod wddm_probe;
pub use gpu_device::{NvidiaDeviceObservation, observe_nvidia_ada_device, observe_nvidia_device};
pub use launch_admission::{
    NvidiaLateSettlement, OwnerLaunchAdmission, owner_process_quarantined,
    owner_process_recovery_pending, with_owner_launch_admission,
};
#[cfg(windows)]
pub use media_session::SeekableInvocationSpec;
pub use media_session::{
    AsyncChunkSink, ByteInput, ClosedSession, InvocationSpec, MediaProcessSession, PreparedRelays,
    PumpReceipt, RegistryStatus, RelayInputId, SessionArg, SessionCharge, SessionFailure,
    SessionId, SessionOutput, SessionPolicy, SessionResult, Settlement, SinkFuture, StdoutMode,
    reconcile_finished_sessions, session_registry_status,
};
#[cfg(all(windows, target_arch = "x86_64"))]
pub use media_session::{
    ExecutablePin, NativeFrameProbe, NativeFrameReadback, NativeReadyOwnerJob,
    NativeWindowObservation, ReservedNvidiaRun, observe_native_window,
};
#[cfg(test)]
pub(crate) static RELAY_CASE_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(all(test, windows))]
pub(crate) use input_relay::run_native_lifetime_cases;
#[cfg(test)]
pub(crate) use media_session::{direct_cases, foundation_cases};
#[cfg(windows)]
mod windows_launch;
#[cfg(windows)]
mod windows_stdio;
use nw_domain::{DomainError, Result, records::FileIdentity};
use std::{collections::VecDeque, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};
#[cfg(windows)]
use windows_launch::{INHERITANCE_UNCERTAIN, acquire_launch_guard};
#[cfg(windows)]
pub use windows_stdio::prevent_stdio_inheritance;
/// Serialize the short Windows handle-inheritance window across application
/// launch sites. Process execution and pipe draining never hold this guard.
pub fn with_process_launch<T>(launch: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    #[cfg(windows)]
    let _guard = acquire_launch_guard()?;
    launch()
}

#[derive(Debug)]
pub struct RunOutput {
    pub stdout: Vec<u8>,
    pub stderr_tail: String,
    pub exit_code: Option<i32>,
    pub diagnostic_bytes: u64,
}
struct CaptureLimits {
    stdout: usize,
    stderr: usize,
}
impl CaptureLimits {
    fn standard(stdout: usize) -> Self {
        Self {
            stdout,
            stderr: 64 * 1024,
        }
    }
}
async fn capture_stdout<R: AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
) -> Result<settlement::Capture> {
    let mut stdout = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let count = reader
            .read(&mut buffer)
            .await
            .map_err(crate::files::io_error)?;
        if count == 0 {
            let bytes = stdout.len() as u64;
            return Ok((stdout, bytes));
        }
        if count > limit - stdout.len() {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Process stdout exceeded its admitted byte budget",
            ));
        }
        stdout.extend_from_slice(&buffer[..count]);
    }
}

async fn capture_stderr<R: AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
) -> std::io::Result<settlement::Capture> {
    let mut recent = VecDeque::new();
    let mut buffer = [0; 8192];
    let mut bytes = 0u64;
    loop {
        let n = reader.read(&mut buffer).await?;
        if n == 0 {
            return Ok((recent.into_iter().collect(), bytes));
        }
        bytes = bytes.saturating_add(n as u64);
        for value in &buffer[..n] {
            if recent.len() == limit {
                recent.pop_front();
            }
            recent.push_back(*value);
        }
    }
}
pub async fn run(
    program: &Path,
    args: &[String],
    deadline: Duration,
    stdout_limit: usize,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    run_with_stdin(
        program,
        args,
        Some(deadline),
        CaptureLimits::standard(stdout_limit),
        Stdio::null().into(),
        None,
        cancel,
    )
    .await
}

/// Lower the retained raw stderr budget while preserving the shared supervisor.
/// UTF-8 replacement may expand the diagnostic text; raw captured bytes obey this limit.
pub async fn run_with_output_limits(
    program: &Path,
    args: &[String],
    deadline: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    run_with_stdin(
        program,
        args,
        Some(deadline),
        CaptureLimits {
            stdout: stdout_limit,
            stderr: stderr_limit,
        },
        Stdio::null().into(),
        None,
        cancel,
    )
    .await
}

/// Inherit an already-authorized regular file without losing seekability to a pipe.
pub async fn run_readonly(
    program: &Path,
    args: &[String],
    deadline: Duration,
    stdout_limit: usize,
    input: std::fs::File,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    if !input.metadata().map_err(crate::files::io_error)?.is_file() {
        return Err(DomainError::new(
            "INPUT_DENIED",
            "A regular input file is required",
        ));
    }
    run_with_stdin(
        program,
        args,
        Some(deadline),
        CaptureLimits::standard(stdout_limit),
        Stdio::from(input).into(),
        None,
        cancel,
    )
    .await
}

/// Execute an explicit reviewed finite/disabled policy. Service admission owns authority.
pub async fn run_readonly_with_policy(
    program: &Path,
    args: &[String],
    deadline: nw_domain::execution::DeadlinePolicy,
    stdout_limit: usize,
    input: std::fs::File,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    if !input.metadata().map_err(crate::files::io_error)?.is_file() {
        return Err(DomainError::new(
            "INPUT_DENIED",
            "A regular input file is required",
        ));
    }
    run_with_stdin(
        program,
        args,
        deadline.duration()?,
        CaptureLimits::standard(stdout_limit),
        Stdio::from(input).into(),
        None,
        cancel,
    )
    .await
}

/// Check the reviewed executable after acquiring admission, before it starts.
pub async fn run_verified_readonly_with_policy(
    executable: &FileIdentity,
    args: &[String],
    deadline: nw_domain::execution::DeadlinePolicy,
    stdout_limit: usize,
    input: std::fs::File,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    if !input.metadata().map_err(crate::files::io_error)?.is_file() {
        return Err(DomainError::new(
            "INPUT_DENIED",
            "A regular input file is required",
        ));
    }
    run_with_stdin(
        Path::new(&executable.path),
        args,
        deadline.duration()?,
        CaptureLimits::standard(stdout_limit),
        ProcessInput {
            stdin: Stdio::from(input),
            compute: None,
            executable: Some(executable),
        },
        None,
        cancel,
    )
    .await
}

/// A narrow child process visibility setting. The owner must authorize the
/// selected device separately before staging this option.
pub struct ComputeEnvironment {
    nvidia_device: String,
}

impl ComputeEnvironment {
    pub fn nvidia(device: &str) -> Result<Self> {
        validate_gpu_uuid(device)?;
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return Err(DomainError::new(
                "COMPUTE_UNAVAILABLE",
                "This runtime has no qualified Windows x64 NVIDIA launch route",
            ));
        }
        Ok(Self {
            nvidia_device: device.to_owned(),
        })
    }
}

fn validate_gpu_uuid(device: &str) -> Result<()> {
    let uuid = device.strip_prefix("GPU-").ok_or_else(invalid_gpu_uuid)?;
    nw_domain::projects::validate_id(uuid).map_err(|_| invalid_gpu_uuid())
}

fn invalid_gpu_uuid() -> DomainError {
    DomainError::new(
        "VALIDATION_ERROR",
        "Choose a complete lowercase NVIDIA GPU UUID beginning with GPU-",
    )
}

struct ProcessInput<'a> {
    stdin: Stdio,
    compute: Option<&'a ComputeEnvironment>,
    executable: Option<&'a FileIdentity>,
}

impl From<Stdio> for ProcessInput<'_> {
    fn from(stdin: Stdio) -> Self {
        Self {
            stdin,
            compute: None,
            executable: None,
        }
    }
}

pub type ChunkConsumer = Box<dyn FnMut(&[u8]) -> Result<()> + Send>;

const LEGACY_STREAM_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const MAX_VERIFIED_STREAM_BYTES: u64 = 64 * 1024 * 1024 * 1024;

enum StreamConsumer {
    Synchronous(ChunkConsumer),
    Asynchronous(Box<dyn AsyncChunkSink>),
}

struct StreamedOutput {
    max_bytes: u64,
    consumer: StreamConsumer,
}

impl StreamedOutput {
    fn legacy(consumer: ChunkConsumer) -> Self {
        Self {
            max_bytes: LEGACY_STREAM_BYTES,
            consumer: StreamConsumer::Synchronous(consumer),
        }
    }
}

/// Stream a zero-input producer without retaining stdout or inheriting stdin.
pub async fn stream_with_output_limits(
    program: &Path,
    args: &[String],
    deadline: Duration,
    stderr_limit: usize,
    consumer: ChunkConsumer,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    run_with_stdin(
        program,
        args,
        Some(deadline),
        CaptureLimits {
            stdout: 0,
            stderr: stderr_limit,
        },
        Stdio::null().into(),
        Some(StreamedOutput::legacy(consumer)),
        cancel,
    )
    .await
}

/// Drive a bounded asynchronous consumer under the same process-tree supervisor.
pub async fn stream_with_sink(
    program: &Path,
    args: &[String],
    deadline: Duration,
    limits: StreamLimits,
    sink: Box<dyn AsyncChunkSink>,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    stream_input_to_sink(program, args, deadline, limits, Stdio::null(), sink, cancel).await
}

/// Pass only the verified seekable input descriptor to the supervised producer.
pub async fn stream_readonly_with_sink(
    program: &Path,
    args: &[String],
    deadline: Duration,
    limits: StreamLimits,
    input: std::fs::File,
    sink: Box<dyn AsyncChunkSink>,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    if !input.metadata().map_err(crate::files::io_error)?.is_file() {
        return Err(DomainError::new(
            "INPUT_DENIED",
            "A regular input file is required",
        ));
    }
    stream_input_to_sink(
        program,
        args,
        deadline,
        limits,
        Stdio::from(input),
        sink,
        cancel,
    )
    .await
}

async fn stream_input_to_sink(
    program: &Path,
    args: &[String],
    deadline: Duration,
    limits: StreamLimits,
    input: Stdio,
    sink: Box<dyn AsyncChunkSink>,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    if !(1..=MAX_VERIFIED_STREAM_BYTES).contains(&limits.stdout_bytes) {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Reviewed streamed stdout budget is outside its supported range",
        ));
    }
    run_with_stdin(
        program,
        args,
        Some(deadline),
        CaptureLimits {
            stdout: 0,
            stderr: limits.stderr_bytes,
        },
        input.into(),
        Some(StreamedOutput {
            max_bytes: limits.stdout_bytes,
            consumer: StreamConsumer::Asynchronous(sink),
        }),
        cancel,
    )
    .await
}

/// Stream an admitted regular input while lowering only the raw stderr budget.
pub async fn stream_readonly_with_output_limits(
    program: &Path,
    args: &[String],
    deadline: Duration,
    input: std::fs::File,
    stderr_limit: usize,
    consumer: ChunkConsumer,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    stream_verified_readonly(
        program,
        args,
        deadline,
        input,
        StreamLimits {
            stdout_bytes: LEGACY_STREAM_BYTES,
            stderr_bytes: stderr_limit,
        },
        consumer,
        cancel,
    )
    .await
}

pub struct StreamLimits {
    pub stdout_bytes: u64,
    pub stderr_bytes: usize,
}

/// Stream the reviewed byte count through the bounded process supervisor.
pub async fn stream_verified_readonly(
    program: &Path,
    args: &[String],
    deadline: Duration,
    input: std::fs::File,
    limits: StreamLimits,
    consumer: ChunkConsumer,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    if !(1..=MAX_VERIFIED_STREAM_BYTES).contains(&limits.stdout_bytes) {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Reviewed streamed stdout budget is outside its supported range",
        ));
    }
    if !input.metadata().map_err(crate::files::io_error)?.is_file() {
        return Err(DomainError::new(
            "INPUT_DENIED",
            "A regular input file is required",
        ));
    }
    run_with_stdin(
        program,
        args,
        Some(deadline),
        CaptureLimits {
            stdout: 0,
            stderr: limits.stderr_bytes,
        },
        Stdio::from(input).into(),
        Some(StreamedOutput {
            max_bytes: limits.stdout_bytes,
            consumer: StreamConsumer::Synchronous(consumer),
        }),
        cancel,
    )
    .await
}

/// Consume stdout incrementally under the same process-tree and cancellation boundary.
pub async fn stream_readonly(
    program: &Path,
    args: &[String],
    deadline: Duration,
    input: std::fs::File,
    consumer: ChunkConsumer,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    if !input.metadata().map_err(crate::files::io_error)?.is_file() {
        return Err(DomainError::new(
            "INPUT_DENIED",
            "A regular input file is required",
        ));
    }
    run_with_stdin(
        program,
        args,
        Some(deadline),
        CaptureLimits::standard(0),
        Stdio::from(input).into(),
        Some(StreamedOutput::legacy(consumer)),
        cancel,
    )
    .await
}

/// Stream a reviewed policy without accumulating packet output.
pub async fn stream_readonly_with_policy(
    program: &Path,
    args: &[String],
    deadline: nw_domain::execution::DeadlinePolicy,
    input: std::fs::File,
    consumer: ChunkConsumer,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    stream_readonly_with_compute(program, args, deadline, input, None, consumer, cancel).await
}

/// Run a held-file stage with an already approved optional device visibility.
pub async fn stream_readonly_with_compute(
    program: &Path,
    args: &[String],
    deadline: nw_domain::execution::DeadlinePolicy,
    input: std::fs::File,
    compute: Option<&ComputeEnvironment>,
    consumer: ChunkConsumer,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    if compute.is_some() {
        return Err(DomainError::new(
            "COMPUTE_UNAVAILABLE",
            "A device-scoped stage must use the native owned process session",
        ));
    }
    if !input.metadata().map_err(crate::files::io_error)?.is_file() {
        return Err(DomainError::new(
            "INPUT_DENIED",
            "A regular input file is required",
        ));
    }
    run_with_stdin(
        program,
        args,
        deadline.duration()?,
        CaptureLimits::standard(0),
        ProcessInput {
            stdin: Stdio::from(input),
            compute,
            executable: None,
        },
        Some(StreamedOutput::legacy(consumer)),
        cancel,
    )
    .await
}

fn reviewed_stream_bytes(total: u64, count: usize, maximum: u64) -> Result<u64> {
    let total = total
        .checked_add(count as u64)
        .ok_or_else(|| DomainError::new("RESOURCE_LIMIT", "Streamed stdout counter overflow"))?;
    if total > maximum {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Streamed verification stdout exceeded the reviewed byte budget",
        ));
    }
    Ok(total)
}

async fn consume<R: AsyncRead + Unpin>(
    mut reader: R,
    StreamedOutput {
        max_bytes,
        consumer,
    }: StreamedOutput,
    cancel: CancellationToken,
    output_failed: &CancellationToken,
) -> Result<(Vec<u8>, u64)> {
    let mut sink = match consumer {
        StreamConsumer::Synchronous(callback) => {
            return blocking_consumer::consume(reader, max_bytes, callback, cancel, output_failed)
                .await;
        }
        StreamConsumer::Asynchronous(sink) => sink,
    };
    let mut buffer = [0; 8192];
    let mut total = 0u64;
    loop {
        let count = reader
            .read(&mut buffer)
            .await
            .map_err(crate::files::io_error)?;
        if count == 0 {
            tokio::select! {
                result = sink.finish() => result?,
                _ = cancel.cancelled() => return Err(DomainError::new("CANCELLED", "Stream consumption was cancelled")),
            }
            return Ok((Vec::new(), total));
        }
        total = reviewed_stream_bytes(total, count, max_bytes)?;
        tokio::select! {
            result = sink.write(&buffer[..count]) => result?,
            _ = cancel.cancelled() => return Err(DomainError::new("CANCELLED", "Stream consumption was cancelled")),
        }
    }
}

async fn run_with_stdin(
    program: &Path,
    args: &[String],
    deadline: Option<Duration>,
    limits: CaptureLimits,
    input: ProcessInput<'_>,
    consumer: Option<StreamedOutput>,
    cancel: CancellationToken,
) -> Result<RunOutput> {
    let CaptureLimits {
        stdout: stdout_limit,
        stderr: stderr_limit,
    } = limits;
    if deadline.is_some_and(|value| value.is_zero() || value > Duration::from_secs(604800))
        || stdout_limit > 8 * 1024 * 1024
    {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Invalid process deadline or stdout budget",
        ));
    }
    if !(1..=64 * 1024).contains(&stderr_limit) {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Invalid process stderr budget",
        ));
    }
    if !program.is_absolute() {
        return Err(DomainError::new(
            "COMPONENT_UNAVAILABLE",
            "An explicit absolute executable is required",
        ));
    }
    let _cwd = program.parent().ok_or_else(|| {
        DomainError::new(
            "COMPONENT_UNAVAILABLE",
            "Executable parent directory is required",
        )
    })?;
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Media stage cancelled before process launch",
        ));
    }
    let deadline = deadline.map(|duration| tokio::time::Instant::now() + duration);
    let mut child = launch_admission::spawn_owned(program, args, input, deadline, &cancel).await?;
    let stdout = child
        .stdout()
        .take()
        .ok_or_else(|| DomainError::new("PROCESS_CAPTURE_FAILED", "stdout was not captured"))?;
    let stderr = child
        .stderr()
        .take()
        .ok_or_else(|| DomainError::new("PROCESS_CAPTURE_FAILED", "stderr was not captured"))?;
    let output_failed = CancellationToken::new();
    let failed = output_failed.clone();
    let sink_cancel = cancel.child_token();
    let reader_cancel = sink_cancel.clone();
    let out_task = monitored_reader(
        async move {
            if let Some(consumer) = consumer {
                consume(stdout, consumer, reader_cancel, &failed).await
            } else {
                capture_stdout(stdout, stdout_limit).await
            }
        },
        output_failed.clone(),
    );
    let err_task = monitored_reader(capture_stderr(stderr, stderr_limit), output_failed.clone());
    let (status, (stdout, _), (stderr, diagnostic_bytes)) = settlement::complete(
        child.as_mut(),
        async { tokio::join!(out_task, err_task) },
        deadline,
        &cancel,
        &sink_cancel,
        &output_failed,
    )
    .await?;
    let output = RunOutput {
        stdout,
        stderr_tail: String::from_utf8_lossy(&stderr).into_owned(),
        exit_code: status.code(),
        diagnostic_bytes,
    };
    if !status.success() {
        return Err(DomainError::new(
            "PROCESS_FAILED",
            format!(
                "Child exit {:?}; bounded diagnostics: {}",
                output.exit_code, output.stderr_tail
            ),
        ));
    }
    tracing::debug!(
        diagnostic_bytes,
        "Process exited successfully; output still requires semantic verification"
    );
    Ok(output)
}

fn monitored_reader<T: Send + 'static, E: Send + 'static>(
    reader: impl std::future::Future<Output = std::result::Result<T, E>> + Send + 'static,
    failed: CancellationToken,
) -> AbortOnDropHandle<std::result::Result<T, E>> {
    let failure = failed.drop_guard();
    AbortOnDropHandle::new(tokio::spawn(async move {
        let result = reader.await;
        if result.is_ok() {
            drop(failure.disarm());
        }
        result
    }))
}

fn child_environment(command: &mut Command, compute: Option<&ComputeEnvironment>) {
    command.env_clear();
    for key in ["SystemRoot", "WINDIR", "TEMP", "TMP", "LANG"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    if let Some(compute) = compute {
        command.env("CUDA_VISIBLE_DEVICES", &compute.nvidia_device);
    }
}

#[cfg(test)]
pub(crate) fn compute_environment_cases() {
    #[cfg(any(unix, windows))]
    crate::claims::exercise_claim_custody();
    #[cfg(unix)]
    drain_cases::run_cases();
    #[cfg(windows)]
    launch_admission::cancelled_inheritance_wait_case();
    const GPU: &str = "GPU-174da9ba-1922-dc19-0997-122f7926f184";
    gpu_device::observation_cases(GPU);
    #[cfg(all(windows, target_arch = "x86_64"))]
    crate::claims::reservation_cases(GPU);
    for invalid in [
        "0",
        "GPU-",
        "GPU-174DA9BA-1922-DC19-0997-122F7926F184",
        "GPU-174da9ba-1922-dc19-0997-122f7926f184,1",
        "MIG-GPU-174da9ba-1922-dc19-0997-122f7926f184/1/0",
    ] {
        assert_eq!(
            ComputeEnvironment::nvidia(invalid).err().unwrap().code,
            "VALIDATION_ERROR"
        );
    }
    let mut command = Command::new("mock");
    command.env("CUDA_VISIBLE_DEVICES", "untrusted");
    command.env("PATH", "untrusted");
    child_environment(&mut command, None);
    assert!(
        command
            .as_std()
            .get_envs()
            .all(|(name, _)| { name != "CUDA_VISIBLE_DEVICES" && name != "PATH" })
    );
    if cfg!(all(windows, target_arch = "x86_64")) {
        let context = ComputeEnvironment::nvidia(GPU).unwrap();
        child_environment(&mut command, Some(&context));
        assert!(command.as_std().get_envs().any(|(name, value)| {
            name == "CUDA_VISIBLE_DEVICES" && value.is_some_and(|value| value == GPU)
        }));
    } else {
        assert_eq!(
            ComputeEnvironment::nvidia(GPU).err().unwrap().code,
            "COMPUTE_UNAVAILABLE"
        );
    }
}
