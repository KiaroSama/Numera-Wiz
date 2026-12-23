//! Prepare and start a suspended native child under explicit handle custody.
#[cfg(all(test, target_arch = "x86_64"))]
use super::probe;
use super::{
    Attributes, OutputReader, OwnedChild, error, failure, input, last_code,
    launch_text::{command_line, environment, wide},
};
use crate::process::{INHERITANCE_UNCERTAIN, acquire_launch_guard, media_session::held};
use nw_domain::Result;
use std::{path::Path, ptr, sync::atomic::Ordering};
use windows_sys::Win32::{
    Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            EXTENDED_STARTUPINFO_PRESENT, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION,
            ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        },
    },
};

impl OwnedChild {
    pub(in crate::process::media_session) fn launch(
        &mut self,
        program: &Path,
        args: &[String],
        check_cancelled: &dyn Fn() -> Result<()>,
    ) -> Result<(OutputReader, OutputReader)> {
        self.launch_with_input(program, args, None, None, check_cancelled)
    }

    pub(in crate::process::media_session) fn launch_seekable(
        &mut self,
        program: &Path,
        args: &[String],
        held: &held::Input,
        check_cancelled: &dyn Fn() -> Result<()>,
    ) -> Result<(OutputReader, OutputReader)> {
        self.launch_with_input(program, args, Some(held), None, check_cancelled)
    }

    #[expect(
        unsafe_code,
        reason = "Create a suspended process with explicit argv/environment/stdio whitelist; retain raw process/thread/job before any fallible assignment or resume"
    )]
    pub(super) fn launch_with_input(
        &mut self,
        program: &Path,
        args: &[String],
        held: Option<&held::Input>,
        worker_pin: Option<&held::ExecutablePin>,
        check_cancelled: &dyn Fn() -> Result<()>,
    ) -> Result<(OutputReader, OutputReader)> {
        let application = wide(program.as_os_str())?;
        let cwd = wide(
            program
                .parent()
                .ok_or_else(|| error("PROCESS_LAUNCH_FAILED", "Executable parent missing"))?
                .as_os_str(),
        )?;
        let mut command_line = command_line(program, args)?;
        let environment = if held.is_some_and(|input| !input.inherit_base_environment) {
            vec![0, 0]
        } else {
            environment(held.and_then(|held| held.compute.as_ref()))?
        };
        // SAFETY: unnamed noninherited private job; stored immediately.
        self.job
            .adopt(unsafe { CreateJobObjectW(ptr::null(), ptr::null()) })?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: exact typed structure/size; no breakaway permission is enabled.
        if unsafe {
            SetInformationJobObject(
                self.job.raw()?,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        } == 0
        {
            return Err(failure("job limits", last_code()));
        }
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let stdout = self.outputs[0].prepare(&nonce, 0)?;
        let stderr = self.outputs[1].prepare(&nonce, 1)?;
        if let Some(held) = held {
            held.revalidate_source()?;
        }
        self.stdin = input::prepare(held.and_then(held::Input::stdin_file))?;
        let mut handles = [
            self.stdin.raw()?,
            self.outputs[0].writer.raw()?,
            self.outputs[1].writer.raw()?,
            ptr::null_mut(),
        ];
        let handles = if self.query_input.absent() {
            &handles[..3]
        } else {
            handles[3] = self.query_input.raw()?;
            &handles[..]
        };
        let mut attributes = Attributes::with_handles(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles)?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles[0];
        startup.StartupInfo.hStdOutput = handles[1];
        startup.StartupInfo.hStdError = handles[2];
        startup.lpAttributeList = attributes.pointer();
        let mut information = PROCESS_INFORMATION::default();
        let guard = acquire_launch_guard().map_err(crate::files::io_error)?;
        check_cancelled()?;
        // If interrupted before every parent copy is closed, all later launch
        // sites refuse admission rather than inherit a live output writer.
        INHERITANCE_UNCERTAIN.store(true, Ordering::Release);
        let inherited = handles.iter().try_for_each(|handle| {
            // SAFETY: the short global launch guard owns this inheritance window.
            if unsafe { SetHandleInformation(*handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) }
                == 0
            {
                Err(failure("explicit handle inheritance", last_code()))
            } else {
                Ok(())
            }
        });
        #[cfg(all(test, target_arch = "x86_64"))]
        let inherited = inherited.and_then(|()| probe::arm_sentinel(&self.sentinel));
        let launched = inherited.and_then(|()| {
            check_cancelled()?;
            // SAFETY: all strings, environment, attribute backing and handles
            // are stable. No application code executes before Job assignment.
            if unsafe {
                CreateProcessW(
                    application.as_ptr(),
                    command_line.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    1,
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
            // No fallible wrapper/registration can consume these native owners.
            self.process.value = Some(information.hProcess as usize);
            self.thread.value = Some(information.hThread as usize);
            self.spawned = true;
            Ok(())
        });
        // Close every inheritable parent copy even when a preceding close fails.
        let stdin_close = self.stdin.close();
        let stdout_close = self.outputs[0].writer.close();
        let stderr_close = self.outputs[1].writer.close();
        let query_close = self.query_input.close();
        #[cfg(all(test, target_arch = "x86_64"))]
        let query_close = query_close.and(self.sentinel.close());
        if stdin_close.is_ok()
            && stdout_close.is_ok()
            && stderr_close.is_ok()
            && query_close.is_ok()
        {
            INHERITANCE_UNCERTAIN.store(false, Ordering::Release);
        }
        drop(guard);
        launched?;
        stdin_close?;
        stdout_close?;
        stderr_close?;
        query_close?;
        // SAFETY: exact retained suspended primary and live private Job.
        if unsafe { AssignProcessToJobObject(self.job.raw()?, self.process.raw()?) } == 0 {
            return Err(failure("AssignProcessToJobObject", last_code()));
        }
        self.assigned = true;
        if let Some(held) = held {
            held.revalidate_before_resume()?;
        }
        if let Some(worker) = worker_pin {
            worker.revalidate()?;
        }
        check_cancelled()?;
        // SAFETY: this is the original CREATE_SUSPENDED primary thread. Only a
        // previous count of1 proves our single resume enabled execution.
        let resumed = unsafe { ResumeThread(self.thread.raw()?) };
        if resumed != 1 {
            return Err(failure(
                "ResumeThread",
                if resumed == u32::MAX {
                    last_code()
                } else {
                    resumed
                },
            ));
        }
        self.thread.close()?;
        Ok((stdout, stderr))
    }
}
