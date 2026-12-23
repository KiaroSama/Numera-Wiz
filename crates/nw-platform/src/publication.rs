//! Held-directory, same-filesystem, atomic no-replace publication.
use crate::files::{DirectoryStamp, io_error, native_object};
use nw_domain::{DomainError, Result, records::NativeObjectIdentity};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy)]
enum LinkScope {
    PrivateProof,
    FinalOutput,
}

mod content;
mod reviewed;
mod standalone;
pub use content::VerifiedStagingContent;
#[cfg(target_os = "linux")]
pub use reviewed::restore_recorded_reviewed_predecessor;
pub use reviewed::{
    REVIEWED_PREDECESSOR_NAME, ReviewedReplacementOptions, confirm_reviewed_replacement_durability,
    inspect_replacement_target, restore_reviewed_predecessor, revalidate_replacement_object,
    revalidate_replacement_target,
};

/// Owns staged bytes through native publication. A journal owns tracked names.
pub struct RetainedStaging {
    file: File,
    directory: DirectoryStamp,
    name: OsString,
    path: PathBuf,
    object: NativeObjectIdentity,
    #[cfg(windows)]
    cleanup_standalone: std::sync::atomic::AtomicBool,
}
impl RetainedStaging {
    pub fn new(staging: tempfile::NamedTempFile) -> Result<Self> {
        let object = native_object(staging.as_file())?;
        let (file, path) = staging.keep().map_err(|error| io_error(error.error))?;
        Self::from_retained_file(file, path, object)
    }

    fn from_retained_file(file: File, path: PathBuf, object: NativeObjectIdentity) -> Result<Self> {
        let parent = path.parent().ok_or_else(|| {
            DomainError::new("PATH_DENIED", "An owned staging directory is required")
        })?;
        let name = filename(&path)?.to_owned();
        let directory = DirectoryStamp::capture_resolved(parent)?;
        let retained = Self {
            file,
            directory,
            name,
            path,
            object,
            #[cfg(windows)]
            cleanup_standalone: std::sync::atomic::AtomicBool::new(false),
        };
        retained.revalidate()?;
        Ok(retained)
    }
    pub(crate) fn from_client_file(
        file: File,
        path: PathBuf,
        parent: &DirectoryStamp,
    ) -> Result<Self> {
        if path.parent() != Some(parent.path()) {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Client staging is outside its held destination directory",
            ));
        }
        let object = native_object(&file)?;
        let directory = DirectoryStamp::capture_resolved(parent.path())?;
        directory.require_object(&parent.object_identity()?)?;
        let retained = Self {
            object,
            name: filename(&path)?.to_owned(),
            directory,
            path,
            file,
            #[cfg(windows)]
            cleanup_standalone: std::sync::atomic::AtomicBool::new(false),
        };
        retained.revalidate()?;
        Ok(retained)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Client transfers may write only before their independent verification fence.
    pub(crate) fn client_write_handle(&mut self) -> &mut File {
        &mut self.file
    }
    pub(crate) fn client_read_handle(&self) -> Result<File> {
        self.revalidate()?;
        let reader = open_relative(&self.directory, &self.name)?;
        if native_object(&reader)? != self.object {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "The opened client file differs from the retained staging object",
            ));
        }
        Ok(reader)
    }
    pub(crate) fn finish_client_name(self) -> Result<()> {
        self.revalidate()?;
        #[cfg(windows)]
        {
            self.remove_windows_name()
        }
        #[cfg(not(windows))]
        Err(DomainError::new(
            "CLIENT_STAGING_CLEANUP_PENDING",
            "Named client staging remains available for controlled recovery",
        ))
    }

    /// Retire only the private payload after verifying its published sibling.
    pub fn retire_standalone_payload(self, parent: &DirectoryStamp, output: &Path) -> Result<()> {
        if output.parent() != Some(parent.path())
            || self.directory.path().parent() != Some(parent.path())
            || self.name != OsStr::new("payload.mkv")
        {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Standalone staging is outside the reviewed publication directory",
            ));
        }
        parent.revalidate()?;
        if native_object(&open_relative(parent, filename(output)?)?)? != self.object {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "The output no longer identifies the published staging object",
            ));
        }
        self.revalidate()?;
        #[cfg(unix)]
        {
            rustix::fs::unlinkat(
                self.directory.held_file(),
                self.name.as_os_str(),
                rustix::fs::AtFlags::empty(),
            )
            .map_err(io_error)?;
            self.directory.held_file().sync_all().map_err(io_error)
        }
        #[cfg(windows)]
        {
            self.remove_windows_name()
        }
        #[cfg(not(any(unix, windows)))]
        Err(DomainError::new(
            "PUBLICATION_UNAVAILABLE",
            "Standalone staging cleanup is unavailable on this platform",
        ))
    }

    #[cfg(windows)]
    fn remove_windows_name(&self) -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_SHARE_READ,
            FILE_SHARE_WRITE,
        };
        let handle = std::fs::OpenOptions::new()
            .access_mode(DELETE | FILE_GENERIC_READ)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(&self.path)
            .map_err(io_error)?;
        self.require_windows_ordinary_source(&handle)?;
        crate::generation_restoration::mark_opened_windows_link_deleted(&handle)
    }

    /// Confirm custody of settled standalone staging for later inspection.
    fn retain_failed_workspace(
        self,
        parent: &DirectoryStamp,
        workspace: &DirectoryStamp,
    ) -> Result<PathBuf> {
        let path = workspace.path();
        if path.parent() != Some(parent.path()) || self.directory.path() != path {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Failed staging is outside its original output parent",
            ));
        }
        parent.revalidate()?;
        self.directory
            .require_object(&workspace.object_identity()?)?;
        self.revalidate()?;
        // Preserve custody until the workspace can be removed without touching other names.
        #[cfg(windows)]
        self.cleanup_standalone
            .store(false, std::sync::atomic::Ordering::Relaxed);
        Ok(self.path.clone())
    }

    fn revalidate(&self) -> Result<()> {
        self.directory.revalidate()?;
        if native_object(&self.file)? != self.object
            || native_object(&open_relative(&self.directory, &self.name)?)? != self.object
        {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "The retained staging name no longer identifies the verified file",
            ));
        }
        Ok(())
    }
    /// Installs the proof inside retained staging. Unix also confirms the directory flush.
    pub fn create_proof(&self, name: &OsStr) -> Result<PathBuf> {
        filename(Path::new(name))?;
        self.link_into(&self.directory, name, LinkScope::PrivateProof, || Ok(()))?;
        Ok(self.directory.path().join(name))
    }
    /// Atomically adds an absent output name; an existing entry is never replaced.
    /// Payload and proof remain links to the same verified object for recovery.
    pub fn publish_no_replace(&self, parent: &DirectoryStamp, output: &Path) -> Result<()> {
        self.publish_no_replace_with(parent, output, || Ok(()))
    }
    fn publish_no_replace_with(
        &self,
        parent: &DirectoryStamp,
        output: &Path,
        before_link: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        if output.parent() != Some(parent.path()) {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Output does not belong to its held reviewed directory",
            ));
        }
        self.link_into(
            parent,
            filename(output)?,
            LinkScope::FinalOutput,
            before_link,
        )
    }
    fn link_into(
        &self,
        parent: &DirectoryStamp,
        name: &OsStr,
        scope: LinkScope,
        before_link: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let path = Path::new(name);
        let mut components = path.components();
        if !matches!(components.next(), Some(Component::Normal(_)))
            || components.next().is_some()
            || filename(path)? != name
        {
            return Err(DomainError::new(
                "PATH_DENIED",
                "Publication requires one ordinary filename",
            ));
        }
        crate::files::validate_output_name(name)?;
        self.revalidate()?;
        parent.revalidate()?;
        self.file.sync_all().map_err(io_error)?;
        #[cfg(windows)]
        let _source_guard = self.pin_windows_source_name()?;
        before_link()?;
        #[cfg(target_os = "linux")]
        link_held_linux(&self.file, parent, name)?;
        #[cfg(all(unix, not(target_os = "linux")))]
        rustix::fs::linkat(
            self.directory.held_file(),
            self.name.as_os_str(),
            parent.held_file(),
            name,
            rustix::fs::AtFlags::empty(),
        )
        .map_err(|error| publication_error(std::io::Error::from(error), parent, name))?;
        #[cfg(windows)]
        if matches!(scope, LinkScope::FinalOutput) {
            // Keep recovery bytes once a final namespace operation can occur.
            self.cleanup_standalone
                .store(false, std::sync::atomic::Ordering::Relaxed);
        }
        #[cfg(not(unix))]
        std::fs::hard_link(&self.path, parent.path().join(name))
            .map_err(|error| publication_error(error, parent, name))?;
        confirm_installed_link(
            parent,
            name,
            &self.object,
            scope,
            || sync_publication_parent(parent),
            || self.revalidate(),
        )
    }

    #[cfg(windows)]
    fn pin_windows_source_name(&self) -> Result<File> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };

        // Delete sharing is needed to rename or remove the existing source name.
        let source = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(&self.path)
            .map_err(io_error)?;
        self.require_windows_ordinary_source(&source)?;
        Ok(source)
    }

    #[cfg(windows)]
    fn require_windows_ordinary_source(&self, source: &File) -> Result<()> {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

        let metadata = source.metadata().map_err(io_error)?;
        if !metadata.is_file()
            || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || native_object(source)? != self.object
        {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "The pinned source name no longer identifies the retained publication object",
            ));
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn held_proc_descriptor_directory() -> Result<rustix::fd::OwnedFd> {
    use rustix::fs::{self, Mode, OFlags};

    // procfs follows the still-open descriptor without requiring a privileged empty path.
    let descriptors = fs::open(
        "/proc/self/fd",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io_error)?;
    if fs::fstatfs(&descriptors).map_err(io_error)?.f_type != fs::PROC_SUPER_MAGIC {
        return Err(DomainError::new(
            "PUBLICATION_UNAVAILABLE",
            "The held descriptor directory is outside procfs",
        ));
    }
    Ok(descriptors)
}

#[cfg(target_os = "linux")]
fn link_held_linux(file: &File, parent: &DirectoryStamp, name: &OsStr) -> Result<()> {
    use rustix::fs::{self, AtFlags};
    use std::os::fd::AsRawFd;

    let descriptors = held_proc_descriptor_directory()?;
    let descriptor = file.as_raw_fd().to_string();
    let held = fs::fstat(file).map_err(io_error)?;
    let named =
        fs::statat(&descriptors, descriptor.as_str(), AtFlags::empty()).map_err(io_error)?;
    if (named.st_dev, named.st_ino) != (held.st_dev, held.st_ino) {
        return Err(DomainError::new(
            "TARGET_CHANGED",
            "The descriptor does not identify the retained publication object",
        ));
    }
    fs::linkat(
        &descriptors,
        descriptor.as_str(),
        parent.held_file(),
        name,
        AtFlags::SYMLINK_FOLLOW,
    )
    .map_err(|error| publication_error(error.into(), parent, name))
}

#[cfg(target_os = "linux")]
pub(crate) fn read_anonymous_client(file: &File) -> Result<File> {
    use rustix::fs::{self, Mode, OFlags};
    use std::os::fd::AsRawFd;

    let descriptors = held_proc_descriptor_directory()?;
    let descriptor = file.as_raw_fd().to_string();
    let reader = File::from(
        fs::openat(
            &descriptors,
            descriptor.as_str(),
            OFlags::RDONLY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(io_error)?,
    );
    if native_object(&reader)? != native_object(file)? {
        return Err(DomainError::new(
            "TARGET_CHANGED",
            "The reopened client descriptor does not identify its verified file",
        ));
    }
    Ok(reader)
}

#[cfg(target_os = "linux")]
pub(crate) fn publish_anonymous_client(
    file: &File,
    parent: &DirectoryStamp,
    output: &Path,
) -> Result<()> {
    if output.parent() != Some(parent.path()) {
        return Err(DomainError::new(
            "TARGET_CHANGED",
            "Output does not belong to its held reviewed directory",
        ));
    }
    let name = filename(output)?;
    crate::files::validate_output_name(name)?;
    parent.revalidate()?;
    file.sync_all().map_err(io_error)?;
    let expected = native_object(file)?;
    link_held_linux(file, parent, name)?;
    confirm_installed_link(
        parent,
        name,
        &expected,
        LinkScope::FinalOutput,
        || sync_publication_parent(parent),
        || Ok(()),
    )
}

/// Confirm ordinary publication directory durability during held-journal recovery.
pub fn confirm_publication_parent_durability(parent: &DirectoryStamp) -> Result<()> {
    parent.revalidate()?;
    #[cfg(unix)]
    {
        sync_publication_parent(parent).map_err(io_error)?;
        parent.revalidate()
    }
    #[cfg(not(unix))]
    Err(DomainError::new(
        "PUBLICATION_DURABILITY_UNCONFIRMED",
        "This platform has no qualified held publication directory flush",
    ))
}

#[cfg(unix)]
fn sync_publication_parent(parent: &DirectoryStamp) -> std::io::Result<()> {
    parent.held_file().sync_all()
}

#[cfg(not(unix))]
fn sync_publication_parent(_: &DirectoryStamp) -> std::io::Result<()> {
    Ok(())
}

fn confirm_installed_link(
    parent: &DirectoryStamp,
    name: &OsStr,
    expected: &NativeObjectIdentity,
    scope: LinkScope,
    sync: impl FnOnce() -> std::io::Result<()>,
    validate_source: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let verify_link = || {
        if &native_object(&open_relative(parent, name)?)? != expected {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Publication does not identify the verified staging object",
            ));
        }
        Ok(())
    };
    verify_link()?;
    let durability = match scope {
        LinkScope::PrivateProof => {
            sync().map_err(io_error)?;
            Ok(())
        }
        LinkScope::FinalOutput => sync(),
    };
    validate_source()?;
    parent.revalidate()?;
    if matches!(scope, LinkScope::FinalOutput) {
        verify_link()?;
    }
    if durability.is_err() {
        return Err(DomainError::new(
            "PUBLICATION_DURABILITY_UNCONFIRMED",
            format!(
                "Verified output was installed at {}. Directory durability could not be confirmed.",
                parent.path().join(name).display()
            ),
        ));
    }
    Ok(())
}

fn publication_error(error: std::io::Error, parent: &DirectoryStamp, name: &OsStr) -> DomainError {
    // Some filesystems report an existing directory as access denied. Inspect
    // only to classify the failed atomic operation; never replace that entry.
    #[cfg(unix)]
    let exists = rustix::fs::statat(
        parent.held_file(),
        name,
        rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
    )
    .is_ok();
    #[cfg(not(unix))]
    let exists = std::fs::symlink_metadata(parent.path().join(name)).is_ok();
    if error.kind() == std::io::ErrorKind::AlreadyExists || exists {
        DomainError::new("OUTPUT_COLLISION", "Publication destination already exists")
    } else if matches!(
        error.kind(),
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
    ) {
        DomainError::new(
            "OUTPUT_STORAGE_FULL",
            "Publication filesystem has insufficient storage or quota",
        )
    } else if matches!(
        error.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
    ) {
        DomainError::new(
            "PUBLICATION_DENIED",
            "Publication filesystem denied the atomic operation",
        )
    } else {
        DomainError::new(
            "PUBLICATION_UNAVAILABLE",
            format!("Atomic same-filesystem no-replace publication failed: {error}"),
        )
    }
}
fn filename(path: &Path) -> Result<&OsStr> {
    let name = path.file_name().ok_or_else(|| {
        DomainError::new(
            "PATH_DENIED",
            "An ordinary publication filename is required",
        )
    })?;
    let mut components = Path::new(name).components();
    if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some() {
        return Err(DomainError::new(
            "PATH_DENIED",
            "Publication requires one ordinary filename",
        ));
    }
    Ok(name)
}
fn open_relative(directory: &DirectoryStamp, name: &OsStr) -> Result<File> {
    #[cfg(unix)]
    let file = File::from(
        rustix::fs::openat(
            directory.held_file(),
            name,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::NONBLOCK
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )
        .map_err(io_error)?,
    );
    #[cfg(not(unix))]
    let file = crate::files::open_regular_read(&directory.path().join(name))?;
    if !file.metadata().map_err(io_error)?.is_file() {
        return Err(DomainError::new(
            "TARGET_CHANGED",
            "Publication requires an ordinary file",
        ));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn retained(root: &Path) -> RetainedStaging {
        let mut file = tempfile::NamedTempFile::new_in(root).unwrap();
        file.write_all(b"independently verified bytes").unwrap();
        file.as_file().sync_all().unwrap();
        RetainedStaging::new(file).unwrap()
    }
    #[test]
    fn publication_and_proof_are_the_verified_object_and_never_replace_any_entry() {
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let file = retained(&root);
        let parent = DirectoryStamp::capture_resolved(&root).unwrap();
        let proof = file.create_proof(OsStr::new("proof")).unwrap();
        let output = root.join("résumé.mkv");
        file.publish_no_replace(&parent, &output).unwrap();
        assert!(crate::files::same_object(&proof, &output).unwrap());
        assert!(crate::files::same_object(file.path(), &output).unwrap());
        let uncertainty = confirm_installed_link(
            &parent,
            output.file_name().unwrap(),
            &file.object,
            LinkScope::FinalOutput,
            || Err(std::io::Error::other("Injected directory sync failure")),
            || file.revalidate(),
        )
        .unwrap_err();
        assert_eq!(uncertainty.code, "PUBLICATION_DURABILITY_UNCONFIRMED");
        assert!(uncertainty.message.contains(output.to_str().unwrap()));
        assert!(!uncertainty.retryable);
        let failure = confirm_installed_link(
            &parent,
            proof.file_name().unwrap(),
            &file.object,
            LinkScope::PrivateProof,
            || {
                Err(std::io::Error::other(
                    "Injected proof directory sync failure",
                ))
            },
            || panic!("A failed proof sync precedes source revalidation"),
        )
        .unwrap_err();
        assert_eq!(failure.code, "FILESYSTEM_ERROR");
        for (sync_succeeds, replace) in [(false, true), (true, true), (true, false)] {
            let target = root.join(format!("moved-during-sync-{sync_succeeds}-{replace}.mkv"));
            let displaced = root.join(format!("verified-moved-{sync_succeeds}-{replace}.mkv"));
            file.publish_no_replace(&parent, &target).unwrap();
            let failure = confirm_installed_link(
                &parent,
                target.file_name().unwrap(),
                &file.object,
                LinkScope::FinalOutput,
                || {
                    std::fs::rename(&target, &displaced)?;
                    if replace {
                        std::fs::write(&target, b"unrelated replacement")?;
                    }
                    if sync_succeeds {
                        sync_publication_parent(&parent)
                    } else {
                        Err(std::io::Error::other("Injected directory sync failure"))
                    }
                },
                || file.revalidate(),
            )
            .unwrap_err();
            if replace {
                assert_eq!(failure.code, "TARGET_CHANGED");
                assert_eq!(std::fs::read(&target).unwrap(), b"unrelated replacement");
            } else {
                assert_eq!(failure.code, "FILESYSTEM_ERROR");
                assert!(!target.exists());
            }
            assert!(crate::files::same_object(&proof, &displaced).unwrap());
        }
        assert_eq!(
            std::fs::read(&output).unwrap(),
            b"independently verified bytes"
        );
        let other = retained(&root);
        assert_eq!(
            other.publish_no_replace(&parent, &output).unwrap_err().code,
            "OUTPUT_COLLISION"
        );
        assert_eq!(
            std::fs::read(&output).unwrap(),
            b"independently verified bytes"
        );
        let directory = root.join("directory.mkv");
        std::fs::create_dir(&directory).unwrap();
        assert_eq!(
            other
                .publish_no_replace(&parent, &directory)
                .unwrap_err()
                .code,
            "OUTPUT_COLLISION"
        );
        assert!(directory.is_dir());
        for extra_entry in [false, true] {
            let failed = root.join(format!("failed-standalone-{extra_entry}"));
            std::fs::create_dir(&failed).unwrap();
            let workspace = DirectoryStamp::capture_resolved(&failed).unwrap();
            let mut payload =
                RetainedStaging::create_standalone_file(&mut tempfile::Builder::new(), &failed)
                    .unwrap();
            payload.write_all(b"independently verified bytes").unwrap();
            payload.as_file().sync_all().unwrap();
            let payload_path = payload.path().to_owned();
            let unrelated = failed.join("unrelated");
            if extra_entry {
                std::fs::write(&unrelated, b"unrelated workspace bytes").unwrap();
            }
            let retained = if extra_entry {
                RetainedStaging::new_standalone(payload)
                    .unwrap()
                    .retain_failed_workspace(&parent, &workspace)
            } else {
                RetainedStaging::retain_failed_standalone(payload, &parent, &workspace)
            };
            assert_eq!(retained.unwrap(), payload_path);
            assert_eq!(
                std::fs::read(payload_path).unwrap(),
                b"independently verified bytes"
            );
            if extra_entry {
                assert_eq!(
                    std::fs::read(unrelated).unwrap(),
                    b"unrelated workspace bytes"
                );
            }
            assert!(failed.is_dir());
            assert_eq!(
                std::fs::read(&output).unwrap(),
                b"independently verified bytes"
            );
        }
        content::exercise_standalone_cleanup(&root);
        content::exercise_final_digest(&root, &parent, retained(&root));
        let qualified = crate::generation_restoration::exercise_restoration_primitives();
        if qualified {
            #[cfg(any(target_os = "linux", windows))]
            reviewed::tests::exercise_reviewed_replacement();
        }
    }
    #[test]
    fn proof_names_cannot_escape_the_owned_directory() {
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let file = retained(&root);
        for name in ["../outside", "nested/proof", ".", "..", ""] {
            assert_eq!(
                file.create_proof(OsStr::new(name)).unwrap_err().code,
                "PATH_DENIED"
            );
        }
        assert!(file.path().exists());
    }
    #[cfg(unix)]
    #[test]
    fn final_namespace_swap_cannot_publish_into_the_replacement_or_symlink_target() {
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let staging = root.join("staging");
        let output = root.join("exports");
        let moved = root.join("original-exports");
        let outside = root.join("outside");
        for path in [&staging, &output, &outside] {
            std::fs::create_dir(path).unwrap();
        }
        let file = retained(&staging);
        let parent = DirectoryStamp::capture_resolved(&output).unwrap();
        let result = file.link_into(
            &parent,
            OsStr::new("result.mkv"),
            LinkScope::FinalOutput,
            || {
                std::fs::rename(&output, &moved).map_err(io_error)?;
                std::os::unix::fs::symlink(&outside, &output).map_err(io_error)?;
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().code, "TARGET_CHANGED");
        assert!(!outside.join("result.mkv").exists());
        assert_eq!(
            std::fs::read(moved.join("result.mkv")).unwrap(),
            b"independently verified bytes"
        );
        assert!(file.path().exists());
    }
    #[cfg(unix)]
    #[test]
    fn a_final_symlink_collision_is_preserved_without_touching_its_target() {
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let outside = root.join("outside");
        std::fs::write(&outside, b"unrelated bytes").unwrap();
        let output = root.join("output.mkv");
        std::os::unix::fs::symlink(&outside, &output).unwrap();
        let file = retained(&root);
        let parent = DirectoryStamp::capture_resolved(&root).unwrap();
        assert_eq!(
            file.publish_no_replace(&parent, &output).unwrap_err().code,
            "OUTPUT_COLLISION"
        );
        assert!(
            std::fs::symlink_metadata(&output)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&outside).unwrap(), b"unrelated bytes");
    }
}
