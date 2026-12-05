//! Export sequence markers from one coherent project read.
use super::*;
use nw_domain::projects::{
    marker_csv::{self as model, Export, Input, MAX_MARKERS},
    views::MarkerSummary,
};

impl Service {
    pub(in crate::runtime) fn export_project_markers(
        &self,
        context: &Context,
        request: &Request,
        input: Input,
    ) -> Result<Export> {
        input.validate()?;
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Marker export requires a project context"))?;
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&read, input.revision)?;
        let sequence = read.entity(&input.sequence_id)?;
        sequence.semantics()?;
        let settings = sequence.payload::<Sequence>("sequence")?.settings;
        let markers = if input.marker_ids.is_empty() {
            let page = read.marker_page(&input.sequence_id, None, MAX_MARKERS, 192 * 1024)?;
            if page.next_key.is_some() {
                return Err(domain::limit(
                    "Select a smaller set of sequence markers to export as CSV",
                ));
            }
            page.items
                .into_iter()
                .map(commands::parse)
                .collect::<Result<Vec<_>>>()?
        } else {
            input
                .marker_ids
                .iter()
                .map(|id| selected_marker(&read, id, &input.sequence_id))
                .collect::<Result<Vec<_>>>()?
        };
        let id = read.header().id.clone();
        drop(read);
        let result = model::export(id, input, &sequence.label, settings.frame_rate, markers)?;
        let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(context)?
            .is_some_and(|policy| !policy.allows_command(model::COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Marker export permission changed",
            ));
        }
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&current, result.selection.revision)?;
        Ok(result)
    }
}

fn selected_marker(
    read: &ProjectReadSnapshot,
    marker_id: &EntityId,
    sequence_id: &EntityId,
) -> Result<MarkerSummary> {
    let entity = read.entity(marker_id)?;
    if entity.owner_id.as_ref() != Some(sequence_id) || entity.kind != "sequence_marker" {
        return Err(DomainError::object_not_found());
    }
    entity.semantics()?;
    let marker: SequenceMarker = entity.payload("sequence_marker")?;
    Ok(MarkerSummary {
        id: entity.id,
        name: entity.label,
        at: marker.at,
        length: marker.length,
        color: marker.color,
        kind: marker.kind,
        comment: marker.comment,
    })
}

fn check_revision(read: &ProjectReadSnapshot, revision: Revision) -> Result<()> {
    if read.header().revision != revision {
        return Err(DomainError::new(
            "STALE_REVISION",
            "The marker export project revision changed",
        ));
    }
    Ok(())
}
