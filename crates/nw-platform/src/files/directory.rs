//! Retained output directories, destination names and owner root custody.
#[cfg(not(unix))]
use super::native::open_regular_handle;
use super::{
    io_error,
    native::{native_object, open_directory_handle},
    source::SourceStamp,
};
use nw_domain::{DomainError, Result, records::NativeObjectIdentity};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

pub(crate) fn validate_output_name(name: &std::ffi::OsStr) -> Result<()> {
    #[cfg(windows)]
    {
        windows_output_name(name.to_str().ok_or_else(|| {
            DomainError::new(
                "NATIVE_PATH_UNAVAILABLE",
                "Output filename must be representable as UTF-8",
            )
        })?)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        Ok(())
    }
}
#[cfg(any(windows, test))]
pub(super) fn windows_output_name(name: &str) -> Result<()> {
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let numbered_device = ["COM", "LPT"].into_iter().any(|prefix| {
        base.strip_prefix(prefix).is_some_and(|suffix| {
            [
                "1", "2", "3", "4", "5", "6", "7", "8", "9", "\u{b9}", "\u{b2}", "\u{b3}",
            ]
            .contains(&suffix)
        })
    });
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|character| character < '\u{20}' || r#"<>:"/\|?*"#.contains(character))
        || matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        || numbered_device
    {
        return Err(DomainError::new(
            "PATH_DENIED", "Windows output requires an ordinary filename without device, stream or normalization aliases",
        ).field("output"));
    }
    Ok(())
}

/// Normalize the parent and validate the final output name without testing its presence.
pub fn output_candidate(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        return Err(DomainError::new(
            "PATH_DENIED",
            "Output path must be absolute",
        ));
    }
    let name = path
        .file_name()
        .ok_or_else(|| DomainError::new("PATH_DENIED", "Output must name a file"))?;
    validate_output_name(name)?;
    let parent = path
        .parent()
        .ok_or_else(|| DomainError::new("PATH_DENIED", "Output parent is required"))?;
    let parent = fs::canonicalize(parent).map_err(io_error)?;
    Ok(parent.join(name))
}

pub fn output_path(path: &Path) -> Result<PathBuf> {
    let dest = output_candidate(path)?;
    match fs::symlink_metadata(&dest) {
        Ok(_) => {
            return Err(DomainError::new(
                "OUTPUT_COLLISION",
                "Destination already exists; this development path is no-replace only",
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_error(e)),
    }
    Ok(dest)
}
/// Re-resolve a frozen destination instead of accepting a changed directory alias.
pub fn revalidate_output(expected: &str) -> Result<PathBuf> {
    let resolved = output_path(Path::new(expected))?;
    if resolved != Path::new(expected) {
        return Err(DomainError::new(
            "TARGET_CHANGED",
            "The reviewed output parent now resolves to another destination",
        ));
    }
    Ok(resolved)
}

/// Held identity of a reviewed output directory; child changes do not change its identity.
pub struct DirectoryStamp {
    path: PathBuf,
    file: File,
    object: NativeObjectIdentity,
}
impl DirectoryStamp {
    pub fn capture_resolved(path: &Path) -> Result<Self> {
        if !path.is_absolute() || fs::canonicalize(path).map_err(directory_changed)? != path {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Output directory must retain its canonical reviewed path",
            ));
        }
        let file = open_directory_handle(path).map_err(directory_changed)?;
        let object = native_object(&file)?;
        let stamp = Self {
            path: path.to_owned(),
            file,
            object,
        };
        stamp.revalidate()?;
        Ok(stamp)
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    #[cfg(any(unix, windows))]
    pub(crate) fn held_file(&self) -> &File {
        &self.file
    }
    pub fn object_identity(&self) -> Result<NativeObjectIdentity> {
        self.revalidate()?;
        Ok(self.object.clone())
    }
    pub fn require_object(&self, expected: &NativeObjectIdentity) -> Result<()> {
        self.revalidate()?;
        if &self.object != expected {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "The original reviewed output directory has been replaced",
            ));
        }
        Ok(())
    }
    pub fn revalidate(&self) -> Result<()> {
        if fs::canonicalize(&self.path).map_err(directory_changed)? != self.path
            || native_object(&self.file)? != self.object
            || native_object(&open_directory_handle(&self.path).map_err(directory_changed)?)?
                != self.object
        {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "The held output directory no longer names its original reviewed object",
            ));
        }
        Ok(())
    }
    /// Stream names from the held directory. The visitor enforces entry/name/cancellation budgets.
    /// A Unix namespace swap cannot redirect enumeration to an unreviewed directory.
    pub fn for_each_entry(&self, mut visit: impl FnMut(PathBuf) -> Result<()>) -> Result<()> {
        self.revalidate()?;
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let directory = rustix::fs::Dir::read_from(&self.file).map_err(io_error)?;
            for entry in directory {
                let entry = entry.map_err(io_error)?;
                let name = entry.file_name().to_bytes();
                if name == b"." || name == b".." {
                    continue;
                }
                visit(self.path.join(std::ffi::OsStr::from_bytes(name)))?;
            }
        }
        #[cfg(windows)]
        {
            // The held Windows directory excludes delete sharing until enumeration ends.
            for entry in fs::read_dir(&self.path).map_err(io_error)? {
                visit(entry.map_err(io_error)?.path())?;
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = &mut visit;
            return Err(DomainError::new(
                "NATIVE_IDENTITY_UNAVAILABLE",
                "Held-directory enumeration is unavailable on this platform",
            ));
        }
        self.revalidate()
    }
    /// Observe the existence of one child without following a link or listing the directory.
    pub fn child_entry_exists(&self, name: &std::ffi::OsStr) -> Result<bool> {
        child_name(name)?;
        self.revalidate()?;
        #[cfg(unix)]
        let presence = rustix::fs::statat(&self.file, name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW)
            .map(|_| ())
            .map_err(std::io::Error::from);
        #[cfg(not(unix))]
        let presence = fs::symlink_metadata(self.path.join(name)).map(|_| ());
        let exists = match presence {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(io_error(error)),
        };
        self.revalidate()?;
        Ok(exists)
    }

    /// Open exactly one child through this held parent, without following a final link.
    pub fn open_child_source(&self, name: &std::ffi::OsStr) -> Result<SourceStamp> {
        child_name(name)?;
        self.revalidate()?;
        #[cfg(unix)]
        let file = {
            use rustix::fs::{Mode, OFlags};
            File::from(
                rustix::fs::openat(
                    &self.file,
                    name,
                    OFlags::RDONLY
                        | OFlags::NOFOLLOW
                        | OFlags::NONBLOCK
                        | OFlags::CLOEXEC
                        | OFlags::NOCTTY,
                    Mode::empty(),
                )
                .map_err(io_error)?,
            )
        };
        #[cfg(not(unix))]
        let file = open_regular_handle(&self.path.join(name))?;
        let source = SourceStamp::capture_open_resolved(&self.path.join(name), file)?;
        self.revalidate()?;
        Ok(source)
    }
    /// Descend through the held parent; every descendant receives its own retained directory lease.
    pub fn child_directory(&self, name: &std::ffi::OsStr) -> Result<Self> {
        child_name(name)?;
        self.revalidate()?;
        #[cfg(unix)]
        let file = {
            use rustix::fs::{Mode, OFlags};
            File::from(
                rustix::fs::openat(
                    &self.file,
                    name,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(io_error)?,
            )
        };
        #[cfg(not(unix))]
        let file = open_directory_handle(&self.path.join(name))?;
        let child = Self {
            path: self.path.join(name),
            object: native_object(&file)?,
            file,
        };
        child.revalidate()?;
        self.revalidate()?;
        Ok(child)
    }
}
fn child_name(name: &std::ffi::OsStr) -> Result<()> {
    let mut parts = Path::new(name).components();
    if !matches!(parts.next(), Some(std::path::Component::Normal(part)) if part == name)
        || parts.next().is_some()
    {
        return Err(DomainError::new(
            "PATH_DENIED",
            "A held parent accepts exactly one ordinary child name",
        ));
    }
    #[cfg(windows)]
    windows_output_name(name.to_str().ok_or_else(|| {
        DomainError::new(
            "NATIVE_PATH_UNAVAILABLE",
            "A child name must be representable",
        )
    })?)?;
    Ok(())
}
fn directory_changed(error: impl std::fmt::Display) -> DomainError {
    DomainError::new(
        "TARGET_CHANGED",
        format!("Reviewed output directory is unavailable: {error}"),
    )
}

pub fn private_root(path: &Path) -> Result<PathBuf> {
    fs::create_dir_all(path).map_err(io_error)?;
    let root = fs::canonicalize(path).map_err(io_error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).map_err(io_error)?;
    }
    Ok(root)
}
const STARTUP_WITNESS: &str = "owner-cold-start.lock";

pub struct RootLock {
    _file: File,
}
impl RootLock {
    pub fn acquire(root: &Path) -> Result<Self> {
        let path = root.join("owner.lock");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(io_error)?;
        fs2::FileExt::try_lock_exclusive(&file)
            .map_err(|_| DomainError::new("OWNER_BUSY", "Another worker owns this data root"))?;
        Ok(Self { _file: file })
    }

    /// Publish a locked, non-authorizing witness from this exact bootstrap lease.
    pub fn publish_startup_witness(&self, root: &Path) -> Result<Self> {
        let directory = DirectoryStamp::capture_resolved(root)?;
        crate::security::verify_held_private_directory(&directory)?;
        let gate = directory.open_child_source(std::ffi::OsStr::new("owner.lock"))?;
        gate.require_object(&native_object(&self._file)?)?;
        let witness = tempfile::Builder::new()
            .prefix(".owner-cold-start-")
            .tempfile_in(directory.path())
            .map_err(io_error)?;
        fs2::FileExt::try_lock_exclusive(witness.as_file()).map_err(io_error)?;
        directory.revalidate()?;
        let file = witness
            .persist(directory.path().join(STARTUP_WITNESS))
            .map_err(|error| io_error(error.error))?;
        directory.revalidate()?;
        Ok(Self { _file: file })
    }

    /// Observe genuine native contention on a protected, retained witness.
    pub fn startup_witness(root: &Path) -> Result<Option<NativeObjectIdentity>> {
        let name = std::ffi::OsStr::new(STARTUP_WITNESS);
        let directory = DirectoryStamp::capture_resolved(root)?;
        if !directory.child_entry_exists(name)? {
            return Ok(None);
        }
        crate::security::verify_private_file(&directory.path().join(name), 0)?;
        let witness = directory.open_child_source(name)?;
        if witness.byte_len()? != 0 {
            return Ok(None);
        }
        let file = witness.held_file();
        match fs2::FileExt::try_lock_shared(file) {
            Ok(()) => {
                fs2::FileExt::unlock(file).map_err(io_error)?;
                Ok(None)
            }
            Err(error)
                if error.raw_os_error().is_some_and(|code| {
                    Some(code) == fs2::lock_contended_error().raw_os_error()
                }) =>
            {
                let identity = witness.object_identity()?;
                directory.revalidate()?;
                Ok(Some(identity))
            }
            Err(error) => Err(io_error(error)),
        }
    }
}
impl Drop for RootLock {
    fn drop(&mut self) {
        // Release this lease explicitly before closing its descriptor. A child
        // briefly retaining a duplicated open-file description must not extend
        // ownership beyond the Rust lease's lifetime on flock platforms.
        let _ = fs2::FileExt::unlock(&self._file);
    }
}
