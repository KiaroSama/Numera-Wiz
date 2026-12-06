//! Read the project note under the same finite revision contract as other project details.
use super::*;

impl Service {
    pub(in crate::runtime) fn project_note(
        &self,
        context: &Context,
        request: &Request,
        input: notes::GetInput,
    ) -> Result<notes::Note> {
        let reference = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Project context required"))?;
        let read = self.read_project(context, &reference.id, ObjectAction::Read)?;
        if read.header().revision != input.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project note revision changed",
            ));
        }
        let root = read.entity(&read.header().root_bin_id)?;
        let fields: notes::RootField = root.payload("bin")?;
        notes::validate(&fields.project_note)?;
        Ok(notes::Note {
            project_id: read.header().id.clone(),
            revision: input.revision,
            body: fields.project_note,
        })
    }
}
