//! Hosted proof of the WDDM worker's inherited process authority and closure.
use super::super::{OutputPipe, Phase};
use super::{Handle, OwnedChild, Result, error, failure, last_code};
use std::{
    ffi::OsStr,
    mem::ManuallyDrop,
    path::{Path, PathBuf},
    process::ExitStatus,
    ptr,
    time::{Duration, Instant},
};
use tokio::io::AsyncReadExt;
use windows_sys::Win32::{
    Foundation::{
        DuplicateHandle, ERROR_ACCESS_DENIED, HANDLE_FLAG_INHERIT, SetHandleInformation,
        WAIT_TIMEOUT,
    },
    System::Threading::{CreateEventW, EVENT_MODIFY_STATE, GetCurrentProcess, WaitForSingleObject},
};

const DEADLINE: Duration = Duration::from_secs(5);

#[expect(
    unsafe_code,
    reason = "Mark only the optional exact fixture sentinel inside the global launch guard"
)]
pub(in crate::process::media_session::owned_child::windows) fn arm_sentinel(
    sentinel: &Handle,
) -> Result<()> {
    if !sentinel.absent() {
        // SAFETY: the private synthetic event is retained, and the caller
        // holds the same launch guard as the explicit Windows handle list.
        if unsafe {
            SetHandleInformation(sentinel.raw()?, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT)
        } == 0
        {
            return Err(failure("hosted fixture sentinel inheritance", last_code()));
        }
    }
    Ok(())
}

pub(in crate::process::media_session) fn custody_cases() {
    let fixture_name = OsStr::new("nw-process-fixture.exe");
    let program = if let Some(path) = std::env::var_os("NW_WDDM_CUSTODY_FIXTURE") {
        PathBuf::from(path)
    } else {
        assert_ne!(
            std::env::var_os("GITHUB_ACTIONS").as_deref(),
            Some(OsStr::new("true")),
            "Hosted process fixture path is missing"
        );
        // A standalone library test can omit the ordinary Cargo binary.
        let executable = std::env::current_exe().unwrap();
        let directory = executable.parent().unwrap();
        let profile = if directory.ends_with("out")
            && directory
                .ancestors()
                .nth(3)
                .is_some_and(|path| path.ends_with("build"))
        {
            directory.ancestors().nth(4)
        } else {
            directory.parent()
        };
        let Some(profile) = profile else {
            return;
        };
        let program = profile.join(fixture_name);
        if !program.try_exists().unwrap() {
            return;
        }
        program
    };
    assert!(program.is_absolute() && program.file_name() == Some(fixture_name));
    assert!(
        std::fs::symlink_metadata(&program)
            .expect("Read the exact custody fixture")
            .is_file(),
        "The custody fixture must be an ordinary file"
    );
    let program = program
        .canonicalize()
        .expect("Resolve the exact custody fixture");
    assert_eq!(program.file_name(), Some(fixture_name));
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            exercise_failed_output_cancel().await.unwrap();
            let mut cancelled = ManuallyDrop::new(OwnedChild::new());
            let cause = cancelled
                .launch(&program, &["sleep".into()], &|| {
                    Err(error(
                        "CANCELLED",
                        "The native fixture was cancelled before launch",
                    ))
                })
                .map(drop)
                .unwrap_err();
            assert_eq!(cause.code, "CANCELLED");
            assert!(!cancelled.spawned());
            assert!(settle(&mut cancelled, true).await.unwrap().is_none());
            drop(ManuallyDrop::into_inner(cancelled));
            let mut source = ManuallyDrop::new(OwnedChild::new());
            let mut worker = ManuallyDrop::new(OwnedChild::new());
            let result = exercise(&program, &mut source, &mut worker).await;
            let worker_closed = settle(&mut worker, true).await;
            let source_closed = settle(&mut source, true).await;
            // Preserve native storage on an ambiguous completion even in the
            // fixture; only a proven terminal cleanup permits using its destructor.
            if worker_closed.is_ok() {
                drop(ManuallyDrop::into_inner(worker));
            }
            if source_closed.is_ok() {
                drop(ManuallyDrop::into_inner(source));
            }
            assert!(worker_closed.unwrap().is_some());
            assert!(source_closed.unwrap().is_some());
            result.unwrap();
        });
}

async fn exercise_failed_output_cancel() -> Result<()> {
    let mut output = ManuallyDrop::new(OutputPipe::new());
    let observed = async {
        let reader = output.prepare(&uuid::Uuid::new_v4().simple().to_string(), 0)?;
        let end = Instant::now() + DEADLINE;
        loop {
            output.pump(false)?;
            if output.phase == Phase::Read {
                break;
            }
            if Instant::now() >= end {
                return Err(error(
                    "CUSTODY_FIXTURE_TIMEOUT",
                    "An exact native read did not start",
                ));
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let failed = output
            .pump_with_cancel(true, |_| Ok(Some(ERROR_ACCESS_DENIED)))
            .expect_err("The injected cancellation submission must fail");
        assert_eq!(failed.code, "SESSION_NATIVE_FAILED");
        assert!(output.phase == Phase::Read && !output.settled());
        Ok(reader)
    }
    .await;
    let writer = output.writer.close();
    let end = Instant::now() + DEADLINE;
    while !output.settled() && Instant::now() < end {
        // Writer closure completes the exact read even though the cancellation
        // request failed. The output still owns the original OVERLAPPED.
        output.pump(observed.is_err())?;
        if !output.settled() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    let settled = output.settled();
    if settled {
        drop(ManuallyDrop::into_inner(output));
    }
    writer?;
    drop(observed?);
    assert!(
        settled,
        "The original overlapped read did not settle after writer closure"
    );
    Ok(())
}

async fn exercise(program: &Path, source: &mut OwnedChild, worker: &mut OwnedChild) -> Result<()> {
    drop(source.launch(program, &["sleep".into()], &|| Ok(()))?);
    let creation = source.duplicate_query_input(&mut worker.query_input)?;
    let mut event = Handle::default();
    let result = async {
        prepare_sentinel(&mut event, &mut worker.sentinel)?;
        let args = [
            "wddm-custody".into(),
            creation.to_string(),
            (worker.query_input.raw()? as usize).to_string(),
            (worker.sentinel.raw()? as usize).to_string(),
        ];
        let (stdout, stderr) = worker.launch_with_input(program, &args, None, None, &|| Ok(()))?;
        drop(stderr);
        let mut bytes = Vec::new();
        let mut stdout = stdout.take(16);
        let (status, read) = tokio::join!(
            settle(worker, false),
            tokio::time::timeout(DEADLINE, stdout.read_to_end(&mut bytes)),
        );
        if !status?.is_some_and(|status| status.success())
            || !read.is_ok_and(|value| value.is_ok())
            || bytes != b"verified\n"
            || !sentinel_unset(&event)?
        {
            return Err(error(
                "CUSTODY_FIXTURE_FAILED",
                "The worker did not prove query-only inheritance",
            ));
        }
        Ok(())
    }
    .await;
    result.and(event.close())
}

#[expect(
    unsafe_code,
    reason = "Own two exact handles to a synthetic unnamed event with a noninheritable observer"
)]
fn prepare_sentinel(event: &mut Handle, sentinel: &mut Handle) -> Result<()> {
    // SAFETY: create a private manual-reset event, with no inheritance.
    event.adopt(unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) })?;
    let mut duplicate = ptr::null_mut();
    // SAFETY: both pseudo handles identify this process and the exact event
    // remains retained. The duplicate stays noninheritable until guarded launch.
    let current = unsafe { GetCurrentProcess() };
    if unsafe {
        DuplicateHandle(
            current,
            event.raw()?,
            current,
            &mut duplicate,
            EVENT_MODIFY_STATE,
            0,
            0,
        )
    } == 0
    {
        return Err(failure("hosted fixture sentinel duplication", last_code()));
    }
    sentinel.adopt(duplicate)
}

#[expect(
    unsafe_code,
    reason = "Poll the observer's exact synthetic event without blocking"
)]
fn sentinel_unset(event: &Handle) -> Result<bool> {
    // SAFETY: this observer handle points to the private retained event.
    Ok(unsafe { WaitForSingleObject(event.raw()?, 0) } == WAIT_TIMEOUT)
}

async fn settle(child: &mut OwnedChild, cancel: bool) -> Result<Option<ExitStatus>> {
    let end = Instant::now() + DEADLINE;
    loop {
        let outputs = child.pump_outputs(cancel);
        let status = child.observe(cancel);
        if child.settled() && child.outputs_settled() {
            return outputs.and(status);
        }
        if Instant::now() >= end {
            return Err(error(
                "CUSTODY_FIXTURE_TIMEOUT",
                "The fixture Job or native pipe did not settle",
            ));
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
