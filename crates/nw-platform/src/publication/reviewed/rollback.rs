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
