//! User-configurable workspace, cache, and temp storage paths (zero forced `C:` dependency).
use nw_domain::{DomainError, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoragePaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub temp_dir: PathBuf,
}

impl StoragePaths {
    pub fn from_root(
        data_root: &Path,
        custom_cache: Option<&str>,
        custom_temp: Option<&str>,
    ) -> Self {
        let env_cache = std::env::var_os("NW_CACHE_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let env_temp = std::env::var_os("NW_TEMP_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let cache_dir = custom_cache
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or(env_cache)
            .unwrap_or_else(|| data_root.join("cache"));
        let temp_dir = custom_temp
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or(env_temp)
            .unwrap_or_else(|| data_root.join("temp"));
        Self {
            data_dir: data_root.to_path_buf(),
            cache_dir,
            temp_dir,
        }
    }

    pub fn ensure_writable(path: &Path) -> Result<PathBuf> {
        if path.as_os_str().is_empty()
            || !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(DomainError::new(
                "PATH_DENIED",
                format!(
                    "Storage path must be an absolute path without parent traversal segments: {}",
                    path.display()
                ),
            ));
        }
        let clean = path.to_path_buf();
        fs::create_dir_all(&clean).map_err(|e| {
            DomainError::new(
                "PATH_DENIED",
                format!("Cannot create directory {}: {e}", clean.display()),
            )
        })?;
        let canonical = fs::canonicalize(&clean).map_err(|e| {
            DomainError::new(
                "PATH_DENIED",
                format!("Cannot resolve directory {}: {e}", clean.display()),
            )
        })?;
        let probe = canonical.join(format!(".nw-write-check-{}", uuid::Uuid::new_v4()));
        fs::write(&probe, b"ok").map_err(|e| {
            DomainError::new(
                "PATH_DENIED",
                format!("Directory {} is not writable: {e}", canonical.display()),
            )
        })?;
        let _ = fs::remove_file(&probe);
        Ok(canonical)
    }
}

/// Optional portable config next to the executable so users can relocate all storage off `C:`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortableStorageConfig {
    pub data_dir: Option<String>,
    pub cache_dir: Option<String>,
    pub temp_dir: Option<String>,
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
}

pub fn load_portable_config() -> Option<PortableStorageConfig> {
    let exe = std::env::current_exe().ok()?;
    let cfg_path = exe.parent()?.join("storage-paths.json");
    let raw = fs::read(cfg_path).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// Resolve the active temp directory without falling back to `C:\Users\...\Temp` when configured.
pub fn resolve_temp_dir(fallback_root: &Path) -> PathBuf {
    if let Some(env_dir) = std::env::var_os("NW_TEMP_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(env_dir);
    }
    if let Some(cfg) = load_portable_config()
        && let Some(t) = cfg.temp_dir.filter(|s| !s.trim().is_empty())
    {
        return PathBuf::from(t);
    }
    fallback_root.join("temp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_and_validates_custom_storage_dirs() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("my-cache");
        let temp = root.path().join("my-temp");
        let paths = StoragePaths::from_root(
            root.path(),
            Some(&cache.to_string_lossy()),
            Some(&temp.to_string_lossy()),
        );
        assert_eq!(paths.cache_dir, cache);
        assert_eq!(paths.temp_dir, temp);
        assert!(StoragePaths::ensure_writable(&paths.cache_dir).is_ok());
        assert!(StoragePaths::ensure_writable(&paths.temp_dir).is_ok());
    }
}
