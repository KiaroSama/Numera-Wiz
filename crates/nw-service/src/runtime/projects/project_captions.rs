//! Export the saved sequence captions under the committed project read authority.
use super::*;

impl Service {
    pub(in crate::runtime) fn project_captions(
        &self,
        context: &Context,
        request: &Request,
        input: captions::ExportInput,
    ) -> Result<captions::Sidecar> {
        let reference = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Caption export requires a project context"))?;
        let read = self.read_project(context, &reference.id, ObjectAction::Read)?;
        if read.header().revision != input.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Caption sequence revision changed",
            ));
        }
        let sequence = read.entity(&input.sequence_id)?;
        let fields: captions::SequenceField = sequence.payload("sequence")?;
        let project = read.header().id.clone();
        if request.command.id == captions::EXPORT_VTT {
            captions::Sidecar::from_vtt_track(project, input, &fields.track)
        } else {
            captions::Sidecar::from_track(project, input, &fields.track)
        }
    }
}
