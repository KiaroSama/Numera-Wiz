//! Client staging is either anonymous or tied to an independently verified opened name.
use crate::{
    files::{DirectoryStamp, io_error},
    publication::RetainedStaging,
};
use nw_domain::{DomainError, Result};
use std::{fs::File, path::Path};

enum StageObject {
    #[cfg(target_os = "linux")]
    Anonymous(File),
    Named(Box<RetainedStaging>),
}

pub(super) struct ClientStaging(Option<StageObject>);

impl ClientStaging {
    pub(super) fn for_output(parent: &DirectoryStamp) -> Result<Self> {
        #[cfg(target_os = "linux")]
        if let Some(file) = open_anonymous(parent)? {
            return Ok(Self(Some(StageObject::Anonymous(file))));
        }
        Self::named(parent)
    }

    pub(super) fn for_playback(parent: &DirectoryStamp) -> Result<Self> {
        #[cfg(target_os = "linux")]
        {
            if let Some(file) = open_anonymous(parent)? {
                return Ok(Self(Some(StageObject::Anonymous(file))));
            }
            let fallback = std::env::temp_dir();
            let candidate = crate::storage_paths::resolve_temp_dir(&fallback);
            let temp = crate::storage_paths::StoragePaths::ensure_writable(&candidate)?;
            let alternate = DirectoryStamp::capture_resolved(&temp)?;
            if let Some(file) = open_anonymous(&alternate)? {
                return Ok(Self(Some(StageObject::Anonymous(file))));
            }
            Err(DomainError::new(
                "PUBLICATION_UNAVAILABLE",
                "The Program playback directories do not support anonymous staging",
            ))
        }
        #[cfg(target_os = "macos")]
        crate::security::verify_held_private_directory(parent)?;
        #[cfg(not(target_os = "linux"))]
        Self::named(parent)
    }

    pub(super) fn named(parent: &DirectoryStamp) -> Result<Self> {
        let name = format!(".numera-wiz-client-{}", uuid::Uuid::new_v4());
        let path = parent.path().join(&name);
        parent.revalidate()?;
        #[cfg(unix)]
        let file = File::from(
            rustix::fs::openat(
                parent.held_file(),
                name.as_str(),
                rustix::fs::OFlags::CREATE
                    | rustix::fs::OFlags::EXCL
                    | rustix::fs::OFlags::RDWR
                    | rustix::fs::OFlags::NOFOLLOW
                    | rustix::fs::OFlags::CLOEXEC,
                rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
            )
            .map_err(io_error)?,
        );
        #[cfg(not(unix))]
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(io_error)?;
        let staging = RetainedStaging::from_client_file(file, path, parent)?;
        Ok(Self(Some(StageObject::Named(Box::new(staging)))))
    }

    pub(super) fn writer(&mut self) -> Result<&mut File> {
        match self.0.as_mut().ok_or_else(unavailable)? {
            #[cfg(target_os = "linux")]
            StageObject::Anonymous(file) => Ok(file),
            StageObject::Named(staging) => Ok(staging.client_write_handle()),
        }
    }

    pub(super) fn reader(&self) -> Result<File> {
        match self.0.as_ref().ok_or_else(unavailable)? {
            #[cfg(target_os = "linux")]
            StageObject::Anonymous(file) => crate::publication::read_anonymous_client(file),
            StageObject::Named(staging) => staging.client_read_handle(),
        }
    }

    pub(super) fn publish(&self, parent: &DirectoryStamp, output: &Path) -> Result<()> {
        match self.0.as_ref().ok_or_else(unavailable)? {
            #[cfg(target_os = "linux")]
            StageObject::Anonymous(file) => {
                crate::publication::publish_anonymous_client(file, parent, output)
            }
            StageObject::Named(staging) => staging.publish_no_replace(parent, output),
        }
    }

    pub(super) fn settle(&mut self) -> Result<()> {
        if let Some(StageObject::Named(staging)) = self.0.take() {
            let path = staging.path().to_owned();
            if let Err(error) = (*staging).finish_client_name() {
                tracing::warn!(code = %error.code, staging = %path.display(), "Client staging retained for controlled recovery");
                return Err(error);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn preserved_name(&self) -> Option<&Path> {
        match self.0.as_ref()? {
            #[cfg(target_os = "linux")]
            StageObject::Anonymous(_) => None,
            StageObject::Named(stage) => Some(stage.path()),
        }
    }
}

impl Drop for ClientStaging {
    fn drop(&mut self) {
        let _ = self.settle();
    }
}

fn unavailable() -> DomainError {
    DomainError::new("COPY_STATE_CONFLICT", "Client staging is unavailable")
}

#[cfg(target_os = "linux")]
fn open_anonymous(parent: &DirectoryStamp) -> Result<Option<File>> {
    use rustix::{
        fs::{self, Mode, OFlags},
        io::Errno,
    };

    parent.revalidate()?;
    match fs::openat(
        parent.held_file(),
        ".",
        OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    ) {
        Ok(file) => Ok(Some(File::from(file))),
        // Unsupported filesystems report OPNOTSUPP. Older kernels reject the
        // anonymous form as a directory open or do not recognize the flag.
        Err(Errno::OPNOTSUPP | Errno::INVAL | Errno::ISDIR | Errno::NOSYS) => {
            parent.revalidate()?;
            Ok(None)
        }
        Err(error) => Err(io_error(error)),
    }
}
