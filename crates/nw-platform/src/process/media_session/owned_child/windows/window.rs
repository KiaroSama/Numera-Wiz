//! Candidate qualification on the signed-in Windows desktop.
#[cfg(feature = "owner-job-census")]
mod job_census;
mod readback;
mod readiness;

#[cfg(test)]
pub(in crate::process::media_session) fn readback_cases() {
    readback::readback_cases();
    #[cfg(feature = "owner-job-census")]
    job_census::cases();
}
pub use readback::{NativeFrameProbe, NativeFrameReadback};

use super::{Attributes, failure, last_code, launch_text};
use crate::{
    files::DirectoryStamp,
    process::media_session::{error, held::ExecutablePin},
};
use nw_domain::Result;
use std::{
    mem::{size_of, size_of_val},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr, thread,
    time::{Duration, Instant},
};
#[cfg(not(feature = "owner-job-census"))]
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    System::{
        JobObjects::{
            IsProcessInJob, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JobObjectBasicAccountingInformation, QueryInformationJobObject, TerminateJobObject,
        },
        RemoteDesktop::{
            ProcessIdToSessionId, WTSActive, WTSConnectState, WTSFreeMemory,
            WTSQuerySessionInformationW,
        },
        StationsAndDesktops::{
            CloseDesktop, DESKTOP_READOBJECTS, GetProcessWindowStation, GetThreadDesktop,
            GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcessId, GetCurrentThreadId,
            PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, ResumeThread, STARTUPINFOEXW,
            WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{
        EnumThreadWindows, GW_OWNER, GetClientRect, GetWindow, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible,
    },
};

const STARTUP_LIMIT: Duration = Duration::from_secs(30);
const CLOSURE_LIMIT: Duration = Duration::from_secs(5);
const SAMPLE_INTERVAL: Duration = Duration::from_millis(100);
const READBACK_WAIT: Duration = Duration::from_secs(2);

/// Counts for the corroborated desktop and owner while the window is ready.
pub struct NativeReadyOwnerJob {
    pub active_processes: u32,
    pub total_processes: u32,
    pub observed_ms: u64,
    #[cfg(feature = "owner-job-census")]
    owner_pid: u32,
}

/// Complete resident-memory samples from the same ready private Job.
#[cfg(feature = "owner-job-census")]
pub struct NativeReadyFootprint {
    pub samples: Vec<(u64, u64)>,
    pub sample_interval_ms: u64,
    pub max_sample_skew_ms: u64,
}

/// Kept separate from normal process, media, and release qualification.
pub enum NativeWindowObservation {
    NoInteractiveDesktop,
    DesktopBecameUnavailable,
    NoOwnedWindow,
    NoInitialOwnerCommand,
    ApplicationExited,
    WindowAndJobClosed {
        startup_ms: u64,
        closure_ms: u64,
        readback: Option<NativeFrameReadback>,
        ready_owner_job: Option<NativeReadyOwnerJob>,
        #[cfg(feature = "owner-job-census")]
        ready_footprint: Option<std::result::Result<NativeReadyFootprint, &'static str>>,
    },
}

enum Startup {
    DesktopDisconnected,
    TimedOut,
    NoInitialOwnerCommand,
    Exited,
    Window {
        startup_ms: u64,
        readback: Option<NativeFrameReadback>,
        ready_owner_job: Option<NativeReadyOwnerJob>,
        #[cfg(feature = "owner-job-census")]
        window: HWND,
    },
}

#[expect(
    unsafe_code,
    reason = "Read only the fixed Windows object name for the current session check"
)]
fn object_named(object: HANDLE, expected: &str) -> bool {
    if object.is_null() {
        return false;
    }
    let mut name = [0u16; 32];
    let mut needed = 0;
    // SAFETY: the caller supplies a live desktop or station. The buffer is writable.
    if unsafe {
        GetUserObjectInformationW(
            object,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &mut needed,
        )
    } == 0
    {
        return false;
    }
    name.iter()
        .copied()
        .take_while(|unit| *unit != 0)
        .eq(expected.encode_utf16())
}

#[expect(
    unsafe_code,
    reason = "Observe only WTS connection state and the default input desktop, without changing desktops"
)]
fn active_desktop(session: u32) -> bool {
    let mut information = ptr::null_mut();
    let mut bytes = 0;
    // SAFETY: the API returns an owned WTS buffer with the requested enum value.
    let active = unsafe {
        let queried = WTSQuerySessionInformationW(
            ptr::null_mut(),
            session,
            WTSConnectState,
            &mut information,
            &mut bytes,
        );
        let active = queried != 0
            && !information.is_null()
            && bytes as usize == size_of::<i32>()
            && information.cast::<i32>().read_unaligned() == WTSActive;
        if !information.is_null() {
            WTSFreeMemory(information.cast());
        }
        active
    };
    if !active {
        return false;
    }
    // SAFETY: current station and thread desktop are borrowed from this process.
    if !unsafe {
        object_named(GetProcessWindowStation(), "WinSta0")
            && object_named(GetThreadDesktop(GetCurrentThreadId()), "Default")
    } {
        return false;
    }
    // SAFETY: read the input desktop name and close only the handle opened here.
    unsafe {
        let input = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if input.is_null() {
            return false;
        }
        let default = object_named(input, "Default");
        let closed = CloseDesktop(input) != 0;
        default && closed
    }
}

#[expect(
    unsafe_code,
    reason = "Query the numeric session of an owned or current PID"
)]
fn process_session(process: u32) -> Option<u32> {
    let mut session = 0;
    // SAFETY: a writable session ID stays live for the documented synchronous call.
    (unsafe { ProcessIdToSessionId(process, &mut session) } != 0 && session != 0).then_some(session)
}

#[expect(
    unsafe_code,
    reason = "Read this process ID before checking its interactive session"
)]
fn current_session() -> Option<u32> {
    // SAFETY: the current process ID accessor has no caller-owned storage.
    process_session(unsafe { GetCurrentProcessId() })
}

struct Scan {
    process: u32,
    thread: u32,
    visible: HWND,
}

#[expect(
    unsafe_code,
    reason = "Inspect only windows belonging to the retained GUI primary process and thread"
)]
unsafe extern "system" fn inspect_window(window: HWND, state: LPARAM) -> i32 {
    // SAFETY: EnumThreadWindows invokes this synchronously with the live mutable Scan.
    let state = unsafe { &mut *(state as *mut Scan) };
    let mut process = 0;
    // SAFETY: only ask about visibility and bounds after exact lifetime IDs match.
    if unsafe { GetWindowThreadProcessId(window, &mut process) } == state.thread
        && process == state.process
    {
        let mut client = RECT::default();
        let mut cloaked = 0_u32;
        // SAFETY: User32 owns the HWND; it is used only for read-only checks.
        if unsafe {
            IsWindowVisible(window) != 0
                && IsIconic(window) == 0
                && GetWindow(window, GW_OWNER).is_null()
                && GetClientRect(window, &mut client) != 0
                && client.right > client.left
                && client.bottom > client.top
                && DwmGetWindowAttribute(
                    window,
                    DWMWA_CLOAKED as u32,
                    (&mut cloaked as *mut u32).cast(),
                    size_of::<u32>() as u32,
                ) == 0
                && cloaked == 0
        } {
            state.visible = window;
        }
    }
    1
}

struct GuiJob {
    #[cfg(not(feature = "owner-job-census"))]
    job: OwnedHandle,
    #[cfg(feature = "owner-job-census")]
    job: job_census::QualificationJob,
    primary: OwnedHandle,
    thread: OwnedHandle,
    process_id: u32,
    thread_id: u32,
}

impl GuiJob {
    #[expect(
        unsafe_code,
        reason = "Atomically launch the verified suspended primary in an unnamed private kill-on-close Job"
    )]
    fn create(program: &Path, data: &Path, readback_nonce: Option<&str>) -> Result<Self> {
        let application = launch_text::wide(program.as_os_str())?;
        let program_parent = program
            .parent()
            .ok_or_else(|| error("INVOCATION_DENIED", "Package executable parent is absent"))?;
        let cwd = launch_text::wide(program_parent.as_os_str())?;
        let data = data
            .to_str()
            .ok_or_else(|| error("INVOCATION_DENIED", "Qualification root is not UTF-8"))?;
        let mut command_line =
            launch_text::command_line(program, &["--data-dir".into(), data.into()])?;
        let environment = launch_text::window_environment(readback_nonce)?;
        #[cfg(feature = "owner-job-census")]
        let job = job_census::QualificationJob::create().map_err(|_| {
            error(
                "SESSION_NATIVE_FAILED",
                "Private qualification Job setup failed",
            )
        })?;
        #[cfg(not(feature = "owner-job-census"))]
        let job = {
            // SAFETY: no name, inherited handle, or custom security descriptor is supplied.
            let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if raw.is_null() {
                return Err(failure("CreateJobObjectW", last_code()));
            }
            // SAFETY: the successful create transferred one unique closeable Job handle.
            let job = unsafe { OwnedHandle::from_raw_handle(raw) };
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the exact typed limit is readable for the synchronous call.
            if unsafe {
                SetInformationJobObject(
                    raw,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of_val(&limits) as u32,
                )
            } == 0
            {
                return Err(failure("job limits", last_code()));
            }
            job
        };
        let jobs = [job.as_raw_handle()];
        let mut attributes = Attributes::with_handles(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of_val(&startup) as u32;
        startup.lpAttributeList = attributes.pointer();
        let mut information = PROCESS_INFORMATION::default();
        // SAFETY: exact host strings are live. The atomic Job attribute prevents
        // an untracked suspended process, and the inherited handle list is empty.
        if unsafe {
            CreateProcessW(
                application.as_ptr(),
                command_line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                CREATE_SUSPENDED
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT
                    | EXTENDED_STARTUPINFO_PRESENT,
                environment.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut information,
            )
        } == 0
        {
            return Err(failure("CreateProcessW", last_code()));
        }
        // SAFETY: on success CreateProcessW returns two new unique handles.
        Ok(Self {
            job,
            primary: unsafe { OwnedHandle::from_raw_handle(information.hProcess) },
            thread: unsafe { OwnedHandle::from_raw_handle(information.hThread) },
            process_id: information.dwProcessId,
            thread_id: information.dwThreadId,
        })
    }

    #[expect(
        unsafe_code,
        reason = "Verify private Job membership before resuming the exact primary"
    )]
    fn resume(&self, session: u32) -> Result<()> {
        let mut member = 0;
        // SAFETY: this Job and primary remain owned; the result is writable.
        if unsafe {
            IsProcessInJob(
                self.primary.as_raw_handle(),
                self.job.as_raw_handle(),
                &mut member,
            )
        } == 0
            || member == 0
            || process_session(self.process_id) != Some(session)
        {
            return Err(error(
                "SESSION_NATIVE_FAILED",
                "GUI primary ownership differs",
            ));
        }
        // SAFETY: the exact successfully created primary is still suspended.
        if unsafe { ResumeThread(self.thread.as_raw_handle()) } != 1 {
            return Err(failure("ResumeThread", last_code()));
        }
        Ok(())
    }

    #[expect(
        unsafe_code,
        reason = "Poll the exact held primary without a cached process result"
    )]
    fn primary_exited(&self) -> Result<bool> {
        // SAFETY: the exact primary remains owned during the nonblocking wait.
        match unsafe { WaitForSingleObject(self.primary.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(failure("GUI primary wait", last_code())),
        }
    }

    #[expect(
        unsafe_code,
        reason = "Enumerate only the exact retained application GUI thread synchronously"
    )]
    fn owned_visible_window(&self) -> Option<HWND> {
        let mut scan = Scan {
            process: self.process_id,
            thread: self.thread_id,
            visible: ptr::null_mut(),
        };
        // SAFETY: the callback is synchronous and borrows only scan for the call.
        unsafe {
            EnumThreadWindows(
                self.thread_id,
                Some(inspect_window),
                (&mut scan as *mut Scan) as LPARAM,
            );
        }
        (!scan.visible.is_null()).then_some(scan.visible)
    }

    #[expect(
        unsafe_code,
        reason = "Read the active and cumulative process counts from the original private Job"
    )]
    fn accounting(&self) -> Result<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION> {
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let mut returned = 0;
        // SAFETY: typed writable structure and length remain live for the call.
        if unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&accounting) as u32,
                &mut returned,
            )
        } == 0
            || returned as usize != size_of_val(&accounting)
        {
            return Err(failure("GUI Job accounting", last_code()));
        }
        Ok(accounting)
    }

    #[expect(
        unsafe_code,
        reason = "Terminate only the retained private Job and observe it empty"
    )]
    fn close(&self) -> Result<(u64, u32)> {
        let started = Instant::now();
        // SAFETY: this qualification owns the unnamed Job and its only children.
        if self.accounting()?.ActiveProcesses != 0
            && unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0
            && self.accounting()?.ActiveProcesses != 0
        {
            return Err(failure("GUI Job termination", last_code()));
        }
        while started.elapsed() < CLOSURE_LIMIT {
            if self.primary_exited()? {
                let accounting = self.accounting()?;
                if accounting.ActiveProcesses == 0 && self.owned_visible_window().is_none() {
                    return Ok((
                        started.elapsed().as_millis() as u64,
                        accounting.TotalProcesses,
                    ));
                }
            }
            thread::sleep(SAMPLE_INTERVAL);
        }
        Err(error(
            "TREE_SETTLEMENT_UNCERTAIN",
            "GUI Job closure remained uncertain",
        ))
    }

    fn startup(
        &self,
        session: u32,
        root: &DirectoryStamp,
        readback_nonce: Option<&str>,
    ) -> Result<Startup> {
        let started = Instant::now();
        let mut previous = None;
        let mut owned_window_seen = false;
        while started.elapsed() < STARTUP_LIMIT {
            if !active_desktop(session) {
                return Ok(Startup::DesktopDisconnected);
            }
            if self.primary_exited()? {
                return Ok(Startup::Exited);
            }
            let visible = self.owned_visible_window();
            if let Some(window) = visible
                && previous == visible
            {
                owned_window_seen = true;
                if readiness::initial_owner_command(root, self.process_id)?
                    && started.elapsed() < STARTUP_LIMIT
                    && !self.primary_exited()?
                    && active_desktop(session)
                    && self.owned_visible_window() == Some(window)
                {
                    let ready = Instant::now();
                    let startup = ready.duration_since(started);
                    if startup >= STARTUP_LIMIT {
                        break;
                    }
                    let startup_ms = startup.as_millis() as u64;
                    let ready_owner_job = readback_nonce.and_then(|nonce| {
                        self.ready_owner_job(session, root, window, nonce, started)
                    });
                    let readback = readback_nonce.and_then(|nonce| {
                        self.readback(session, root, window, nonce, started, ready)
                    });
                    return Ok(Startup::Window {
                        startup_ms,
                        readback,
                        ready_owner_job,
                        #[cfg(feature = "owner-job-census")]
                        window,
                    });
                }
            }
            previous = visible;
            thread::sleep(SAMPLE_INTERVAL);
        }
        Ok(if owned_window_seen {
            Startup::NoInitialOwnerCommand
        } else {
            Startup::TimedOut
        })
    }
    fn ready_owner_job(
        &self,
        session: u32,
        root: &DirectoryStamp,
        window: HWND,
        nonce: &str,
        started: Instant,
    ) -> Option<NativeReadyOwnerJob> {
        let ready_pair = || {
            if started.elapsed() >= STARTUP_LIMIT
                || !active_desktop(session)
                || process_session(self.process_id) != Some(session)
                || self.primary_exited().ok()?
                || self.owned_visible_window() != Some(window)
            {
                return None;
            }
            self.accounting()
                .ok()
                .filter(|job| job.ActiveProcesses == 2 && job.TotalProcesses == 2)
        };
        ready_pair()?;
        // The GUI launched this exact child in its non-breakaway Job.
        let owner = readback::observed_owner_spawn(root, nonce, self.process_id).ok()??;
        if process_session(owner) != Some(session)
            || !readiness::observed_owner_command(root, self.process_id, owner).ok()?
        {
            return None;
        }
        let accounting = ready_pair()?;
        let elapsed = started.elapsed();
        (elapsed < STARTUP_LIMIT).then_some(NativeReadyOwnerJob {
            active_processes: accounting.ActiveProcesses,
            total_processes: accounting.TotalProcesses,
            observed_ms: elapsed.as_millis() as u64,
            #[cfg(feature = "owner-job-census")]
            owner_pid: owner,
        })
    }
    fn readback(
        &self,
        session: u32,
        root: &DirectoryStamp,
        window: HWND,
        nonce: &str,
        started: Instant,
        ready: Instant,
    ) -> Option<NativeFrameReadback> {
        let deadline = (ready + READBACK_WAIT).min(started + STARTUP_LIMIT);
        while Instant::now() < deadline {
            if !active_desktop(session)
                || process_session(self.process_id) != Some(session)
                || self.primary_exited().ok()?
                || self.owned_visible_window() != Some(window)
            {
                return None;
            }
            match readback::observe(root, nonce, self.process_id) {
                Ok(Some(mut record)) => {
                    if self.primary_exited().ok()?
                        || !active_desktop(session)
                        || process_session(self.process_id) != Some(session)
                        || self.owned_visible_window() != Some(window)
                    {
                        return None;
                    }
                    let observed = Instant::now();
                    record.observed_ms = observed.duration_since(started).as_millis() as u64;
                    return (observed < deadline).then_some(record);
                }
                Ok(None) => thread::sleep(SAMPLE_INTERVAL),
                Err(_) => return None,
            }
        }
        None
    }
}

/// Start only the held candidate in its own interactive Windows data root.
/// The receipt exposes neither window content nor reusable native identities.
pub fn observe_native_window(
    program: &Path,
    expected_sha256: &[u8; 32],
    reports: &Path,
    observe_readback: bool,
) -> Result<NativeWindowObservation> {
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        return Ok(NativeWindowObservation::NoInteractiveDesktop);
    }
    let Some(session) = current_session().filter(|session| active_desktop(*session)) else {
        return Ok(NativeWindowObservation::NoInteractiveDesktop);
    };
    let pin = ExecutablePin::capture(program)?;
    pin.require_sha256(expected_sha256)?;
    let new = reports.join(format!("native-window-{}", uuid::Uuid::new_v4().simple()));
    let root = DirectoryStamp::capture_resolved(&crate::security::private_directory(&new)?)?;
    root.for_each_entry(|_| {
        Err(error(
            "TARGET_CHANGED",
            "GUI qualification root is not empty",
        ))
    })?;
    if !active_desktop(session) {
        return Ok(NativeWindowObservation::DesktopBecameUnavailable);
    }
    let nonce = observe_readback
        .then(|| readback::prepare(&root))
        .and_then(Result::ok);
    let child = GuiJob::create(program, root.path(), nonce.as_deref())?;
    let observation = (|| {
        pin.revalidate()?;
        root.revalidate()?;
        if !active_desktop(session) {
            return Ok(Startup::DesktopDisconnected);
        }
        child.resume(session)?;
        child.startup(session, &root, nonce.as_deref())
    })();
    #[cfg(feature = "owner-job-census")]
    let ready_footprint = observe_readback.then(|| match &observation {
        Ok(Startup::Window {
            readback: Some(_),
            ready_owner_job: Some(ready),
            window,
            ..
        }) => job_census::sample_ready(&child.job, child.process_id, ready.owner_pid, || {
            active_desktop(session)
                && process_session(child.process_id) == Some(session)
                && process_session(ready.owner_pid) == Some(session)
                && child.owned_visible_window() == Some(*window)
                && root.revalidate().is_ok()
        }),
        _ => Err(job_census::NOT_READY),
    });
    let (closure_ms, closed_job_total) = child.close()?;
    Ok(match observation? {
        Startup::Window {
            startup_ms,
            readback,
            ready_owner_job,
            ..
        } => NativeWindowObservation::WindowAndJobClosed {
            startup_ms,
            closure_ms,
            readback,
            ready_owner_job: ready_owner_job
                .filter(|ready| ready.total_processes == closed_job_total),
            #[cfg(feature = "owner-job-census")]
            ready_footprint: ready_footprint.map(|receipt| {
                receipt.and_then(|receipt| {
                    if closed_job_total == 2 {
                        Ok(receipt)
                    } else {
                        Err(job_census::MEMBER_CHANGE)
                    }
                })
            }),
        },
        Startup::DesktopDisconnected => NativeWindowObservation::DesktopBecameUnavailable,
        Startup::TimedOut => NativeWindowObservation::NoOwnedWindow,
        Startup::NoInitialOwnerCommand => NativeWindowObservation::NoInitialOwnerCommand,
        Startup::Exited => NativeWindowObservation::ApplicationExited,
    })
}
