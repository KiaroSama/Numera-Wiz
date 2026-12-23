//! Keep the reviewed Windows media object read-only until its native Job closes.
use super::{DirectoryStamp, SourceStamp, diagnostic_io_error, source_path};
use nw_domain::{DomainError, Result, records::FileIdentity};
use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::{
    Foundation::ERROR_SHARING_VIOLATION,
    Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ},
};

pub struct PinnedMediaSource {
    stamp: SourceStamp,
    caption: Option<Arc<PinnedCaptionPaths>>,
}

/// Exact ordinary names and read-only bytes used by the native caption filter.
pub struct PinnedCaptionPaths {
    directories: [DirectoryStamp; 3],
    subtitle: SourceStamp,
    font: SourceStamp,
}

impl PinnedCaptionPaths {
    pub fn capture(directories: [DirectoryStamp; 3], subtitle: &Path, font: &Path) -> Result<Self> {
        let [workspace, captions, fonts] = &directories;
        if captions.path().parent() != Some(workspace.path())
            || fonts.path().parent() != Some(captions.path())
            || subtitle.parent() != Some(captions.path())
            || font.parent() != Some(fonts.path())
        {
            return Err(DomainError::new(
                "PATH_DENIED",
                "Caption files must belong to their retained owned directories",
            ));
        }
        let pins = Self {
            subtitle: PinnedMediaSource::capture_resolved(subtitle)?.stamp,
            font: PinnedMediaSource::capture_resolved(font)?.stamp,
            directories,
        };
        pins.revalidate()?;
        Ok(pins)
    }

    pub fn verify_bytes(
        &self,
        subtitle: &FileIdentity,
        font: &FileIdentity,
        maximum_bytes: u64,
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.revalidate()?;
        for (stamp, expected) in [(&self.subtitle, subtitle), (&self.font, font)] {
            let actual = stamp.identity_with_limit(cancel, maximum_bytes)?;
            if actual.bytes != expected.bytes || actual.sha256 != expected.sha256 {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "The held caption dependency differs from the reviewed bytes",
                ));
            }
        }
        self.revalidate()
    }

    pub fn revalidate(&self) -> Result<()> {
        for directory in &self.directories {
            directory.revalidate()?;
        }
        self.subtitle.revalidate()?;
        self.font.revalidate()
    }
}

impl PinnedMediaSource {
    pub fn capture_resolved(path: &Path) -> Result<Self> {
        if source_path(path)? != path {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The NVIDIA input no longer names its reviewed source path",
            ));
        }
        // Deny existing and new write/delete handles, including through aliases.
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(path)
            .map_err(|error| {
                if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
                    let mut busy = DomainError::new(
                        "SOURCE_BUSY",
                        "Close the process writing or replacing the reviewed NVIDIA input and retry",
                    );
                    busy.retryable = true;
                    busy
                } else {
                    diagnostic_io_error("gpu_source.open", error)
                }
            })?;
        Ok(Self {
            stamp: SourceStamp::capture_open_resolved(path, file)?,
            caption: None,
        })
    }

    pub fn stamp(&self) -> &SourceStamp {
        &self.stamp
    }

    pub fn with_caption(mut self, caption: Arc<PinnedCaptionPaths>) -> Result<Self> {
        caption.revalidate()?;
        self.caption = Some(caption);
        Ok(self)
    }

    pub(crate) fn revalidate(&self) -> Result<()> {
        self.stamp.revalidate()?;
        if let Some(caption) = &self.caption {
            caption.revalidate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn exercise_sharing() {
    let root = tempfile::tempdir().unwrap();
    let parent = std::fs::canonicalize(root.path()).unwrap();
    let source = parent.join("reviewed.bin");
    let renamed = parent.join("renamed.bin");
    std::fs::write(&source, b"frozen media").unwrap();
    let writer = OpenOptions::new().write(true).open(&source).unwrap();
    let denied = PinnedMediaSource::capture_resolved(&source).err().unwrap();
    assert_eq!(denied.code, "SOURCE_BUSY");
    assert!(denied.retryable);
    drop(writer);

    let alias = parent.join("alias.bin");
    std::fs::hard_link(&source, &alias).unwrap();
    let pinned = PinnedMediaSource::capture_resolved(&source).unwrap();
    let proof = PinnedMediaSource::capture_resolved(&alias).unwrap();
    assert_eq!(
        pinned.stamp().object_identity().unwrap(),
        proof.stamp().object_identity().unwrap()
    );
    assert!(OpenOptions::new().write(true).open(&alias).is_err());
    assert!(std::fs::remove_file(&alias).is_err());
    assert!(OpenOptions::new().write(true).open(&source).is_err());
    assert!(std::fs::rename(&source, &renamed).is_err());
    let expected = nw_domain::projects::hash(b"frozen media");
    let token = tokio_util::sync::CancellationToken::new();
    let actual = pinned.stamp().identity_with_limit(&token, 12).unwrap();
    assert_eq!(actual.sha256, expected);
    pinned.stamp().revalidate().unwrap();
    drop(proof);
    drop(pinned);
    std::fs::remove_file(&alias).unwrap();
    std::fs::rename(&source, &renamed).unwrap();

    let workspace = parent.join("owned-job");
    let captions = workspace.join("caption-input");
    let fonts = captions.join("fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    let subtitle = captions.join("captions.srt");
    let font = fonts.join("contained-font");
    std::fs::write(&subtitle, b"fixed subtitle").unwrap();
    std::fs::write(&font, b"fixed font").unwrap();
    let lease = Arc::new(
        PinnedCaptionPaths::capture(
            [workspace, captions, fonts]
                .map(|path| DirectoryStamp::capture_resolved(&path).unwrap()),
            &subtitle,
            &font,
        )
        .unwrap(),
    );
    let expected_subtitle = super::identity(&subtitle, &token).unwrap();
    let expected_font = super::identity(&font, &token).unwrap();
    lease
        .verify_bytes(&expected_subtitle, &expected_font, 32, &token)
        .unwrap();
    let wrong_subtitle = FileIdentity {
        sha256: nw_domain::projects::hash(b"other content!"),
        ..expected_subtitle
    };
    let changed = lease
        .verify_bytes(&wrong_subtitle, &expected_font, 32, &token)
        .unwrap_err();
    assert_eq!(changed.code, "SOURCE_CHANGED");
    let native_input = PinnedMediaSource::capture_resolved(&renamed)
        .unwrap()
        .with_caption(lease.clone())
        .unwrap();
    drop(lease);
    assert!(OpenOptions::new().write(true).open(&subtitle).is_err());
    assert!(OpenOptions::new().write(true).open(&font).is_err());
    native_input.revalidate().unwrap();
    drop(native_input);
    std::fs::rename(&subtitle, subtitle.with_extension("after-settlement")).unwrap();
    std::fs::rename(&font, font.with_extension("after-settlement")).unwrap();
}
