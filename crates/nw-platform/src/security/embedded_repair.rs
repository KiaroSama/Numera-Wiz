//! Atomic replacement of one verified private Linux embedded executable.

use super::{denied, private_directory, write_private};
use crate::files::{DirectoryStamp, SourceStamp, io_error, open_regular_read};
use nw_domain::{DomainError, Result};
use std::{
    ffi::OsStr,
    fs::Permissions,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};
use tokio_util::sync::CancellationToken;

fn changed() -> DomainError {
    DomainError::new(
        "COMPONENT_CHANGED",
        "The embedded helper no longer names the verified replacement input",
    )
}

fn owned_executable(source: &SourceStamp, bytes: u64) -> Result<()> {
    let metadata = source.held_file().metadata().map_err(io_error)?;
    if !metadata.is_file()
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o7777 != 0o700
        || metadata.nlink() != 1
        || metadata.len() != bytes
    {
        return Err(denied(
            "Embedded repair requires a private, single-link owned executable of the expected size",
        ));
    }
    source.revalidate()
}

/// Called by the protected owner at startup after validating the entire profile.
pub fn replace_embedded_executable(
    media_parent: &DirectoryStamp,
    bin: &DirectoryStamp,
    name: &OsStr,
    damaged: &SourceStamp,
    bytes: &[u8],
    sha256: &str,
) -> Result<()> {
    if !matches!(name.to_str(), Some("ffmpeg" | "ffprobe"))
        || bin.path().file_name() != Some(OsStr::new("bin"))
        || bin.path().parent().and_then(Path::parent) != Some(media_parent.path())
        || private_directory(media_parent.path())? != media_parent.path()
        || private_directory(bin.path())? != bin.path()
    {
        return Err(denied(
            "Embedded repair is outside the private helper profile",
        ));
    }
    media_parent.revalidate()?;
    let length = bytes.len() as u64;
    owned_executable(damaged, length)?;
    let mut builder = tempfile::Builder::new();
    builder
        .prefix(".component-repair-")
        .permissions(Permissions::from_mode(0o700));
    let stage = builder.tempdir_in(media_parent.path()).map_err(io_error)?;
    let stage_name = stage.path().file_name().ok_or_else(changed)?;
    let stage_dir = media_parent.child_directory(stage_name)?;
    let staged_name = OsStr::new("helper");
    let staged_path = stage_dir.path().join(staged_name);
    write_private(&staged_path, bytes, false)?;
    let file = open_regular_read(&staged_path)?;
    file.set_permissions(Permissions::from_mode(0o700))
        .map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    let staged = stage_dir.open_child_source(staged_name)?;
    let staged_object = staged.object_identity()?;
    owned_executable(&staged, length)?;
    if staged
        .identity_with_limit(&CancellationToken::new(), length)?
        .sha256
        != sha256
    {
        return Err(changed());
    }

    // The protected owner lease excludes other application owners. Publication
    // uses the held directories and does not follow the final names.
    let current = bin.open_child_source(name)?;
    if !current.same_as(damaged) {
        return Err(changed());
    }
    owned_executable(&current, length)?;
    damaged.revalidate()?;
    stage_dir.revalidate()?;
    bin.revalidate()?;
    staged.revalidate()?;
    rustix::fs::renameat(stage_dir.held_file(), staged_name, bin.held_file(), name)
        .map_err(io_error)?;
    bin.held_file().sync_all().map_err(io_error)?;
    stage_dir.held_file().sync_all().map_err(io_error)?;
    bin.open_child_source(name)?.require_object(&staged_object)
}
