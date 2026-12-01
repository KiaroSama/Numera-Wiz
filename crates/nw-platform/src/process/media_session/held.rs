//! Single authorized seekable input using the existing owned native coordinator.
use super::*;
use crate::process::ComputeEnvironment;
use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

/// A frozen native invocation. Original media arrives through an authorized held file.
/// Reserved synthetic probes may leave standard input disconnected.
pub struct SeekableInvocationSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub executable_sha256: [u8; 32],
    pub profile_id: String,
    pub compute: Option<ComputeEnvironment>,
}

impl SeekableInvocationSpec {
    pub const STDOUT_LIMIT: u64 = 32 * 1024 * 1024;
}

enum StandardInput {
    File(File),
    #[cfg(target_arch = "x86_64")]
    Frozen(Box<crate::files::PinnedMediaSource>),
}

impl StandardInput {
    fn file(&self) -> &File {
        match self {
            Self::File(file) => file,
            #[cfg(target_arch = "x86_64")]
            Self::Frozen(source) => source.stamp().held_file(),
        }
    }
}

pub(super) struct Preparation {
    file: Option<StandardInput>,
    invocation: SeekableInvocationSpec,
    stdout: StdoutMode,
}

pub(super) struct Input {
    file: Option<StandardInput>,
    pub(super) compute: Option<ComputeEnvironment>,
    executable: ExecutablePin,
}

impl Input {
    pub(super) fn stdin_file(&self) -> Option<&File> {
        self.file.as_ref().map(StandardInput::file)
    }

    pub(super) fn revalidate_source(&self) -> Result<()> {
        #[cfg(target_arch = "x86_64")]
        if let Some(StandardInput::Frozen(source)) = &self.file {
            source.stamp().revalidate()?;
        }
        Ok(())
    }

    pub(super) fn revalidate_before_resume(&self) -> Result<()> {
        self.executable.revalidate()?;
        self.revalidate_source()
    }
}

struct ExecutablePin {
    directories: Vec<DirectoryStamp>,
    file: SourceStamp,
}

impl ExecutablePin {
    fn capture(program: &Path) -> Result<Self> {
        let parent = program
            .parent()
            .ok_or_else(|| error("PROCESS_LAUNCH_FAILED", "Executable parent missing"))?;
        let mut directories = Vec::new();
        // Keep ordinary ancestor directory names pinned, from the volume inward.
        // The volume root has no filename and cannot be renamed as a directory.
        let mut ancestors: Vec<_> = parent
            .ancestors()
            .take_while(|path| path.file_name().is_some())
            .take(65)
            .collect();
        if ancestors.len() > 64 {
            return Err(error(
                "INVOCATION_DENIED",
                "Executable path exceeds ancestry limits",
            ));
        }
        while let Some(path) = ancestors.pop() {
            directories.push(DirectoryStamp::capture_resolved(path)?);
        }
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(program)
            .map_err(crate::files::io_error)?;
        let file = SourceStamp::capture_open_resolved(program, file)?;
        let pin = Self { directories, file };
        pin.revalidate()?;
        Ok(pin)
    }

    fn revalidate(&self) -> Result<()> {
        for directory in &self.directories {
            directory.revalidate()?;
        }
        self.file.revalidate()
    }
}

impl MediaProcessSession {
    /// Keep the held input, executable, native Job and output operations in
    /// the session registry until the coordinator proves actual settlement.
    pub async fn spawn_seekable(
        input: File,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> SessionResult<Self> {
        Self::spawn_native(
            Some(StandardInput::File(input)),
            invocation,
            stdout,
            policy,
            charge,
            cancel,
        )
        .await
    }

    async fn spawn_native(
        input: Option<StandardInput>,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> SessionResult<Self> {
        let client = registry::admit(
            super::Preparation::Seekable(Preparation {
                file: input,
                invocation,
                stdout,
            }),
            policy,
            charge,
            cancel,
        )?;
        client.phase(true).await?;
        Ok(Self { client })
    }
}

#[cfg(target_arch = "x86_64")]
impl MediaProcessSession {
    /// This wrapper consumes the marker and owns the only admissible receipt.
    /// No independently created or previously closed session can release it.
    pub async fn run_reserved_nvidia(
        input: Option<crate::files::PinnedMediaSource>,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        reservation: crate::claims::NvidiaReservation,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> Result<RunOutput> {
        if !reservation.matches_invocation(
            input.is_some(),
            invocation
                .compute
                .as_ref()
                .map(|compute| compute.nvidia_device.as_str()),
            &invocation.executable_sha256,
            &invocation.profile_id,
        ) {
            // No child was submitted. Retain the marker if this rejected
            // association cannot establish even that bounded cleanup.
            settle_nvidia_reservation(policy, move || {
                let closed = ClosedSession::empty(SessionId(0));
                let released = reservation.release(&closed);
                if released.is_ok() {
                    charge.release(&closed);
                } else {
                    let mut charge = charge;
                    charge.mark_uncertain();
                }
                released
            })
            .await?;
            return Err(error(
                "INVOCATION_DENIED",
                "The NVIDIA invocation differs from its reserved scope",
            ));
        }
        let input = input.map(|source| StandardInput::Frozen(Box::new(source)));
        let session = Self::spawn_native(input, invocation, stdout, policy, charge, cancel).await;
        let outcome = match session {
            Ok(session) => session.finish().await,
            Err(failure) => Err(failure),
        };
        settle_nvidia_reservation(policy, move || match outcome {
            Ok(done) => {
                if !done.closed.child_spawned() {
                    return Err(error(
                        "SESSION_SETTLEMENT_UNCERTAIN",
                        "The GPU invocation has no process closure receipt",
                    ));
                }
                reservation.release(&done.closed)?;
                Ok(done.output)
            }
            Err(failure) => match failure.settlement {
                Settlement::Closed(closed) => {
                    reservation.release(&closed)?;
                    Err(failure.cause)
                }
                Settlement::Retained(_) => Err(error(
                    "SESSION_SETTLEMENT_UNCERTAIN",
                    &format!(
                        "The owned NVIDIA session retained resources after {}",
                        failure.cause.code
                    ),
                )),
            },
        })
        .await
    }
}

#[cfg(target_arch = "x86_64")]
async fn settle_nvidia_reservation<T: Send + 'static>(
    policy: SessionPolicy,
    settle: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    match tokio::time::timeout(
        policy.cleanup_deadline(),
        tokio::task::spawn_blocking(settle),
    )
    .await
    {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(_)) | Err(_) => Err(error(
            "GPU_RESERVATION_UNCERTAIN",
            "The NVIDIA reservation settlement did not finish",
        )),
    }
}

pub(super) async fn drive(
    shared: &Arc<Shared>,
    state: &mut CoordinatorState,
    preparation: Preparation,
) -> Result<()> {
    let Preparation {
        file,
        invocation,
        stdout,
    } = preparation;
    if let Some(file) = &file
        && !file
            .file()
            .metadata()
            .map_err(crate::files::io_error)?
            .is_file()
    {
        return Err(error("INPUT_DENIED", "A held regular file is required"));
    }
    let SeekableInvocationSpec {
        program,
        args,
        executable_sha256,
        profile_id,
        compute,
    } = invocation;
    let executable = ExecutablePin::capture(&program)?;
    let invocation = PreparedInvocation::checked(
        program,
        args,
        executable_sha256,
        &profile_id,
        "<frozen literals; held stdin>",
        256,
        shared,
    )?;
    state.held = Some(Input {
        file,
        compute,
        executable,
    });
    drive_invocation(
        shared,
        state,
        invocation,
        stdout,
        SeekableInvocationSpec::STDOUT_LIMIT,
    )
    .await
}
