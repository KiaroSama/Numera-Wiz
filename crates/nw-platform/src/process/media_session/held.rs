//! Single authorized seekable input using the existing owned native coordinator.
use super::*;
use crate::process::ComputeEnvironment;
use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

/// A frozen invocation whose only input is the caller's already-authorized
/// regular file on standard input. There is no input-path or shell expansion.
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

pub(super) struct Preparation {
    file: File,
    invocation: SeekableInvocationSpec,
    stdout: StdoutMode,
}

pub(super) struct Input {
    pub(super) file: File,
    pub(super) compute: Option<ComputeEnvironment>,
    executable: ExecutablePin,
}

impl Input {
    pub(super) fn revalidate_executable(&self) -> Result<()> {
        self.executable.revalidate()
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
    if !file.metadata().map_err(crate::files::io_error)?.is_file() {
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
