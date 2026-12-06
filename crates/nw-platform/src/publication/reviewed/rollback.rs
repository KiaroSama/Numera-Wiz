//! Record the exact private predecessor before attempting a proven rollback.
use super::*;

impl RetainedStaging {
    pub(super) fn record_prelink_rollback(
        &self,
        target: &ReviewedTarget<'_>,
        predecessor: &SourceStamp,
        content: &VerifiedStagingContent,
        record: &PrelinkRollbackRecorder<'_>,
    ) -> Result<()> {
        let leaf = OsStr::new(REVIEWED_PREDECESSOR_NAME);
        let output = target.name()?;
        let verify = || -> Result<()> {
            self.revalidate()?;
            content.require(self)?;
            predecessor.require_object(target.object)?;
            if self.object == *target.object || target.parent.child_entry_exists(output)? {
                return Err(changed());
            }
            self.directory
                .open_child_source(leaf)?
                .require_object(target.object)?;
            target.parent.revalidate()
        };
        verify()?;
        flush_move(target.parent, &self.directory)?;
        verify()?;
        record(&self.object)
    }

    pub(super) fn confirm_prelink_rollback(
        &self,
        target: &ReviewedTarget<'_>,
        held: &SourceStamp,
        content: &VerifiedStagingContent,
    ) -> Result<()> {
        let returned = open_target(target.parent, target.output)?.ok_or_else(changed)?;
        let original = crate::files::native_object(held.held_file())?;
        if original != *target.object
            || returned.object_identity()? != original
            || original == self.object
            || self
                .directory
                .child_entry_exists(OsStr::new(REVIEWED_PREDECESSOR_NAME))?
        {
            return Err(changed());
        }
        content.require(self)?;
        self.directory.revalidate()?;
        target.parent.revalidate()?;
        returned.revalidate()
    }
}

/// Finish a journal-proven Linux rollback into an absent output. An interrupted
/// rollback may hold edited bytes under the original reviewed native identity.
#[cfg(target_os = "linux")]
pub fn restore_recorded_reviewed_predecessor(
    parent: &DirectoryStamp,
    output: &Path,
    staging: &DirectoryStamp,
    reviewed: &ReviewedReplacement,
) -> Result<SourceStamp> {
    let target = ReviewedTarget {
        parent,
        output,
        identity: &reviewed.identity,
        object: &reviewed.object,
    };
    let name = target.name()?;
    parent.require_object(&reviewed.parent)?;
    let predecessor = OsStr::new(REVIEWED_PREDECESSOR_NAME);
    validate_staging(parent, staging)?;
    let original = staging.open_child_source(predecessor)?;
    original.require_object(target.object)?;
    if parent.child_entry_exists(name)? {
        return Err(changed());
    }
    original.require_object(target.object)?;
    move_no_replace(staging, predecessor, parent, name)?;
    let restored = parent.open_child_source(name)?;
    let confirm = || -> Result<()> {
        restored.require_object(target.object)?;
        if crate::files::native_object(original.held_file())? != *target.object
            || staging.child_entry_exists(predecessor)?
        {
            return Err(changed());
        }
        Ok(())
    };
    confirm()?;
    flush_move(staging, parent)?;
    confirm()?;
    Ok(restored)
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn exercise_recorded_restore(fixture: super::tests::Fixture) {
    use std::fs;

    let (identity, object) = fixture.review();
    let edited = b"edited bytes after the original review";
    fs::write(&fixture.output, edited).unwrap();
    let reviewed = ReviewedReplacement {
        identity,
        object,
        parent: fixture.parent.object_identity().unwrap(),
    };
    let predecessor = fixture.predecessor();
    fs::rename(&fixture.output, &predecessor).unwrap();
    let restore = || {
        restore_recorded_reviewed_predecessor(
            &fixture.parent,
            &fixture.output,
            &fixture.staging.directory,
            &reviewed,
        )
    };
    fs::write(&fixture.output, b"unrelated collision").unwrap();
    assert!(restore().is_err());
    assert_eq!(fs::read(&fixture.output).unwrap(), b"unrelated collision");
    assert_eq!(fs::read(&predecessor).unwrap(), edited);
    fs::remove_file(&fixture.output).unwrap();

    let original = predecessor.with_file_name("moved-predecessor");
    fs::rename(&predecessor, &original).unwrap();
    fs::write(&predecessor, edited).unwrap();
    assert!(restore().is_err());
    assert!(!fixture.output.exists());
    fs::remove_file(&predecessor).unwrap();
    fs::rename(original, &predecessor).unwrap();

    let restored = restore().unwrap();
    restored.require_object(&reviewed.object).unwrap();
    assert_eq!(fs::read(&fixture.output).unwrap(), edited);
    assert!(!predecessor.exists());
    assert_eq!(fs::read(fixture.staging.path()).unwrap(), super::tests::NEW);
}
