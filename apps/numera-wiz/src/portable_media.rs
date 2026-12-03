//! Materialize the media payload in an owned content-addressed directory.
use anyhow::{Context, Result, ensure};
use nw_domain::DomainError;
use nw_platform::{files, security};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

struct EmbeddedFile {
    group: &'static str,
    name: &'static str,
    sha256: &'static str,
    bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/embedded_media.rs"));

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod repair;

#[cfg(unix)]
fn helper(file: &EmbeddedFile) -> bool {
    file.group == "bin" && matches!(file.name, "ffmpeg" | "ffprobe")
}

fn ordinary_entries(path: &Path) -> Result<BTreeSet<String>> {
    ensure!(
        security::private_directory(path)? == path,
        "The installed media directory was redirected"
    );
    fs::read_dir(path)?
        .map(|entry| {
            entry?
                .file_name()
                .into_string()
                .map_err(|_| changed("The installed media profile has a non-UTF-8 entry"))
        })
        .collect()
}

fn changed(message: impl Into<String>) -> anyhow::Error {
    DomainError::new("COMPONENT_CHANGED", message).into()
}

fn verify(profile: &Path) -> Result<PathBuf> {
    if ordinary_entries(profile)? != BTreeSet::from(["bin".to_owned(), "fonts".to_owned()]) {
        return Err(changed(
            "The installed media profile contains unexpected directories",
        ));
    }
    for group in ["bin", "fonts"] {
        let entries = FILES.iter().filter(|file| file.group == group);
        let expected = entries
            .clone()
            .map(|file| file.name.to_owned())
            .collect::<BTreeSet<_>>();
        let directory = profile.join(group);
        if ordinary_entries(&directory)? != expected {
            return Err(changed("The installed media profile has unexpected files"));
        }
        for entry in entries {
            let path = directory.join(entry.name);
            let length = entry.bytes.len() as u64;
            security::verify_private_file(&path, length)?;
            #[cfg(unix)]
            if helper(entry) {
                use std::os::unix::fs::PermissionsExt;
                ensure!(
                    fs::metadata(&path)?.permissions().mode() & 0o777 == 0o700,
                    "The installed media helper is not owner-executable"
                );
            }
            let identity = files::identity(&path, &CancellationToken::new())?;
            if Path::new(&identity.path) != path
                || identity.bytes.parse::<u64>() != Ok(length)
                || identity.sha256 != entry.sha256
            {
                return Err(changed(format!(
                    "The installed media file {} is inconsistent with the executable",
                    entry.name
                )));
            }
        }
    }
    Ok(profile.join("bin"))
}

pub(super) fn installed(root: &Path) -> Result<PathBuf> {
    let parent = root.join("embedded-media");
    ensure!(
        security::private_directory(&parent)? == parent,
        "The embedded media parent was redirected"
    );
    let destination = parent.join(PROFILE);
    if destination.try_exists()? {
        return verify(&destination);
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix(".component-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let staging = builder.tempdir_in(parent)?;
    for group in ["bin", "fonts"] {
        security::private_directory(&staging.path().join(group))?;
    }
    for entry in FILES {
        let path = staging.path().join(entry.group).join(entry.name);
        security::write_private(&path, entry.bytes, false)?;
        #[cfg(unix)]
        if helper(entry) {
            use std::os::unix::fs::PermissionsExt;
            let file = fs::File::open(&path)?;
            file.set_permissions(fs::Permissions::from_mode(0o700))?;
            file.sync_all()?;
        }
    }
    verify(staging.path())?;
    match fs::rename(staging.path(), &destination) {
        Ok(()) => Ok(destination.join("bin")),
        Err(_) if destination.try_exists()? => verify(&destination),
        Err(error) => Err(error).context("Publish the complete embedded media profile"),
    }
}

// Ordinary owner startup already holds the protected log root lease.
pub(super) fn installed_for_owner_startup(root: &Path) -> Result<PathBuf> {
    let result = installed(root);
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if let Err(error) = &result
        && error
            .downcast_ref::<DomainError>()
            .is_some_and(|error| error.code == "COMPONENT_CHANGED")
    {
        return repair::restore(root);
    }
    result
}
