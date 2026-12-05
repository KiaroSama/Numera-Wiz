//! Compare output leaves using the case mode of a held Windows directory.
use super::{DirectoryStamp, io_error};
use nw_domain::{DomainError, Result};
use std::{
    ffi::OsStr,
    io,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
};
use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED},
    Globalization::{CSTR_EQUAL, CompareStringOrdinal},
    Storage::FileSystem::{
        FILE_CASE_SENSITIVE_INFO, FileCaseSensitiveInfo, GetFileInformationByHandleEx,
    },
};

// FILE_CS_FLAG_CASE_SENSITIVE_DIR from the Windows file information contract.
const CASE_SENSITIVE_DIRECTORY: u32 = 1;

impl DirectoryStamp {
    /// Check equivalent leaves under this exact held output parent.
    pub fn contains_output_alias<'a>(
        &self,
        requested: &OsStr,
        existing: impl Iterator<Item = &'a OsStr>,
    ) -> Result<bool> {
        let requested_units: Vec<_> = requested.encode_wide().collect();
        let mut equivalent = false;
        for name in existing {
            if requested == name {
                return Ok(true);
            }
            if !equivalent {
                let units: Vec<_> = name.encode_wide().collect();
                equivalent = ordinal_equal_ignoring_case(&requested_units, &units)?;
            }
        }
        Ok(equivalent && !self.output_directory_is_case_sensitive()?)
    }

    #[expect(
        unsafe_code,
        reason = "One borrowed-directory-handle query with its exact initialized output buffer"
    )]
    fn output_directory_is_case_sensitive(&self) -> Result<bool> {
        self.revalidate()?;
        let mut info = FILE_CASE_SENSITIVE_INFO::default();
        // SAFETY: The held File owns its handle through the call. The initialized
        // FILE_CASE_SENSITIVE_INFO buffer is exclusively borrowed at its exact
        // size for the matching information class and read only after success.
        let observed = unsafe {
            GetFileInformationByHandleEx(
                self.held_file().as_raw_handle(),
                FileCaseSensitiveInfo,
                (&mut info as *mut FILE_CASE_SENSITIVE_INFO).cast(),
                std::mem::size_of::<FILE_CASE_SENSITIVE_INFO>() as u32,
            )
        };
        if observed != 0 {
            return Ok(info.Flags & CASE_SENSITIVE_DIRECTORY != 0);
        }
        let error = io::Error::last_os_error();
        if matches!(
            error.raw_os_error().map(|code| code as u32),
            Some(ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED)
        ) {
            // Filesystems without the per-directory flag use ordinary Windows name comparison.
            return Ok(false);
        }
        Err(io_error(error))
    }
}

#[expect(
    unsafe_code,
    reason = "One read-only Win32 comparison of UTF-16 slices with checked native lengths"
)]
fn ordinal_equal_ignoring_case(left: &[u16], right: &[u16]) -> Result<bool> {
    let native_length = |units: &[u16]| {
        i32::try_from(units.len())
            .map_err(|_| DomainError::new("PATH_DENIED", "Windows output name is too long"))
    };
    let left_len = native_length(left)?;
    let right_len = native_length(right)?;
    // SAFETY: The two slices stay live for the call. Each checked count is
    // the number of initialized UTF-16 code units in its own read-only slice.
    let comparison =
        unsafe { CompareStringOrdinal(left.as_ptr(), left_len, right.as_ptr(), right_len, 1) };
    if comparison == 0 {
        return Err(io_error(io::Error::last_os_error()));
    }
    Ok(comparison == CSTR_EQUAL)
}

#[cfg(test)]
pub(super) fn verify_batch_output_aliases() {
    let root = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(root.path()).unwrap();
    let first = OsStr::new("Résumé.mkv");
    let case_alias = OsStr::new("RÉSUMÉ.MKV");
    let distinct = OsStr::new("Different.mkv");
    std::fs::write(path.join(first), b"Native name observation").unwrap();
    let held = DirectoryStamp::capture_resolved(&path).unwrap();
    assert_eq!(
        held.contains_output_alias(case_alias, [first].into_iter())
            .unwrap(),
        path.join(case_alias).try_exists().unwrap()
    );
    assert!(
        held.contains_output_alias(first, [case_alias, first].into_iter())
            .unwrap()
    );
    assert!(
        !held
            .contains_output_alias(distinct, [first, case_alias].into_iter())
            .unwrap()
    );
}
