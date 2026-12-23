//! Observe the fixture child's staged prefix without opening media bytes.
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const MAX_CHILD_DESCRIPTORS: usize = 128;

pub(super) struct HeldStage {
    name: Option<PathBuf>,
    device: u64,
    inode: u64,
    bytes: u64,
}

fn named_stage(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(".numera-wiz-client-"))
        .is_some_and(|suffix| uuid::Uuid::parse_str(suffix).is_ok())
}

fn fixture_entries(directory: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(directory)
        .unwrap()
        .take(3)
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert!(
        entries.len() <= 2,
        "Unexpected files in the isolated client destination"
    );
    entries
}

pub(super) fn assert_complete(output: &Path, warnings: &Value, total: u64) {
    let directory = output.parent().unwrap();
    let entries = fixture_entries(directory);
    assert!(entries.iter().any(|path| path.as_path() == output));
    if let Some(stage) = entries.iter().find(|path| path.as_path() != output) {
        assert!(named_stage(stage));
        let metadata = fs::symlink_metadata(stage).unwrap();
        let published = fs::symlink_metadata(output).unwrap();
        assert!(metadata.is_file() && published.is_file());
        assert_eq!(metadata.len(), total);
        assert_eq!(
            (metadata.dev(), metadata.ino()),
            (published.dev(), published.ino())
        );
        assert_eq!(warnings, &json!(["CLIENT_STAGING_CLEANUP_PENDING"]));
    } else {
        assert_eq!(warnings, &json!([]));
    }
}

impl HeldStage {
    pub(super) fn observe(pid: u32, directory: &Path, held: u64, total: u64) -> Option<Self> {
        assert!(held > 0 && held < total);
        let destination_device = directory.metadata().ok()?.dev();
        let descriptors = fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
        for (index, entry) in descriptors.take(MAX_CHILD_DESCRIPTORS + 1).enumerate() {
            assert!(
                index < MAX_CHILD_DESCRIPTORS,
                "Client fixture has too many open descriptors"
            );
            let Ok(entry) = entry else { continue };
            let descriptor = entry.path();
            let Ok(link) = fs::read_link(&descriptor) else {
                continue;
            };
            if link.parent() != Some(directory) {
                continue;
            }
            let Ok(metadata) = fs::metadata(&descriptor) else {
                continue;
            };
            if !metadata.is_file() || metadata.dev() != destination_device || metadata.len() != held
            {
                continue;
            }
            let name = match metadata.nlink() {
                0 if link
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with(" (deleted)")) =>
                {
                    None
                }
                1 if named_stage(&link)
                    && fs::symlink_metadata(&link).is_ok_and(|entry| {
                        entry.is_file()
                            && entry.dev() == metadata.dev()
                            && entry.ino() == metadata.ino()
                    }) =>
                {
                    Some(link)
                }
                _ => continue,
            };
            return Some(Self {
                name,
                device: metadata.dev(),
                inode: metadata.ino(),
                bytes: held,
            });
        }
        None
    }

    pub(super) fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(super) fn backend(&self) -> &'static str {
        if self.name.is_some() {
            "named"
        } else {
            "anonymous"
        }
    }

    pub(super) fn assert_cancelled(&self, directory: &Path) {
        let entries = fixture_entries(directory);
        if let Some(name) = &self.name {
            assert_eq!(entries.as_slice(), std::slice::from_ref(name));
            let metadata = fs::symlink_metadata(name).unwrap();
            assert!(metadata.is_file());
            assert_eq!(
                (metadata.dev(), metadata.ino(), metadata.nlink()),
                (self.device, self.inode, 1)
            );
            assert_eq!(metadata.len(), self.bytes);
        } else {
            assert!(
                entries.is_empty(),
                "Anonymous cancellation must leave no destination entry"
            );
        }
    }
}
