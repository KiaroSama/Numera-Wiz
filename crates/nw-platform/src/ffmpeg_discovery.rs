//! Multi-tier FFmpeg/ffprobe discovery and validation (custom path, exe components, PATH, system dirs).
use nw_domain::{DomainError, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiscoveredTools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub source: String,
    pub version_line: Option<String>,
}

fn exe_names() -> (&'static str, &'static str) {
    if cfg!(windows) {
        ("ffmpeg.exe", "ffprobe.exe")
    } else {
        ("ffmpeg", "ffprobe")
    }
}

fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str()
            && let Some(rest) = s.strip_prefix(r"\\?\")
            && !rest.starts_with(r"UNC\")
        {
            let trimmed = PathBuf::from(rest);
            if std::fs::symlink_metadata(&trimmed).is_ok() {
                return trimmed;
            }
        }
    }
    path
}

/// Resolve symlinks/reparse points and return the canonical regular file path.
fn resolve_regular_file(path: &Path) -> Option<PathBuf> {
    let canon = std::fs::canonicalize(path).ok()?;
    let clean = strip_windows_verbatim(canon);
    let meta = std::fs::symlink_metadata(&clean).ok()?;
    (!meta.file_type().is_symlink() && meta.is_file()).then_some(clean)
}

/// Return the shared parent directory only when both executables pass `source_path` admission.
pub fn admitted_components_dir(tools: &DiscoveredTools) -> Option<PathBuf> {
    let (ff_name, fp_name) = exe_names();
    let dir = tools.ffmpeg.parent()?;
    if tools.ffprobe.parent() != Some(dir) {
        return None;
    }
    let ff = dir.join(ff_name);
    let fp = dir.join(fp_name);
    if crate::files::source_path(&ff).is_ok() && crate::files::source_path(&fp).is_ok() {
        Some(dir.to_path_buf())
    } else {
        None
    }
}

/// Probe a directory or executable path to locate canonical regular `(ffmpeg, ffprobe)`.
pub fn pair_from_path(candidate: &Path) -> Option<(PathBuf, PathBuf)> {
    let (ff_name, fp_name) = exe_names();
    let raw_pair = if candidate.is_dir() {
        let ff = candidate.join(ff_name);
        let fp = candidate.join(fp_name);
        if ff.is_file() && fp.is_file() {
            Some((ff, fp))
        } else {
            let bin_ff = candidate.join("bin").join(ff_name);
            let bin_fp = candidate.join("bin").join(fp_name);
            (bin_ff.is_file() && bin_fp.is_file()).then_some((bin_ff, bin_fp))
        }
    } else if candidate.is_file() {
        candidate.parent().and_then(|parent| {
            let name = candidate
                .file_name()?
                .to_string_lossy()
                .to_ascii_lowercase();
            if name == ff_name || name.starts_with("ffmpeg") {
                let fp = parent.join(fp_name);
                fp.is_file().then(|| (candidate.to_path_buf(), fp))
            } else if name == fp_name || name.starts_with("ffprobe") {
                let ff = parent.join(ff_name);
                ff.is_file().then(|| (ff, candidate.to_path_buf()))
            } else {
                None
            }
        })
    } else {
        None
    }?;
    Some((
        resolve_regular_file(&raw_pair.0)?,
        resolve_regular_file(&raw_pair.1)?,
    ))
}

/// Verify an executable pair responds cleanly to `-version` and extract its banner line.
pub fn validate_pair(ffmpeg: &Path, ffprobe: &Path) -> Result<String> {
    if !ffmpeg.is_file() || !ffprobe.is_file() {
        return Err(DomainError::new(
            "COMPONENT_UNAVAILABLE",
            "Both ffmpeg and ffprobe executables must exist at the selected path.",
        ));
    }
    let mut ff_cmd = Command::new(ffmpeg);
    ff_cmd
        .args(["-hide_banner", "-version"])
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        ff_cmd.creation_flags(0x0800_0000);
    }
    let out = ff_cmd.output().map_err(|e| {
        DomainError::new(
            "COMPONENT_UNAVAILABLE",
            format!("Failed to launch ffmpeg at {}: {e}", ffmpeg.display()),
        )
    })?;
    if !out.status.success() {
        return Err(DomainError::new(
            "COMPONENT_UNAVAILABLE",
            format!(
                "ffmpeg exited with status {} during validation.",
                out.status
            ),
        ));
    }
    let mut fp_cmd = Command::new(ffprobe);
    fp_cmd
        .args(["-hide_banner", "-version"])
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        fp_cmd.creation_flags(0x0800_0000);
    }
    let probe_out = fp_cmd.output().map_err(|e| {
        DomainError::new(
            "COMPONENT_UNAVAILABLE",
            format!("Failed to launch ffprobe at {}: {e}", ffprobe.display()),
        )
    })?;
    if !probe_out.status.success() {
        return Err(DomainError::new(
            "COMPONENT_UNAVAILABLE",
            format!(
                "ffprobe exited with status {} during validation.",
                probe_out.status
            ),
        ));
    }
    let banner = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .trim()
        .to_owned();
    Ok(banner)
}

fn search_path_env() -> Option<(PathBuf, PathBuf)> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        if let Some(pair) = pair_from_path(&dir) {
            return Some(pair);
        }
    }
    None
}

fn standard_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        dirs.push(PathBuf::from(r"G:\Program Files\ffmpeg\bin"));
        dirs.push(PathBuf::from(r"C:\Program Files\ffmpeg\bin"));
        dirs.push(PathBuf::from(r"C:\ffmpeg\bin"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(
                PathBuf::from(local)
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links"),
            );
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            dirs.push(PathBuf::from(profile).join("scoop").join("shims"));
        }
        if let Some(choco) = std::env::var_os("ChocolateyInstall") {
            dirs.push(PathBuf::from(choco).join("bin"));
        }
    }
    #[cfg(unix)]
    {
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/usr/bin"));
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
    }
    dirs
}

/// Discover FFmpeg/ffprobe in priority order without forcing bundled payloads.
pub fn discover(
    explicit_dir: Option<&Path>,
    custom_ffmpeg: Option<&str>,
    custom_ffprobe: Option<&str>,
    data_dir: Option<&Path>,
    allow_system: bool,
) -> Option<DiscoveredTools> {
    if let Some(dir) = explicit_dir
        && let Some((ffmpeg, ffprobe)) = pair_from_path(dir)
    {
        return Some(DiscoveredTools {
            ffmpeg,
            ffprobe,
            source: "components_dir".into(),
            version_line: None,
        });
    }
    if let Some(raw_ff) = custom_ffmpeg.map(str::trim).filter(|s| !s.is_empty()) {
        let ff_path = PathBuf::from(raw_ff);
        let pair = if let Some(raw_fp) = custom_ffprobe.map(str::trim).filter(|s| !s.is_empty()) {
            let fp_path = PathBuf::from(raw_fp);
            resolve_regular_file(&ff_path).zip(resolve_regular_file(&fp_path))
        } else {
            pair_from_path(&ff_path)
        };
        if let Some((ffmpeg, ffprobe)) = pair {
            return Some(DiscoveredTools {
                ffmpeg,
                ffprobe,
                source: "custom".into(),
                version_line: None,
            });
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        for rel in [
            parent.join("components"),
            parent.join("..").join("components"),
        ] {
            if let Some((ffmpeg, ffprobe)) = pair_from_path(&rel) {
                return Some(DiscoveredTools {
                    ffmpeg,
                    ffprobe,
                    source: "local_components".into(),
                    version_line: None,
                });
            }
        }
    }
    if let Some(data) = data_dir
        && let Some((ffmpeg, ffprobe)) = pair_from_path(&data.join("components"))
    {
        return Some(DiscoveredTools {
            ffmpeg,
            ffprobe,
            source: "data_components".into(),
            version_line: None,
        });
    }
    if !allow_system || std::env::var_os("NW_NO_SYSTEM_FFMPEG").is_some() {
        return None;
    }
    if let Some((ffmpeg, ffprobe)) = search_path_env() {
        return Some(DiscoveredTools {
            ffmpeg,
            ffprobe,
            source: "system_path".into(),
            version_line: None,
        });
    }
    for dir in standard_dirs() {
        if let Some((ffmpeg, ffprobe)) = pair_from_path(&dir) {
            return Some(DiscoveredTools {
                ffmpeg,
                ffprobe,
                source: "system_dir".into(),
                version_line: None,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_pair_from_directory_and_sibling_executable() {
        let dir = tempfile::tempdir().unwrap();
        let (ff_name, fp_name) = exe_names();
        let ff = dir.path().join(ff_name);
        let fp = dir.path().join(fp_name);
        std::fs::write(&ff, b"stub").unwrap();
        std::fs::write(&fp, b"stub").unwrap();
        let ff_real = resolve_regular_file(&ff).unwrap();
        let fp_real = resolve_regular_file(&fp).unwrap();
        assert_eq!(
            pair_from_path(dir.path()),
            Some((ff_real.clone(), fp_real.clone()))
        );
        assert_eq!(
            pair_from_path(&ff),
            Some((ff_real.clone(), fp_real.clone()))
        );
        assert_eq!(
            pair_from_path(&fp),
            Some((ff_real.clone(), fp_real.clone()))
        );
        let found = discover(None, Some(&ff.to_string_lossy()), None, None, false).unwrap();
        assert_eq!(found.source, "custom");
        assert_eq!(found.ffmpeg, ff_real);
        assert!(admitted_components_dir(&found).is_some());

        let found_explicit_pair = discover(
            None,
            Some(&ff.to_string_lossy()),
            Some(&fp.to_string_lossy()),
            None,
            false,
        )
        .unwrap();
        assert_eq!(found_explicit_pair.source, "custom");
        assert_eq!(found_explicit_pair.ffprobe, fp_real);

        let found_dir = discover(Some(dir.path()), None, None, None, false).unwrap();
        assert_eq!(found_dir.source, "components_dir");
    }

    #[test]
    fn resolves_bin_subdir_data_components_and_validates_missing() {
        let root = tempfile::tempdir().unwrap();
        let (ff_name, fp_name) = exe_names();
        let bin = root.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let ff = bin.join(ff_name);
        let fp = bin.join(fp_name);
        std::fs::write(&ff, b"stub").unwrap();
        std::fs::write(&fp, b"stub").unwrap();
        let ff_real = resolve_regular_file(&ff).unwrap();
        let fp_real = resolve_regular_file(&fp).unwrap();
        assert_eq!(pair_from_path(root.path()), Some((ff_real, fp_real)));

        let data = tempfile::tempdir().unwrap();
        let comp = data.path().join("components");
        std::fs::create_dir_all(&comp).unwrap();
        std::fs::write(comp.join(ff_name), b"stub").unwrap();
        std::fs::write(comp.join(fp_name), b"stub").unwrap();
        let found_data = discover(None, None, None, Some(data.path()), false).unwrap();
        assert_eq!(found_data.source, "data_components");

        let empty = tempfile::tempdir().unwrap();
        assert_eq!(pair_from_path(empty.path()), None);
        assert!(discover(None, None, None, Some(empty.path()), false).is_none());
        let err =
            validate_pair(&empty.path().join(ff_name), &empty.path().join(fp_name)).unwrap_err();
        assert_eq!(err.code, "COMPONENT_UNAVAILABLE");
        assert!(!standard_dirs().is_empty());
    }

    #[test]
    fn resolves_symlink_and_admits_regular_components_dir() {
        let real = tempfile::tempdir().unwrap();
        let link_parent = tempfile::tempdir().unwrap();
        let (ff_name, fp_name) = exe_names();
        let real_ff = real.path().join(ff_name);
        let real_fp = real.path().join(fp_name);
        std::fs::write(&real_ff, b"stub").unwrap();
        std::fs::write(&real_fp, b"stub").unwrap();
        let link_dir = link_parent.path().join("link-bin");

        #[cfg(unix)]
        std::os::unix::fs::symlink(real.path(), &link_dir).unwrap();
        #[cfg(windows)]
        {
            let status = Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link_dir)
                .arg(real.path())
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J failed");
        }

        let found = discover(Some(&link_dir), None, None, None, false).unwrap();
        assert_eq!(found.ffmpeg, resolve_regular_file(&real_ff).unwrap());
        assert_eq!(found.ffprobe, resolve_regular_file(&real_fp).unwrap());
        let admitted = admitted_components_dir(&found).expect("canonical dir must be admitted");
        assert!(crate::files::source_path(&admitted.join(ff_name)).is_ok());
        assert!(crate::files::source_path(&admitted.join(fp_name)).is_ok());

        #[cfg(windows)]
        {
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let winget = PathBuf::from(local)
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links");
                if winget.join("ffmpeg.exe").exists()
                    && let Some(winget_tools) = discover(Some(&winget), None, None, None, false)
                {
                    let dir = admitted_components_dir(&winget_tools)
                        .expect("WinGet canonical FFmpeg dir must pass source_path");
                    assert!(crate::files::source_path(&dir.join("ffmpeg.exe")).is_ok());
                    assert!(crate::files::source_path(&dir.join("ffprobe.exe")).is_ok());
                }
            }
        }
    }
}
