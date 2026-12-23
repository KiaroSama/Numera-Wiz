//! Native file and directory handles and physical-identity observations.
use super::{diagnostic_io_error, io_error};
#[cfg(any(unix, windows))]
use nw_domain::records::NativeObjectKind;
use nw_domain::{DomainError, Result, records::NativeObjectIdentity};
#[cfg(windows)]
use std::fs::OpenOptions;
use std::{fs::File, path::Path};

pub(super) fn open_regular_handle(path: &Path) -> Result<File> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags};
        let parent = path
            .parent()
            .ok_or_else(|| DomainError::new("PATH_DENIED", "A source parent is required"))?;
        let directory = open_directory_handle(parent)?;
        let name = path
            .file_name()
            .ok_or_else(|| DomainError::new("PATH_DENIED", "A source filename is required"))?;
        let descriptor = rustix::fs::openat(
            &directory,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY,
            Mode::empty(),
        )
        .map_err(io_error)?;
        File::from(descriptor)
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(path)
            .map_err(|error| diagnostic_io_error("regular_file.open", error))?
    };
    #[cfg(not(any(unix, windows)))]
    let file = File::open(path).map_err(io_error)?;
    let metadata = file
        .metadata()
        .map_err(|error| diagnostic_io_error("regular_file.metadata", error))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(DomainError::new(
            "INPUT_DENIED",
            "An opened ordinary regular file is required",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(DomainError::new(
                "INPUT_DENIED",
                "An ordinary input cannot be a reparse point",
            ));
        }
    }
    Ok(file)
}

pub(super) fn open_directory_handle(path: &Path) -> Result<File> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags};
        if !path.is_absolute() {
            return Err(DomainError::new(
                "PATH_DENIED",
                "An absolute directory is required",
            ));
        }
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut descriptor =
            rustix::fs::open(Path::new("/"), flags, Mode::empty()).map_err(io_error)?;
        for part in path.components() {
            match part {
                std::path::Component::RootDir => {}
                std::path::Component::Normal(name) => {
                    descriptor = rustix::fs::openat(&descriptor, name, flags, Mode::empty())
                        .map_err(io_error)?;
                }
                _ => {
                    return Err(DomainError::new(
                        "PATH_DENIED",
                        "Directory ancestry must contain ordinary components only",
                    ));
                }
            }
        }
        File::from(descriptor)
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
            FILE_SHARE_WRITE,
        };
        // Excluding delete sharing retains the parent namespace while this lease is live.
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(path)
            .map_err(io_error)?
    };
    #[cfg(not(any(unix, windows)))]
    let file = File::open(path).map_err(io_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(DomainError::new(
            "TARGET_CHANGED",
            "An ordinary output directory is required",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Output directories cannot be reparse points",
            ));
        }
    }
    Ok(file)
}

// Detect ordinary in-place writes even when an application restores mtime.
// Access time is intentionally excluded: our own content reads can update it.
// This is a cheap guard, not an immutable snapshot or a substitute for content hashes.
#[cfg(unix)]
pub(super) fn native_change_time(file: &File) -> Result<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(io_error)?;
    Ok((metadata.ctime(), metadata.ctime_nsec()))
}
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "One borrowed-handle FILE_BASIC_INFO query with a checked output buffer and lifetime"
)]
pub(super) fn native_change_time(file: &File) -> Result<(i64, i64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx,
    };
    let mut information = FILE_BASIC_INFO::default();
    // SAFETY: File retains its valid handle for the call. The initialized repr(C)
    // buffer is exclusively borrowed and exactly the requested size. No pointer
    // escapes, and its contents are read only after a successful query.
    let succeeded = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            std::ptr::from_mut(&mut information).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if succeeded == 0 {
        return Err(DomainError::new(
            "NATIVE_IDENTITY_UNAVAILABLE",
            format!(
                "Windows source change time is unavailable: {}",
                std::io::Error::last_os_error()
            ),
        ));
    }
    // Windows reports one 100-nanosecond tick count. It can be deliberately set
    // or suppressed by a writer, so full hash verification remains mandatory.
    Ok((information.ChangeTime, 0))
}
#[cfg(not(any(unix, windows)))]
pub(super) fn native_change_time(_file: &File) -> Result<(i64, i64)> {
    Err(DomainError::new(
        "NATIVE_IDENTITY_UNAVAILABLE",
        "No admitted source change stamp on this target",
    ))
}
pub(crate) fn native_object(file: &File) -> Result<NativeObjectIdentity> {
    let metadata = file.metadata().map_err(io_error)?;
    #[cfg(unix)]
    let (kind, volume, object) = {
        use std::os::unix::fs::MetadataExt;
        (
            NativeObjectKind::UnixDeviceInode,
            metadata.dev().to_string(),
            metadata.ino().to_string(),
        )
    };
    #[cfg(windows)]
    let (kind, volume, object) = {
        let (volume, id) = windows_object(file)?;
        (
            NativeObjectKind::WindowsFileId128,
            volume.to_string(),
            hex::encode(id),
        )
    };
    #[cfg(not(any(unix, windows)))]
    return Err(DomainError::new(
        "NATIVE_PATH_UNAVAILABLE",
        "No admitted native object identity on this target",
    ));
    #[cfg(any(unix, windows))]
    {
        let created_ns =
            metadata
                .created()
                .ok()
                .map(|time| match time.duration_since(std::time::UNIX_EPOCH) {
                    Ok(duration) => duration.as_nanos().to_string(),
                    Err(error) => format!("-{}", error.duration().as_nanos()),
                });
        Ok(NativeObjectIdentity {
            schema_version: 1,
            kind,
            volume,
            object,
            created_ns,
        })
    }
}
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "One borrowed-handle Win32 FILE_ID_INFO query; its output buffer and lifetime are checked here"
)]
fn windows_object(file: &File) -> Result<(u64, [u8; 16])> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };
    let mut information = FILE_ID_INFO::default();
    // SAFETY: File keeps its valid disk handle alive for this call. The initialized,
    // exclusively borrowed repr(C) FILE_ID_INFO has the exact size passed to Win32.
    // No pointer is retained, and output is consumed only after a nonzero result.
    let succeeded = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            std::ptr::from_mut(&mut information).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if succeeded == 0 {
        return Err(DomainError::new(
            "NATIVE_IDENTITY_UNAVAILABLE",
            format!(
                "Full Windows file identity is unavailable: {}",
                std::io::Error::last_os_error()
            ),
        ));
    }
    Ok((
        information.VolumeSerialNumber,
        information.FileId.Identifier,
    ))
}
