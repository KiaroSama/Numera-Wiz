//! Synthetic Windows child that exercises the inherited query-only handle.
use std::{io::Write, process::ExitCode};
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, FILETIME, GetLastError, HANDLE, WAIT_FAILED},
    System::Threading::{GetProcessTimes, SetEvent, TerminateProcess, WaitForSingleObject},
};

pub(super) fn verify(args: &[String]) -> ExitCode {
    let [_, _, creation, query, sentinel] = args else {
        return ExitCode::FAILURE;
    };
    let (Ok(creation), Ok(query), Ok(sentinel)) = (
        creation.parse::<u64>(),
        query.parse::<usize>(),
        sentinel.parse::<usize>(),
    ) else {
        return ExitCode::FAILURE;
    };
    if creation != 0
        && query != 0
        && sentinel != 0
        && query != sentinel
        && check(creation, query as HANDLE, sentinel as HANDLE)
        && std::io::stdout().lock().write_all(b"verified\n").is_ok()
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[expect(
    unsafe_code,
    reason = "Check only the launched fixture's synthetic inherited process and event handles"
)]
fn check(expected_creation: u64, query: HANDLE, sentinel: HANDLE) -> bool {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: these are synchronous queries against handles inside this
    // disposable test process. The source is the fixture's bounded sleeper.
    let queried =
        unsafe { GetProcessTimes(query, &mut creation, &mut exit, &mut kernel, &mut user) } != 0;
    let creation = u64::from(creation.dwHighDateTime) << 32 | u64::from(creation.dwLowDateTime);
    if !queried || creation != expected_creation {
        return false;
    }
    // SAFETY: a zero-duration wait cannot block. A regression granting a
    // terminate right could end only the synthetic child being supervised.
    if !unsafe {
        WaitForSingleObject(query, 0) == WAIT_FAILED && GetLastError() == ERROR_ACCESS_DENIED
    } || !unsafe { TerminateProcess(query, 39) == 0 && GetLastError() == ERROR_ACCESS_DENIED }
    {
        return false;
    }
    // SAFETY: the parent independently checks its exact event remains unset.
    // A numeric alias in this process cannot signal the parent's kernel event.
    let _ = unsafe { SetEvent(sentinel) };
    true
}
