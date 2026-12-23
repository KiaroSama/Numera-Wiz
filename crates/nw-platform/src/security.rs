//! OS-enforced protection is established before credentials are written.
use crate::files::{diagnostic_io_error, io_error};
use nw_domain::{DomainError, Result};
#[cfg(all(test, windows))]
use std::process::Command;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod embedded_repair;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use embedded_repair::replace_embedded_executable;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::PipeSecurity;
#[cfg(windows)]
use windows::protect as protect_windows;

/// Prefix of legacy Windows ACL evidence files in protected directories.
/// Native checks no longer create these files; old retained names remain part of
/// directory-reader protocols and their regression fixtures.
pub const ACL_EVIDENCE_PREFIX: &str = ".credential-acl-check-";

fn denied(message: impl Into<String>) -> DomainError {
    DomainError::new("INSECURE_DATA_ROOT", message)
}
pub fn private_directory(path: &Path) -> Result<PathBuf> {
    let existed = path
        .try_exists()
        .map_err(|error| diagnostic_io_error("private_directory.exists", error))?;
    if !existed {
        #[cfg(windows)]
        windows::create_directory(path)?;
        #[cfg(not(windows))]
        {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder
                .create(path)
                .map_err(|error| diagnostic_io_error("private_directory.create", error))?;
        }
    }
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| diagnostic_io_error("private_directory.metadata", error))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(denied(
            "Credential/store directory must be a real owned directory",
        ));
    }
    let canonical = fs::canonicalize(path)
        .map_err(|error| diagnostic_io_error("private_directory.canonicalize", error))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let uid = rustix::process::geteuid().as_raw();
        if metadata.uid() != uid || metadata.permissions().mode() & 0o077 != 0 {
            return Err(denied(
                "Directory must belong to the current user and exclude group/other access; choose a protected data root",
            ));
        }
    }
    #[cfg(windows)]
    protect_windows(&canonical)?;
    Ok(canonical)
}
pub(crate) fn verify_held_private_directory(stamp: &crate::files::DirectoryStamp) -> Result<()> {
    stamp.revalidate()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let metadata = stamp.held_file().metadata().map_err(io_error)?;
        if metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.permissions().mode() & 0o077 != 0
        {
            return Err(denied("Held staging directory is not private to the owner"));
        }
    }
    #[cfg(windows)]
    protect_windows(stamp.path())?;
    stamp.revalidate()
}

#[cfg(all(test, windows))]
fn system_tool(name: &str) -> Result<PathBuf> {
    let root =
        std::env::var_os("SystemRoot").ok_or_else(|| denied("Windows SystemRoot unavailable"))?;
    let root_path = PathBuf::from(root);
    if !root_path.is_absolute()
        || root_path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(denied("Invalid Windows SystemRoot path"));
    }
    Ok(root_path.join("System32").join(name))
}
#[cfg(any(windows, test))]
fn check_dacl(text: &str, sid: &str) -> Result<()> {
    let mut own = false;
    let mut entries = 0;
    for entry in text
        .lines()
        .filter_map(|line| line.find("D:").map(|at| &line[at..]))
        .flat_map(|line| line.split('(').skip(1))
    {
        let entry = entry
            .split(')')
            .next()
            .ok_or_else(|| denied("Invalid ACL evidence"))?;
        let parts = entry.split(';').collect::<Vec<_>>();
        if parts.len() != 6 || parts[0] != "A" {
            return Err(denied("Unsupported ACL entry in protected directory"));
        }
        // Windows may serialize the current local Administrator SID using its LA alias.
        let current = parts[5] == sid
            || (parts[5] == "LA" && sid.starts_with("S-1-5-21-") && sid.ends_with("-500"));
        let privileged = ["SY", "BA", "S-1-5-18", "S-1-5-32-544"].contains(&parts[5]);
        if !current && !privileged {
            return Err(denied(format!(
                "Directory has a disallowed ACL trustee {}; choose a protected root",
                parts[5]
            )));
        }
        if current
            && (parts[2] == "FA"
                || parts[2]
                    .strip_prefix("0x")
                    .is_some_and(|mask| u32::from_str_radix(mask, 16) == Ok(0x1f01ff)))
        {
            own = true;
        }
        entries += 1;
    }
    if !own || entries == 0 {
        return Err(denied(format!(
            "Current user full-control ACL was not verified (entries={entries}); ACL evidence: {}",
            text.chars()
                .take(512)
                .flat_map(char::escape_debug)
                .collect::<String>()
        )));
    }
    Ok(())
}

/// Pipe policy is intentionally independent of the older directory policy.
/// The expected trustee is canonicalized by Windows from an owned descriptor
/// containing the exact TokenUser SID. A RID suffix is never alias authority.
#[cfg(any(windows, test))]
fn check_pipe_dacl(text: &str, expected_trustee: &str) -> Result<()> {
    if pipe_trustee(text)? != expected_trustee {
        return Err(denied(
            "Pipe DACL trustee differs from exact current-user policy",
        ));
    }
    Ok(())
}
#[cfg(any(windows, test))]
fn pipe_trustee(text: &str) -> Result<&str> {
    let ace = text
        .strip_prefix("D:P(")
        .and_then(|value| value.strip_suffix(')'))
        .ok_or_else(|| denied("Pipe DACL must be protected with one allow ACE"))?;
    if ace.contains(['(', ')', '\n', '\r']) {
        return Err(denied("Unexpected pipe DACL text"));
    }
    let mut fields = ace.split(';');
    let values = std::array::from_fn::<_, 6, _>(|_| fields.next());
    let [
        Some(kind),
        Some(flags),
        Some(mask),
        Some(object),
        Some(inherited),
        Some(trustee),
    ] = values
    else {
        return Err(denied("Malformed pipe ACE"));
    };
    let full = mask == "FA"
        || mask
            .strip_prefix("0x")
            .is_some_and(|value| u32::from_str_radix(value, 16) == Ok(0x1f01ff));
    if fields.next().is_some()
        || kind != "A"
        || !flags.is_empty()
        || !object.is_empty()
        || !inherited.is_empty()
        || trustee.is_empty()
        || !full
    {
        return Err(denied("Pipe DACL differs from exact current-user policy"));
    }
    Ok(trustee)
}

pub fn verify_private_file(path: &Path, limit: u64) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| denied("Protected parent required"))?;
    private_directory(parent)?;
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > limit {
        return Err(denied(
            "Credential/runtime file is not an admitted bounded regular file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.permissions().mode() & 0o077 != 0
            || metadata.uid() != fs::metadata(parent).map_err(io_error)?.uid()
        {
            return Err(denied("Credential/runtime file permissions are too broad"));
        }
    }
    #[cfg(windows)]
    protect_windows(path)?;
    Ok(())
}
pub fn read_private(path: &Path, limit: u64) -> Result<Vec<u8>> {
    verify_private_file(path, limit)?;
    fs::read(path).map_err(io_error)
}
pub fn write_private(path: &Path, bytes: &[u8], replace_owned: bool) -> Result<()> {
    let parent = private_directory(
        path.parent()
            .ok_or_else(|| denied("Protected parent required"))?,
    )?;
    let mut file = tempfile::Builder::new()
        .prefix(".credential-")
        .tempfile_in(&parent)
        .map_err(|error| diagnostic_io_error("private_write.create", error))?;
    file.write_all(bytes)
        .map_err(|error| diagnostic_io_error("private_write.write", error))?;
    file.as_file()
        .sync_all()
        .map_err(|error| diagnostic_io_error("private_write.sync", error))?;
    if replace_owned {
        #[cfg(windows)]
        persist_owned_windows(file, path)?;
        #[cfg(not(windows))]
        file.persist(path)
            .map_err(|error| diagnostic_io_error("private_write.persist", error.error))?;
    } else {
        file.persist_noclobber(path)
            .map_err(|error| io_error(error.error))?;
    }
    #[cfg(unix)]
    fs::File::open(parent)
        .and_then(|file| file.sync_all())
        .map_err(io_error)?;
    Ok(())
}

#[cfg(windows)]
fn persist_owned_windows(mut file: tempfile::NamedTempFile, path: &Path) -> Result<()> {
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};

    // A concurrent reader can briefly prevent MoveFileExW from replacing the
    // previous runtime record. Retry the same synced file within the existing
    // startup budget. Keep the old record intact if replacement never succeeds.
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        match file.persist(path) {
            Ok(_) => return Ok(()),
            Err(problem)
                if problem.error.raw_os_error().is_some_and(|code| {
                    code == ERROR_ACCESS_DENIED as i32 || code == ERROR_SHARING_VIOLATION as i32
                }) && Instant::now() < deadline =>
            {
                file = problem.file;
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(problem) => {
                return Err(diagnostic_io_error("private_write.persist", problem.error));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn private_parent_does_not_substitute_for_the_credential_files_own_dacl() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("credential.txt");
        write_private(&path, b"private file ACL fixture", false).unwrap();
        assert!(read_private(&path, 128).is_ok());
        let changed = Command::new(system_tool("icacls.exe").unwrap())
            .arg(&path)
            .args(["/grant", "*S-1-1-0:R", "/q"])
            .output()
            .unwrap();
        assert!(changed.status.success());
        assert_eq!(
            read_private(&path, 128).unwrap_err().code,
            "INSECURE_DATA_ROOT"
        );
        let directory = private_directory(&root.path().join("existing-directory")).unwrap();
        let changed = Command::new(system_tool("icacls.exe").unwrap())
            .arg(&directory)
            .args(["/grant", "*S-1-1-0:(OI)(CI)R", "/q"])
            .output()
            .unwrap();
        assert!(changed.status.success());
        for _ in 0..2 {
            assert_eq!(
                windows::creation_collision(&directory)
                    .unwrap()
                    .unwrap_err()
                    .code,
                "INSECURE_DATA_ROOT",
                "A native creation collision must refuse an existing broad DACL without repair"
            );
            assert_eq!(
                private_directory(&directory).unwrap_err().code,
                "INSECURE_DATA_ROOT",
                "An existing broad DACL must be refused without repairing it"
            );
        }
        let _relay_guard = crate::process::RELAY_CASE_GATE
            .lock()
            .expect("Relay test gate poisoned");
        crate::process::run_native_lifetime_cases();
        crate::process::direct_cases();
    }
    #[test]
    fn local_admin_sid_alias_does_not_admit_everyone_or_another_normal_user() {
        assert!(check_dacl("D:PAI(A;OICI;FA;;;LA)", "S-1-5-21-1-2-3-500").is_ok());
        assert!(check_dacl("D:PAI(A;OICI;FA;;;LA)", "S-1-5-21-1-2-3-1001").is_err());
        assert!(
            check_dacl(
                "D:PAI(A;OICI;FA;;;S-1-5-21-1-2-3-1001)(A;;FR;;;WD)",
                "S-1-5-21-1-2-3-1001"
            )
            .is_err()
        );
        let sid = "S-1-5-21-1-2-3-1001";
        for mask in ["FA", "0x1f01ff"] {
            assert!(check_pipe_dacl(&format!("D:P(A;;{mask};;;{sid})"), sid).is_ok());
        }
        assert!(check_pipe_dacl("D:P(A;;FA;;;LA)", "S-1-5-21-1-2-3-500").is_err());
        assert!(check_pipe_dacl("D:P(A;;FA;;;LA)", "LA").is_ok());
        assert!(check_pipe_dacl("D:P(A;;FA;;;S-1-5-21-9-8-7-500)", "S-1-5-21-1-2-3-500").is_err());
        for bad in [
            "",
            "D:",
            "D:P",
            "D:NO_ACCESS_CONTROL",
            "D:(A;;FA;;;S-1-5-21-1-2-3-1001)",
            "D:P(A;OI;FA;;;S-1-5-21-1-2-3-1001)",
            "D:P(A;CI;FA;;;S-1-5-21-1-2-3-1001)",
            "D:P(A;ID;FA;;;S-1-5-21-1-2-3-1001)",
            "D:P(OA;;FA;;;S-1-5-21-1-2-3-1001)",
            "D:P(XA;;FA;;;S-1-5-21-1-2-3-1001)",
            "D:P(A;;FR;;;S-1-5-21-1-2-3-1001)",
            "D:P(A;;FA;;;LA)",
            "D:P(A;;FA;;;WD)",
            "D:P(A;;FA;;;SY)",
            "D:P(A;;FA;;;BA)",
            "D:P(A;;FA;;;S-1-5-21-1-2-3-1001)(A;;FA;;;SY)",
            "D:P(A;;FA;;;S-1-5-21-1-2-3-1001)tail",
        ] {
            assert!(check_pipe_dacl(bad, sid).is_err(), "{bad}");
        }
    }
    #[test]
    fn credentials_are_protected_and_existing_exports_are_preserved() {
        #[cfg(all(windows, target_arch = "x86_64"))]
        if crate::claims::run_cancellation_fixture_child() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let secure = root.path().join("owned-auth");
        private_directory(&secure).unwrap();
        let nested = secure.join("new-parent/new-child");
        private_directory(&nested).unwrap();
        private_directory(nested.parent().unwrap()).unwrap();
        let path = secure.join("token");
        write_private(&path, b"first", false).unwrap();
        assert_eq!(read_private(&path, 64).unwrap(), b"first");
        assert!(write_private(&path, b"replacement", false).is_err());
        assert_eq!(read_private(&path, 64).unwrap(), b"first");
        assert!(read_private(&path, 2).is_err());
        let _relay_guard = crate::process::RELAY_CASE_GATE
            .lock()
            .expect("Relay test gate poisoned");
        crate::process::foundation_cases();
        crate::process::compute_environment_cases();
    }
    #[cfg(unix)]
    #[test]
    fn an_existing_shared_directory_is_rejected() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            private_directory(root.path()).unwrap_err().code,
            "INSECURE_DATA_ROOT"
        );
        let _relay_guard = crate::process::RELAY_CASE_GATE
            .lock()
            .expect("Relay test gate poisoned");
        crate::process::direct_cases();
    }
}
