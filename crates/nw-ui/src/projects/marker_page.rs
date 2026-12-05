//! Browse bounded marker pages beside the active project capture.
use super::*;
use nw_domain::projects::authorization::{AvailabilityState, ProjectAuthorization};

impl WizApp {
    pub(super) fn query_project_markers(
        &mut self,
        group: &Group,
        cursor: Option<String>,
        ctx: &egui::Context,
    ) {
        let Some(sequence) = &group.view.sequence else {
            return;
        };
        self.query_with_project(
            "sequences.inspect",
            json!({"sequence_id":sequence,"revision":group.key.revision,"projection":"marker_page",
                "marker_snapshot":true,"limit":32,"cursor":cursor}),
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::Markers),
            ctx,
        );
    }

    pub(super) fn accept_project_markers(
        &mut self,
        request: &Request,
        result: Value,
    ) -> Result<(), String> {
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("No displayed sequence for markers")?;
        let snapshot = if request.params["marker_snapshot"] == true {
            let ticket = identifier(&result, "snapshot_id")?;
            verify_snapshot(group, request, &result, &ticket)?;
            if request.command.id != "sequences.inspect"
                || ticket == group.key.snapshot
                || marker_policy(&group.summary)
                    .is_none_or(|policy| marker_policy(&result).as_ref() != Some(&policy))
            {
                return Err(
                    "Marker snapshot or project access changed. Refresh before loading markers."
                        .into(),
                );
            }
            if let Some(cursor) = request.params["cursor"].as_str()
                && (self.projects.marker_page_snapshot.as_deref() != Some(ticket.as_str())
                    || self
                        .projects
                        .marker_page
                        .as_ref()
                        .and_then(|page| page.next.as_deref())
                        != Some(cursor))
            {
                return Err("Marker continuation differs from the accepted marker page.".into());
            }
            Some(ticket)
        } else {
            verify(group, request, &result)?;
            None
        };
        let page: SnapshotPage<MarkerSummary> =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        if page.projection != "marker_page"
            || group.view.sequence.as_deref() != request.params["sequence_id"].as_str()
            || page.items.len() > 32
        {
            return Err("Marker page does not match the displayed sequence and revision".into());
        }
        let page = Page::parse(page)?;
        if let Some(ticket) = &snapshot {
            self.projects
                .bind(ticket, &request.command.id, &request.params)?;
        }
        self.projects.marker_page = Some(page);
        self.projects.marker_page_snapshot = snapshot;
        Ok(())
    }
}

fn marker_policy(result: &Value) -> Option<String> {
    let authorization = ProjectAuthorization::from_observation(result.get("authorization"))?;
    (authorization.current_read.state == AvailabilityState::RequiresRequestValidation)
        .then_some(authorization.policy_revision)
}
