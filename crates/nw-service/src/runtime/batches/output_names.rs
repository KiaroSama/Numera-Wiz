//! Prevent one batch from accepting two names for the same output entry.
use nw_domain::{DomainError, Result, records::Plan};
use nw_platform::files::DirectoryStamp;
#[cfg(not(windows))]
use std::collections::BTreeSet;
#[cfg(windows)]
use std::{ffi::OsString, path::Path};

#[derive(Default)]
pub(super) struct BatchOutputNames {
    #[cfg(not(windows))]
    paths: BTreeSet<String>,
    #[cfg(windows)]
    names: Vec<(nw_domain::records::NativeObjectIdentity, OsString)>,
}

impl BatchOutputNames {
    #[cfg(not(windows))]
    pub(super) fn admit(&mut self, plan: &Plan, _parent: Option<&DirectoryStamp>) -> Result<()> {
        if !self.paths.insert(plan.output.clone()) {
            return Err(collision());
        }
        Ok(())
    }

    #[cfg(windows)]
    pub(super) fn admit(&mut self, plan: &Plan, parent: Option<&DirectoryStamp>) -> Result<()> {
        let opened;
        let parent = match parent {
            Some(parent) => parent,
            None => {
                opened = nw_engine::output_parent_stamp(plan)?;
                &opened
            }
        };
        let identity = parent.object_identity()?;
        let name = Path::new(&plan.output)
            .file_name()
            .ok_or_else(|| DomainError::new("PATH_DENIED", "Batch output requires a file name"))?;
        let earlier = self
            .names
            .iter()
            .filter_map(|(parent, name)| (parent == &identity).then_some(name.as_os_str()));
        if parent.contains_output_alias(name, earlier)? {
            return Err(collision());
        }
        self.names.push((identity, name.to_owned()));
        Ok(())
    }
}

fn collision() -> DomainError {
    DomainError::new(
        "OUTPUT_COLLISION",
        "Two reviewed candidates select the same canonical output",
    )
}
