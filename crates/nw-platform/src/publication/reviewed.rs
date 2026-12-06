//! Guarded replacement of an exact reviewed target after the publication journal fence.
#[cfg(windows)]
mod predecessor;
mod rollback;
use super::{RetainedStaging, VerifiedStagingContent, filename, publication_error};
use crate::files::{DirectoryStamp, SourceStamp, validate_output_name};
use nw_domain::{
    DomainError, Result,
    file_times::{FileTimeOutcome, FileTimePlan},
    plans::ReviewedReplacement,
    records::{FileIdentity, NativeObjectIdentity},
};
#[cfg(target_os = "linux")]
pub use rollback::restore_recorded_reviewed_predecessor;
use std::{ffi::OsStr, path::Path};
use tokio_util::sync::CancellationToken;

pub const REVIEWED_PREDECESSOR_NAME: &str = "reviewed-predecessor";
const MAX_REVIEWED_BYTES: u64 = 256 * 1024 * 1024 * 1024;

fn changed() -> DomainError {
    DomainError::new(
        "TARGET_CHANGED",
        "The replacement target no longer matches its reviewed object and bytes",
    )
}

fn unavailable(message: &str) -> DomainError {
    DomainError::new("PUBLICATION_UNAVAILABLE", message)
}

fn recovery_required(error: &DomainError) -> DomainError {
    DomainError::new(
        "REPLACEMENT_RECOVERY_REQUIRED",
        format!(
            "Reviewed replacement needs recovery from its journal and private predecessor ({})",
            error.code,
        ),
    )
}

fn output_name<'a>(parent: &DirectoryStamp, output: &'a Path) -> Result<&'a OsStr> {
    if output.parent() != Some(parent.path()) {
        return Err(changed());
    }
    let name = filename(output)?;
    validate_output_name(name)?;
    Ok(name)
}

fn open_target(parent: &DirectoryStamp, output: &Path) -> Result<Option<SourceStamp>> {
    let name = output_name(parent, output)?;
    if parent.child_entry_exists(name)? {
        parent.open_child_source(name).map(Some)
    } else {
        Ok(None)
    }
}

/// Read an ordinary current target. None means the held directory proved the child absent.
pub fn inspect_replacement_target(
    parent: &DirectoryStamp,
    output: &Path,
    cancel: &CancellationToken,
) -> Result<Option<(FileIdentity, NativeObjectIdentity)>> {
    let Some(source) = open_target(parent, output)? else {
        return Ok(None);
    };
    qualify_directory(parent)?;
    let identity = source.identity_with_limit(cancel, MAX_REVIEWED_BYTES)?;
    let object = source.object_identity()?;
    parent.revalidate()?;
    Ok(Some((identity, object)))
}

/// Cheap admission check only. The publication fence still requires complete byte verification.
pub fn revalidate_replacement_object(
    parent: &DirectoryStamp,
    output: &Path,
    expected: &NativeObjectIdentity,
) -> Result<()> {
    let source = open_target(parent, output)?.ok_or_else(changed)?;
    if &source.object_identity()? != expected {
        return Err(changed());
    }
    parent.revalidate()
}

pub fn revalidate_replacement_target(
    parent: &DirectoryStamp,
    output: &Path,
    identity: &FileIdentity,
    object: &NativeObjectIdentity,
    cancel: &CancellationToken,
) -> Result<()> {
    ReviewedTarget {
        parent,
        output,
        identity,
        object,
    }
    .open_verified(cancel)
    .map(drop)
}

struct ReviewedTarget<'a> {
    parent: &'a DirectoryStamp,
    output: &'a Path,
    identity: &'a FileIdentity,
    object: &'a NativeObjectIdentity,
}

impl ReviewedTarget<'_> {
    fn name(&self) -> Result<&OsStr> {
        if Path::new(&self.identity.path) != self.output {
            return Err(changed());
        }
        output_name(self.parent, self.output)
    }

    fn open_verified(&self, cancel: &CancellationToken) -> Result<SourceStamp> {
        self.name()?;
        let source = open_target(self.parent, self.output)?.ok_or_else(changed)?;
        self.require_bytes(&source, cancel)?;
        self.parent.revalidate()?;
        Ok(source)
    }

    fn require_bytes(&self, source: &SourceStamp, cancel: &CancellationToken) -> Result<()> {
        let bytes = nw_domain::artifacts::decimal(&self.identity.bytes).map_err(|_| changed())?;
        if source.object_identity()? != *self.object || source.byte_len()? != bytes {
            return Err(changed());
        }
        let actual = source.identity_with_limit(cancel, bytes)?;
        if actual.bytes != self.identity.bytes || actual.sha256 != self.identity.sha256 {
            return Err(changed());
        }
        Ok(())
    }

    fn verify_predecessor(
        &self,
        staging: &DirectoryStamp,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let predecessor = staging.open_child_source(OsStr::new(REVIEWED_PREDECESSOR_NAME))?;
        self.require_bytes(&predecessor, cancel)?;
        staging.revalidate()
    }
}

pub type PrelinkRollbackRecorder<'a> = dyn Fn(&NativeObjectIdentity) -> Result<()> + 'a;

pub struct ReviewedReplacementOptions<'a> {
    pub file_times: Option<(&'a SourceStamp, &'a FileTimePlan)>,
    pub record_prelink_rollback: Option<&'a PrelinkRollbackRecorder<'a>>,
}

impl RetainedStaging {
    /// Displace only a reviewed file after the caller commits the publication journal fence.
    /// The original bytes remain in the journal-owned staging directory on success.
    pub fn publish_reviewed_replacement(
        &self,
        parent: &DirectoryStamp,
        output: &Path,
        identity: &FileIdentity,
        object: &NativeObjectIdentity,
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.publish_reviewed_with(
            ReviewedTarget {
                parent,
                output,
                identity,
                object,
            },
            cancel,
            || Ok(()),
            || Ok(()),
        )
    }

    pub fn publish_verified_replacement(
        &self,
        parent: &DirectoryStamp,
        output: &Path,
        target: &ReviewedReplacement,
        content: &VerifiedStagingContent,
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.publish_verified_replacement_with_metadata(
            parent, output, target, content, cancel, None,
        )
        .map(drop)
    }

    pub fn publish_verified_replacement_with_metadata(
        &self,
        parent: &DirectoryStamp,
        output: &Path,
        target: &ReviewedReplacement,
        content: &VerifiedStagingContent,
        cancel: &CancellationToken,
        metadata: Option<(&SourceStamp, &FileTimePlan)>,
    ) -> Result<Option<FileTimeOutcome>> {
        self.publish_verified_replacement_with_options(
            parent,
            output,
            target,
            content,
            cancel,
            ReviewedReplacementOptions {
                file_times: metadata,
                record_prelink_rollback: None,
            },
        )
    }

    pub fn publish_verified_replacement_with_options(
        &self,
        parent: &DirectoryStamp,
        output: &Path,
        target: &ReviewedReplacement,
        content: &VerifiedStagingContent,
        cancel: &CancellationToken,
        options: ReviewedReplacementOptions<'_>,
    ) -> Result<Option<FileTimeOutcome>> {
        let mut outcome = None;
        self.publish_reviewed_with_rollback_proof(
            ReviewedTarget {
                parent,
                output,
                identity: &target.identity,
                object: &target.object,
            },
            cancel,
            Some(content),
            options.record_prelink_rollback,
            || content.require(self),
            || {
                outcome = content.prepare_final_link(self, cancel, options.file_times)?;
                Ok(())
            },
        )?;
        Ok(outcome)
    }

    fn publish_reviewed_with(
        &self,
        target: ReviewedTarget<'_>,
        cancel: &CancellationToken,
        before_displacement: impl FnOnce() -> Result<()>,
        before_publication: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.publish_reviewed_with_rollback_proof(
            target,
            cancel,
            None,
            None,
            before_displacement,
            before_publication,
        )
    }

    fn publish_reviewed_with_rollback_proof(
        &self,
        target: ReviewedTarget<'_>,
        cancel: &CancellationToken,
        content: Option<&VerifiedStagingContent>,
        recorder: Option<&PrelinkRollbackRecorder<'_>>,
        before_displacement: impl FnOnce() -> Result<()>,
        before_publication: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.revalidate()?;
        validate_staging(target.parent, &self.directory)?;
        let name = target.name()?;
        let predecessor = OsStr::new(REVIEWED_PREDECESSOR_NAME);
        if self.directory.child_entry_exists(predecessor)? {
            return Err(recovery_required(&unavailable(
                "Private predecessor name is already occupied",
            )));
        }
        let _reviewed = target.open_verified(cancel)?;
        before_displacement()?;
        #[cfg(windows)]
        let _predecessor_writer_guard = target.pin_predecessor_writes(cancel)?;
        if let Err(error) = move_no_replace(target.parent, name, &self.directory, predecessor) {
            return if matches!(self.directory.child_entry_exists(predecessor), Ok(false)) {
                Err(error)
            } else {
                Err(recovery_required(&error))
            };
        }

        let checked = flush_move(target.parent, &self.directory)
            .and_then(|()| target.verify_predecessor(&self.directory, cancel));
        let returned = if cfg!(target_os = "linux") && checked.is_err() {
            content
                .filter(|content| content.has_proof())
                .and_then(|content| {
                    let held = self.directory.open_child_source(predecessor).ok()?;
                    (held.object_identity().ok()? == *target.object).then_some((held, content))
                })
        } else {
            None
        };
        let publication = checked.and_then(|()| {
            self.publish_no_replace_with(target.parent, target.output, || {
                before_publication()?;
                #[cfg(windows)]
                self.directory
                    .open_child_source(predecessor)?
                    .require_object(target.object)?;
                Ok(())
            })
        });
        if let Err(error) = publication {
            if let Some((held, content)) = returned.as_ref()
                && let Some(record) = recorder
            {
                self.record_prelink_rollback(&target, held, content, record)
                    .map_err(|failure| recovery_required(&failure))?;
            }
            // Even a substituted entry belongs to the original namespace. Return it
            // only into absence, without following it or dropping any retained bytes.
            move_no_replace(&self.directory, predecessor, target.parent, name)
                .and_then(|()| flush_move(&self.directory, target.parent))
                .map_err(|restore_error| recovery_required(&restore_error))?;
            if let Some((held, content)) = returned
                && self
                    .confirm_prelink_rollback(&target, &held, content)
                    .is_ok()
            {
                return Err(DomainError::new(
                    "REVIEWED_REPLACEMENT_ROLLED_BACK",
                    "The reviewed native object was returned before any final publication",
                ));
            }
            return Err(error);
        }
        Ok(())
    }
}

/// Recover a failed publication into an empty original name. Returns false when
/// the private leaf is absent and the exact original is already durable in place.
pub fn restore_reviewed_predecessor(
    parent: &DirectoryStamp,
    output: &Path,
    staging: &DirectoryStamp,
    identity: &FileIdentity,
    object: &NativeObjectIdentity,
    cancel: &CancellationToken,
) -> Result<bool> {
    let target = ReviewedTarget {
        parent,
        output,
        identity,
        object,
    };
    let name = target.name()?;
    let predecessor = OsStr::new(REVIEWED_PREDECESSOR_NAME);
    validate_staging(parent, staging)?;

    if !staging.child_entry_exists(predecessor)? {
        target
            .open_verified(cancel)
            .and_then(|original| {
                // A prior restore may have moved the file before its directory flush failed.
                flush_move(staging, parent)?;
                original.revalidate()
            })
            .map_err(|error| recovery_required(&error))?;
        return Ok(false);
    }
    target
        .verify_predecessor(staging, cancel)
        .and_then(|()| move_no_replace(staging, predecessor, parent, name))
        .and_then(|()| flush_move(staging, parent))
        .and_then(|()| target.open_verified(cancel).map(drop))
        .map_err(|error| recovery_required(&error))?;
    Ok(true)
}

/// Recheck the retained namespaces during reviewed replacement recovery.
/// The Windows move's write-through flag applies to the predecessor move.
pub fn confirm_reviewed_replacement_durability(
    parent: &DirectoryStamp,
    staging: &DirectoryStamp,
) -> Result<()> {
    validate_staging(parent, staging)?;
    flush_move(staging, parent)
}

fn validate_staging(parent: &DirectoryStamp, staging: &DirectoryStamp) -> Result<()> {
    if staging.path().parent() != Some(parent.path()) {
        return Err(unavailable(
            "Reviewed replacement requires a private directory under the held output parent",
        ));
    }
    let public_object = parent.object_identity()?;
    let private_object = staging.object_identity()?;
    if private_object.kind != public_object.kind || private_object.volume != public_object.volume {
        return Err(unavailable(
            "Reviewed replacement requires one held local filesystem",
        ));
    }
    let child = parent.child_directory(filename(staging.path())?)?;
    staging.require_object(&child.object_identity()?)?;
    crate::security::verify_held_private_directory(staging)?;
    qualify_directory(parent)?;
    qualify_directory(staging)
}

#[cfg(any(target_os = "linux", windows))]
fn qualify_directory(directory: &DirectoryStamp) -> Result<()> {
    crate::generation_restoration::qualify_filesystem(directory.held_file())
        .map(drop)
        .map_err(|_| unavailable("Reviewed replacement requires held local ext4 or NTFS storage"))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn qualify_directory(_directory: &DirectoryStamp) -> Result<()> {
    Err(unavailable(
        "No reviewed replacement contract on this platform",
    ))
}

fn move_no_replace(
    from: &DirectoryStamp,
    source: &OsStr,
    to: &DirectoryStamp,
    destination: &OsStr,
) -> Result<()> {
    from.revalidate()?;
    to.revalidate()?;
    native_move(from, source, to, destination)
        .map_err(|error| publication_error(error, to, destination))
}

#[cfg(target_os = "linux")]
fn native_move(
    from: &DirectoryStamp,
    source: &OsStr,
    to: &DirectoryStamp,
    destination: &OsStr,
) -> std::io::Result<()> {
    rustix::fs::renameat_with(
        from.held_file(),
        source,
        to.held_file(),
        destination,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(std::io::Error::from)
}

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "One synchronous no-copy, no-replace move with two owned nul-terminated UTF-16 paths and live held directories"
)]
fn native_move(
    from: &DirectoryStamp,
    source: &OsStr,
    to: &DirectoryStamp,
    destination: &OsStr,
) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};

    let from: Vec<u16> = from
        .path()
        .join(source)
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let to: Vec<u16> = to
        .path()
        .join(destination)
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: both buffers were formed from validated native paths, have one
    // trailing nul and live through this synchronous no-copy, no-replace call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn native_move(
    _from: &DirectoryStamp,
    _source: &OsStr,
    _to: &DirectoryStamp,
    _destination: &OsStr,
) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

fn flush_move(from: &DirectoryStamp, to: &DirectoryStamp) -> Result<()> {
    #[cfg(unix)]
    {
        to.held_file().sync_all().map_err(crate::files::io_error)?;
        from.held_file()
            .sync_all()
            .map_err(crate::files::io_error)?;
    }
    from.revalidate()?;
    to.revalidate()
}

#[cfg(all(test, any(target_os = "linux", windows)))]
pub(super) mod tests {
    use super::*;
    use crate::{files, security};
    use std::{fs, io::Write, path::PathBuf};

    pub(super) const OLD: &[u8] = b"exact reviewed predecessor";
    pub(super) const NEW: &[u8] = b"verified replacement payload";

    pub(super) struct Fixture {
        pub(super) parent: DirectoryStamp,
        pub(super) staging: RetainedStaging,
        pub(super) output: PathBuf,
        pub(super) cancel: CancellationToken,
        _directory: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let temporary = tempfile::tempdir().unwrap();
            let root = fs::canonicalize(temporary.path()).unwrap();
            let stage = security::private_directory(&root.join(".numera-job-fixture")).unwrap();
            let mut file = tempfile::NamedTempFile::new_in(stage).unwrap();
            file.write_all(NEW).unwrap();
            file.as_file().sync_all().unwrap();
            let staging = RetainedStaging::new(file).unwrap();
            let parent = DirectoryStamp::capture_resolved(&root).unwrap();
            Self {
                parent,
                staging,
                output: root.join("reviewed-résumé.mkv"),
                cancel: CancellationToken::new(),
                _directory: temporary,
            }
        }

        pub(super) fn review(&self) -> (FileIdentity, NativeObjectIdentity) {
            fs::write(&self.output, OLD).unwrap();
            inspect_replacement_target(&self.parent, &self.output, &self.cancel)
                .unwrap()
                .unwrap()
        }

        pub(super) fn target<'a>(
            &'a self,
            identity: &'a FileIdentity,
            object: &'a NativeObjectIdentity,
        ) -> ReviewedTarget<'a> {
            ReviewedTarget {
                parent: &self.parent,
                output: &self.output,
                identity,
                object,
            }
        }

        pub(super) fn predecessor(&self) -> PathBuf {
            self.staging
                .directory
                .path()
                .join(REVIEWED_PREDECESSOR_NAME)
        }

        fn restore(&self, identity: &FileIdentity, object: &NativeObjectIdentity) -> Result<bool> {
            restore_reviewed_predecessor(
                &self.parent,
                &self.output,
                &self.staging.directory,
                identity,
                object,
                &self.cancel,
            )
        }
    }

    pub(in crate::publication) fn exercise_reviewed_replacement() {
        let fixture = Fixture::new();
        assert_eq!(
            files::output_candidate(&fixture.output).unwrap(),
            fixture.output
        );
        assert!(
            inspect_replacement_target(&fixture.parent, &fixture.output, &fixture.cancel)
                .unwrap()
                .is_none()
        );
        fs::create_dir(&fixture.output).unwrap();
        assert!(
            inspect_replacement_target(&fixture.parent, &fixture.output, &fixture.cancel).is_err()
        );
        fs::remove_dir(&fixture.output).unwrap();
        #[cfg(target_os = "linux")]
        {
            std::os::unix::fs::symlink(fixture.staging.path(), &fixture.output).unwrap();
            assert!(
                inspect_replacement_target(&fixture.parent, &fixture.output, &fixture.cancel)
                    .is_err()
            );
            assert!(fixture.output.is_symlink());
            fs::remove_file(&fixture.output).unwrap();
        }
        let (identity, object) = fixture.review();
        assert_eq!(
            files::output_candidate(&fixture.output).unwrap(),
            fixture.output
        );
        assert_eq!(
            files::output_path(&fixture.output).unwrap_err().code,
            "OUTPUT_COLLISION"
        );
        revalidate_replacement_object(&fixture.parent, &fixture.output, &object).unwrap();
        revalidate_replacement_target(
            &fixture.parent,
            &fixture.output,
            &identity,
            &object,
            &fixture.cancel,
        )
        .unwrap();
        fixture
            .staging
            .publish_reviewed_replacement(
                &fixture.parent,
                &fixture.output,
                &identity,
                &object,
                &fixture.cancel,
            )
            .unwrap();
        confirm_reviewed_replacement_durability(&fixture.parent, &fixture.staging.directory)
            .unwrap();
        assert!(confirm_reviewed_replacement_durability(&fixture.parent, &fixture.parent).is_err());
        assert_eq!(fs::read(&fixture.output).unwrap(), NEW);
        assert!(files::same_object(&fixture.output, fixture.staging.path()).unwrap());
        assert_eq!(fs::read(fixture.predecessor()).unwrap(), OLD);
        assert_eq!(
            files::source_object(&fixture.predecessor()).unwrap(),
            object
        );
        assert_eq!(
            fixture.restore(&identity, &object).unwrap_err().code,
            "REPLACEMENT_RECOVERY_REQUIRED"
        );

        substitution_after_check();
        mutation_after_check();
        #[cfg(target_os = "linux")]
        {
            proved_prelink_rollback_after_mutation();
            rollback::exercise_recorded_restore(Fixture::new());
        }
        #[cfg(windows)]
        predecessor::exercise_write_exclusion(Fixture::new());
        collision_and_restart();
    }

    fn substitution_after_check() {
        let fixture = Fixture::new();
        let (identity, object) = fixture.review();
        let other = fixture.parent.path().join("saved-reviewed.mkv");
        let result = fixture.staging.publish_reviewed_with(
            fixture.target(&identity, &object),
            &fixture.cancel,
            || {
                fs::rename(&fixture.output, &other).map_err(files::io_error)?;
                fs::write(&fixture.output, OLD).map_err(files::io_error)
            },
            || Ok(()),
        );
        assert_eq!(result.unwrap_err().code, "TARGET_CHANGED");
        assert_eq!(fs::read(&fixture.output).unwrap(), OLD);
        assert_ne!(files::source_object(&fixture.output).unwrap(), object);
        assert_eq!(files::source_object(&other).unwrap(), object);
        assert!(!fixture.predecessor().exists());
    }

    fn mutation_after_check() {
        let fixture = Fixture::new();
        let (identity, object) = fixture.review();
        let mut changed_bytes = OLD.to_vec();
        changed_bytes[0] ^= 1;
        let result = fixture.staging.publish_reviewed_with(
            fixture.target(&identity, &object),
            &fixture.cancel,
            || fs::write(&fixture.output, &changed_bytes).map_err(files::io_error),
            || Ok(()),
        );
        assert_eq!(result.unwrap_err().code, "TARGET_CHANGED");
        assert_eq!(fs::read(&fixture.output).unwrap(), changed_bytes);
        assert_eq!(files::source_object(&fixture.output).unwrap(), object);
        assert!(!fixture.predecessor().exists());
    }

    #[cfg(target_os = "linux")]
    fn proved_prelink_rollback_after_mutation() {
        let fixture = Fixture::new();
        let (identity, object) = fixture.review();
        let staged = files::identity(fixture.staging.path(), &fixture.cancel).unwrap();
        let proof = fixture
            .staging
            .create_proof(OsStr::new("rollback-proof"))
            .unwrap();
        let content = fixture
            .staging
            .verify_content(&staged, Some(proof), &fixture.cancel)
            .unwrap();
        let changed = b"edited original bytes";
        let recorded = std::cell::Cell::new(false);
        let record = |payload: &NativeObjectIdentity| {
            assert!(!fixture.output.exists());
            assert_eq!(
                files::source_object(&fixture.predecessor()).unwrap(),
                object
            );
            assert_eq!(payload, &fixture.staging.object);
            recorded.set(true);
            Ok(())
        };
        let result = fixture.staging.publish_reviewed_with_rollback_proof(
            fixture.target(&identity, &object),
            &fixture.cancel,
            Some(&content),
            Some(&record),
            || fs::write(&fixture.output, changed).map_err(files::io_error),
            || panic!("A predecessor failure must precede the final link"),
        );
        assert_eq!(result.unwrap_err().code, "REVIEWED_REPLACEMENT_ROLLED_BACK");
        assert!(recorded.get());
        assert_eq!(files::source_object(&fixture.output).unwrap(), object);
        assert_eq!(fs::read(&fixture.output).unwrap(), changed);
        assert!(!fixture.predecessor().exists());
        assert_eq!(fs::read(fixture.staging.path()).unwrap(), NEW);
    }

    fn collision_and_restart() {
        let fixture = Fixture::new();
        let (identity, object) = fixture.review();
        let foreign = b"unrelated bytes after displacement";
        let result = fixture.staging.publish_reviewed_with(
            fixture.target(&identity, &object),
            &fixture.cancel,
            || Ok(()),
            || fs::write(&fixture.output, foreign).map_err(files::io_error),
        );
        assert_eq!(result.unwrap_err().code, "REPLACEMENT_RECOVERY_REQUIRED");
        assert_eq!(fs::read(&fixture.output).unwrap(), foreign);
        assert_eq!(fs::read(fixture.predecessor()).unwrap(), OLD);
        assert_eq!(
            fixture.restore(&identity, &object).unwrap_err().code,
            "REPLACEMENT_RECOVERY_REQUIRED"
        );
        assert_eq!(fs::read(&fixture.output).unwrap(), foreign);
        assert_eq!(fs::read(fixture.predecessor()).unwrap(), OLD);

        fs::remove_file(&fixture.output).unwrap();
        assert!(fixture.restore(&identity, &object).unwrap());
        assert_eq!(fs::read(&fixture.output).unwrap(), OLD);
        assert_eq!(files::source_object(&fixture.output).unwrap(), object);
        assert!(!fixture.predecessor().exists());
        assert!(!fixture.restore(&identity, &object).unwrap());

        // Simulate an interrupted journal whose private leaf holds an unexpected object.
        fs::remove_file(&fixture.output).unwrap();
        fs::write(fixture.predecessor(), foreign).unwrap();
        assert_eq!(
            fixture.restore(&identity, &object).unwrap_err().code,
            "REPLACEMENT_RECOVERY_REQUIRED"
        );
        assert!(!fixture.output.exists());
        assert_eq!(fs::read(fixture.predecessor()).unwrap(), foreign);
    }
}
