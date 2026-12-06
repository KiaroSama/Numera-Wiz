//! Duplicate precisely the held input file with no write access.
use super::{Handle, failure, last_code};
use nw_domain::Result;
use std::{fs::File, os::windows::io::AsRawHandle, ptr};
use windows_sys::Win32::{
    Foundation::{DuplicateHandle, GENERIC_READ},
    Storage::FileSystem::{
        CreateFileW, FILE_GENERIC_READ, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    },
    System::Threading::GetCurrentProcess,
};

#[expect(
    unsafe_code,
    reason = "Duplicate the caller's live held file with read-only noninherited rights or open the fixed NUL device"
)]
pub(super) fn prepare(source: Option<&File>) -> Result<Handle> {
    let mut input = Handle::default();
    if let Some(file) = source {
        // SAFETY: the source borrow is live throughout this synchronous call.
        // Do not reopen a path, expand rights, or enable inheritance here.
        // A subsequent guarded std-handle whitelist is the only inheritance.
        let current = unsafe { GetCurrentProcess() };
        let mut duplicate = ptr::null_mut();
        if unsafe {
            DuplicateHandle(
                current,
                file.as_raw_handle(),
                current,
                &mut duplicate,
                FILE_GENERIC_READ,
                0,
                0,
            )
        } == 0
        {
            return Err(failure("DuplicateHandle for held stdin", last_code()));
        }
        input.adopt(duplicate)?;
    } else {
        let nul = [b'N' as u16, b'U' as u16, b'L' as u16, 0];
        // SAFETY: fixed NUL device with synchronous read-only access and no inheritance.
        input.adopt(unsafe {
            CreateFileW(
                nul.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            )
        })?;
    }
    Ok(input)
}
