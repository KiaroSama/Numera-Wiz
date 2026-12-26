//! Windows-only held-file and independent-child lifetime fixture.
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    os::windows::io::FromRawHandle,
    path::Path,
    process::{Command, ExitCode, Stdio},
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, INVALID_HANDLE_VALUE},
    System::{
        Console::{GetStdHandle, STD_INPUT_HANDLE},
        Threading::GetCurrentProcess,
    },
};

#[expect(
    unsafe_code,
    reason = "Borrow STD_INPUT_HANDLE only for an exact local duplicate owned by the fixture"
)]
fn inherited_input() -> std::io::Result<File> {
    // SAFETY: these calls borrow the current process pseudo handle and the
    // explicitly inherited std input. DuplicateHandle creates a distinct owner.
    let owned = unsafe {
        let stdin = GetStdHandle(STD_INPUT_HANDLE);
        if stdin.is_null() || stdin == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let current = GetCurrentProcess();
        let mut owned = ptr::null_mut();
        if DuplicateHandle(
            current,
            stdin,
            current,
            &mut owned,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        ) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        File::from_raw_handle(owned)
    };
    Ok(owned)
}

fn observe_input() -> std::io::Result<()> {
    let mut input = inherited_input()?;
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    assert_eq!(&bytes, b"seek");
    input.seek(SeekFrom::End(-4))?;
    input.read_exact(&mut bytes)?;
    assert_eq!(&bytes, b"tail");
    let denied = input.write_all(b"not permitted").unwrap_err();
    assert_eq!(denied.kind(), ErrorKind::PermissionDenied);
    Ok(())
}

fn exercise(ready: &Path, release: &Path, extended: bool) -> std::io::Result<()> {
    observe_input()?;
    let visible = std::env::var("CUDA_VISIBLE_DEVICES").unwrap_or_else(|_| "none".into());
    println!("HELD_STDIN {visible}");
    if extended {
        std::io::stdout().write_all(&vec![b'p'; 300 * 1024])?;
    }
    std::io::stdout().flush()?;
    // The descendant deliberately retains none of this session's pipe handles.
    let fixture_bin = if cfg!(windows) {
        "nw-process-fixture.exe"
    } else {
        "nw-process-fixture"
    };
    let current = std::fs::canonicalize(std::env::current_exe()?)?;
    let fixture_dir = current
        .parent()
        .ok_or_else(|| std::io::Error::other("fixture has no parent directory"))?;
    let expected = fixture_dir.join(fixture_bin);
    if current != expected {
        return Err(std::io::Error::other("unexpected fixture executable name"));
    }
    let child = Command::new(fixture_bin)
        .current_dir(fixture_dir)
        .env("PATH", fixture_dir)
        .arg("sleep")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let pending = ready.with_extension("pending");
    fs::write(&pending, child.id().to_string())?;
    fs::rename(pending, ready)?;
    drop(child);

    wait_release(release)
}

fn wait_release(release: &Path) -> std::io::Result<()> {
    wait_release_bounded(release, Duration::from_secs(10))
}

fn wait_release_bounded(release: &Path, duration: Duration) -> std::io::Result<()> {
    let stop = Instant::now() + duration;
    while !release.try_exists()? {
        if Instant::now() >= stop {
            return Err(std::io::Error::new(
                ErrorKind::TimedOut,
                "Fixture release not observed",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let [_, _, ready, release, tail @ ..] = args else {
        return ExitCode::FAILURE;
    };
    if !tail.is_empty() && (tail.len() != 96 || tail.iter().any(|arg| arg != "reviewed-field")) {
        return ExitCode::FAILURE;
    }
    match exercise(Path::new(ready), Path::new(release), !tail.is_empty()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Held input fixture failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn direct_leader(
    ready: &Path,
    primary_release: &Path,
    descendant_release: &str,
    deadline_case: bool,
) -> std::io::Result<()> {
    observe_input()?;
    nw_platform::process::prevent_stdio_inheritance()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    // A descendant with no inherited output readers still belongs to the Job.
    let mode = if deadline_case {
        "direct-progress-descendant-deadline"
    } else {
        "direct-progress-descendant"
    };
    let fixture_bin = if cfg!(windows) {
        "nw-process-fixture.exe"
    } else {
        "nw-process-fixture"
    };
    let current = std::fs::canonicalize(std::env::current_exe()?)?;
    let fixture_dir = current
        .parent()
        .ok_or_else(|| std::io::Error::other("fixture has no parent directory"))?;
    let expected = fixture_dir.join(fixture_bin);
    if current != expected {
        return Err(std::io::Error::other("unexpected fixture executable name"));
    }
    let descendant = Command::new(fixture_bin)
        .current_dir(fixture_dir)
        .env("PATH", fixture_dir)
        .args([mode, descendant_release])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let pending = ready.with_extension("pending");
    fs::write(
        &pending,
        format!("{} {}", std::process::id(), descendant.id()),
    )?;
    fs::rename(pending, ready)?;
    wait_release(primary_release)?;
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(b"frame=1\n")?;
    stdout.flush()?;
    let mut stderr = std::io::stderr().lock();
    stderr.write_all(b"direct-held-progress-diagnostic")?;
    stderr.flush()?;
    drop(descendant);
    Ok(())
}

pub(super) fn direct_progress(args: &[String]) -> ExitCode {
    let result = match args {
        [_, mode, ready, primary, descendant]
            if matches!(
                mode.as_str(),
                "direct-held-progress" | "direct-held-progress-deadline"
            ) =>
        {
            direct_leader(
                Path::new(ready),
                Path::new(primary),
                descendant,
                mode == "direct-held-progress-deadline",
            )
        }
        [_, mode, release] if mode == "direct-progress-descendant" => {
            wait_release(Path::new(release))
        }
        [_, mode, release] if mode == "direct-progress-descendant-deadline" => {
            // Remain alive beyond the supervisor's entire deadline/cleanup budget.
            wait_release_bounded(Path::new(release), Duration::from_secs(30))
        }
        _ => return ExitCode::FAILURE,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Direct progress fixture failed: {error}");
            ExitCode::FAILURE
        }
    }
}
