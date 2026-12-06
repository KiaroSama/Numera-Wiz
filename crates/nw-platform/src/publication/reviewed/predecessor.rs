//! Hold an ordinary Windows predecessor without sharing access with writers.
use super::*;
use std::{
    fs::{File, OpenOptions},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
};

impl ReviewedTarget<'_> {
    pub(super) fn pin_predecessor_writes(&self, cancel: &CancellationToken) -> Result<File> {
        self.name()?;
        self.parent.revalidate()?;
        // The existing same-volume move needs delete sharing. Write sharing
        // would allow an editor's existing handle to change the retained bytes.
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(self.output)
            .map_err(crate::files::io_error)?;
        let metadata = guard.metadata().map_err(crate::files::io_error)?;
        if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(changed());
        }
        let checked = SourceStamp::capture_open_resolved(
            self.output,
            guard.try_clone().map_err(crate::files::io_error)?,
        )?;
        self.require_bytes(&checked, cancel)?;
        self.parent.revalidate()?;
        Ok(guard)
    }
}

#[cfg(test)]
pub(super) fn exercise_write_exclusion(fixture: super::tests::Fixture) {
    use std::fs;
    use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;

    let (identity, object) = fixture.review();
    let editor = OpenOptions::new()
        .write(true)
        .open(&fixture.output)
        .unwrap();
    let blocked = fixture.staging.publish_reviewed_replacement(
        &fixture.parent,
        &fixture.output,
        &identity,
        &object,
        &fixture.cancel,
    );
    assert_eq!(blocked.unwrap_err().code, "FILESYSTEM_ERROR");
    assert_eq!(fs::read(&fixture.output).unwrap(), super::tests::OLD);
    assert!(!fixture.predecessor().exists());
    drop(editor);

    let before_link = || {
        let blocked = OpenOptions::new()
            .write(true)
            .open(fixture.predecessor())
            .unwrap_err();
        assert_eq!(blocked.raw_os_error(), Some(ERROR_SHARING_VIOLATION as i32));
        Ok(())
    };
    fixture
        .staging
        .publish_reviewed_with(
            fixture.target(&identity, &object),
            &fixture.cancel,
            || Ok(()),
            before_link,
        )
        .unwrap();
    assert_eq!(fs::read(fixture.predecessor()).unwrap(), super::tests::OLD);
}
