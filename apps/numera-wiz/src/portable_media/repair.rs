//! Restore one damaged Linux helper while the startup owner holds its log lease.

use super::{EmbeddedFile, FILES, PROFILE, changed, helper, verify};
use anyhow::{Result, ensure};
use nw_platform::{
    files::{DirectoryStamp, SourceStamp},
    security,
};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

fn entries(directory: &DirectoryStamp, mut expected: BTreeSet<&str>) -> Result<()> {
    directory.for_each_entry(|path| {
        if path
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| expected.remove(name))
        {
            Ok(())
        } else {
            Err(nw_domain::DomainError::new(
                "COMPONENT_CHANGED",
                "The embedded repair directory has unexpected entries",
            ))
        }
    })?;
    if !expected.is_empty() {
        return Err(changed("The embedded repair directory is incomplete"));
    }
    Ok(())
}

fn damaged_entry(directory: &DirectoryStamp, file: &EmbeddedFile) -> Result<Option<SourceStamp>> {
    let path = directory.path().join(file.name);
    let length = file.bytes.len() as u64;
    security::verify_private_file(&path, length)?;
    let stamp = directory.open_child_source(OsStr::new(file.name))?;
    let metadata = stamp.try_clone_file()?.metadata()?;
    let expected_mode = if helper(file) { 0o700 } else { 0o600 };
    let owner = fs::symlink_metadata(directory.path())?.uid();
    ensure!(
        metadata.len() == length
            && metadata.uid() == owner
            && metadata.nlink() == 1
            && metadata.mode() & 0o7777 == expected_mode,
        "Embedded repair requires every entry to retain its expected size, mode and single-link custody"
    );
    let actual = stamp.identity_with_limit(&CancellationToken::new(), length)?;
    Ok((actual.sha256 != file.sha256).then_some(stamp))
}

pub(super) fn restore(root: &Path) -> Result<PathBuf> {
    ensure!(
        security::private_directory(root)? == root,
        "Embedded repair requires a protected private data root"
    );
    let root = DirectoryStamp::capture_resolved(root)?;
    let parent = root.child_directory(OsStr::new("embedded-media"))?;
    let profile = parent.child_directory(OsStr::new(PROFILE))?;
    entries(&profile, BTreeSet::from(["bin", "fonts"]))?;
    let mut damaged = None;
    for group in ["bin", "fonts"] {
        let directory = profile.child_directory(OsStr::new(group))?;
        let files = FILES.iter().filter(|file| file.group == group);
        entries(&directory, files.clone().map(|file| file.name).collect())?;
        for file in files {
            if let Some(stamp) = damaged_entry(&directory, file)? {
                if !helper(file) || damaged.is_some() {
                    return Err(changed(
                        "Only one damaged embedded executable can be restored",
                    ));
                }
                damaged = Some((file, stamp));
            }
        }
    }
    if let Some((file, stamp)) = damaged {
        let bin = profile.child_directory(OsStr::new("bin"))?;
        security::replace_embedded_executable(
            &parent,
            &bin,
            OsStr::new(file.name),
            &stamp,
            file.bytes,
            file.sha256,
        )?;
        let verified = verify(profile.path())?;
        tracing::info!(helper = file.name, "Restored the embedded media helper");
        return Ok(verified);
    }
    verify(profile.path())
}
