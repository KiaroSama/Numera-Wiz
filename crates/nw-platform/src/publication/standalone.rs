//! Keep standalone retirement within proven native ownership.
use super::*;

impl RetainedStaging {
    pub fn create_standalone_file(
        builder: &mut tempfile::Builder<'_, '_>,
        directory: &Path,
    ) -> std::io::Result<tempfile::NamedTempFile> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
                FILE_SHARE_READ, FILE_SHARE_WRITE,
            };

            builder.disable_cleanup(true).make_in(directory, |path| {
                std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                    .attributes(FILE_ATTRIBUTE_NORMAL)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                    .security_qos_flags(0)
                    .open(path)
            })
        }
        #[cfg(not(windows))]
        builder.tempfile_in(directory)
    }

    pub fn new_standalone(staging: tempfile::NamedTempFile) -> Result<Self> {
        let retained = Self::adopt_standalone(staging)?;
        #[cfg(windows)]
        retained
            .cleanup_standalone
            .store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(retained)
    }

    pub fn retain_failed_standalone(
        staging: tempfile::NamedTempFile,
        parent: &DirectoryStamp,
        workspace: &DirectoryStamp,
    ) -> Result<PathBuf> {
        Self::adopt_standalone(staging)?.retain_failed_workspace(parent, workspace)
    }

    fn adopt_standalone(mut staging: tempfile::NamedTempFile) -> Result<Self> {
        // TempPath's destructor cannot establish the native identity of its name.
        staging.disable_cleanup(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TEMPORARY,
            };

            let (file, path) = staging.into_parts();
            let metadata = file.metadata().map_err(io_error)?;
            if !metadata.is_file()
                || metadata.file_attributes()
                    & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_TEMPORARY)
                    != 0
            {
                return Err(DomainError::new(
                    "TARGET_CHANGED",
                    "Standalone staging requires an ordinary retained file",
                ));
            }
            let object = native_object(&file)?;
            // `NamedTempFile::keep` resets attributes through the unverified path on Windows.
            Self::from_retained_file(file, path.to_path_buf(), object)
        }
        #[cfg(not(windows))]
        Self::new(staging)
    }
}

#[cfg(windows)]
impl Drop for RetainedStaging {
    fn drop(&mut self) {
        if self
            .cleanup_standalone
            .load(std::sync::atomic::Ordering::Relaxed)
            && let Err(error) = self.revalidate().and_then(|()| self.remove_windows_name())
        {
            tracing::warn!(code = %error.code, "Retained standalone staging after cleanup could not be confirmed");
        }
    }
}
