//! Navigate captured projects and reconcile view and page transitions.
use super::*;
use nw_domain::projects::authorization::{
    AvailabilityState, BlockReason, ProjectAuthorization, RequestGate,
};
use widgets::effects::{EFFECT_DRAFT_CLOSED, reconcile_effect_draft};

const RECOVERY_SUMMARY_CHANGED: &str =
    "Captured summary changed while reconciling the unavailable selection";

fn writer_unavailable(summary: &Value) -> Option<bool> {
    let unavailable = match summary["writer_status"].as_str()? {
        "this_owner" | "available" => false,
        "other_owner_read_only" | "writer_lease_unavailable_read_only" => true,
        _ => return None,
    };
    let unsupported = match summary["compatibility"].as_str()? {
        "supported" => false,
        "read_only_unsupported" => true,
        _ => return None,
    };
    (summary["read_only"].as_bool()? == (unavailable || unsupported)).then_some(unavailable)
}

impl Group {
    pub(super) fn refresh_recovery_summary(
        &mut self,
        summary: Value,
        bytes: usize,
    ) -> Result<(), String> {
        if summary == self.summary {
            return Ok(());
        }
        let old_writer = writer_unavailable(&self.summary).ok_or(RECOVERY_SUMMARY_CHANGED)?;
        let new_writer = writer_unavailable(&summary).ok_or(RECOVERY_SUMMARY_CHANGED)?;
        let mut expected =
            ProjectAuthorization::from_observation(self.summary.get("authorization"))
                .ok_or(RECOVERY_SUMMARY_CHANGED)?;
        let observed = ProjectAuthorization::from_observation(summary.get("authorization"))
            .ok_or(RECOVERY_SUMMARY_CHANGED)?;
        for action in &mut expected.actions {
            let checks_writer = action.unchecked_gates.contains(&RequestGate::WriterLease);
            let reason = BlockReason::WriterObservedUnavailable;
            if action.reasons.contains(&reason) != (checks_writer && old_writer) {
                return Err(RECOVERY_SUMMARY_CHANGED.into());
            }
            action.reasons.retain(|existing| *existing != reason);
            if checks_writer && new_writer {
                action.reasons.push(reason);
            }
            action.state = AvailabilityState::for_reasons(&action.reasons);
        }
        if expected != observed {
            return Err(RECOVERY_SUMMARY_CHANGED.into());
        }
        let mut retained = self.summary.clone();
        for field in ["writer_status", "read_only", "authorization"] {
            retained[field] = summary[field].clone();
        }
        if retained != summary {
            return Err(RECOVERY_SUMMARY_CHANGED.into());
        }
        self.bytes = self
            .bytes
            .checked_sub(result_bytes(&self.summary)?)
            .and_then(|size| size.checked_add(bytes))
            .filter(|total| *total <= GROUP_BYTES)
            .ok_or("Captured group exceeds its two MiB cache bound")?;
        self.summary = summary;
        Ok(())
    }
}

impl WizApp {
    pub(crate) fn schedule_projects(&mut self, ctx: &egui::Context) {
        let was_stale = self.projects.stale;
        self.projects.prune_handles();
        if self.projects.active && !was_stale && self.projects.stale && self.request_idle() {
            self.status="Captured project view expired locally. Explicitly Refresh; accepted jobs continue running.".into();
        }
        if self.projects.active && !self.projects.handles.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
    pub(crate) fn leave_projects(&mut self, ctx: &egui::Context) {
        self.project_navigate(Navigation::Cleanup, ctx);
    }
    pub(super) fn project_action(&self, phase: Phase) -> Action {
        Action::Project(ProjectAction {
            generation: self.projects.generation,
            phase,
        })
    }
    pub(crate) fn enter_projects(&mut self, ctx: &egui::Context) {
        if !self.workspace_switch_allowed() {
            return;
        }
        self.projects.active = true;
        self.project_navigate(Navigation::Catalog, ctx);
    }
    pub(super) fn project_navigate(&mut self, target: Navigation, ctx: &egui::Context) {
        if !self.request_idle() {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        self.client.close_browser_playback();
        if matches!(&target, Navigation::Catalog | Navigation::Cleanup) {
            self.stop_live_viewport();
            self.projects.effect_draft = None;
        }
        self.projects.prune_handles();
        let retain_seeds = match (&target, &self.projects.clip_selection) {
            (Navigation::Open(view), Some(selection)) => {
                selection.project == view.project
                    && Some(selection.sequence.as_str()) == view.sequence.as_deref()
                    && Some(selection.revision.as_str()) == view.revision.as_deref()
            }
            _ => false,
        };
        if !retain_seeds {
            self.projects.clip_selection = None;
        }
        if matches!(target, Navigation::Cleanup) && self.projects.terminal_failure {
            self.projects.active = false;
            self.projects.navigation = None;
            self.projects.staging = None;
            self.status = "Cleanup. Project retirement remains unconfirmed until acknowledgement or local tracking expiry.".into();
            return;
        }
        if matches!(target, Navigation::Open(_)) && self.projects.handles.len() >= TRACKED_HANDLES {
            self.error = Some("Four project handles await retirement or expiry. Return to the catalog to retire them before opening another project.".into());
            return;
        }
        if let Err(error) = self.projects.advance() {
            self.error = Some(error);
            return;
        }
        self.projects.bin_query_input = match &target {
            Navigation::Open(view) => view.bin_query.clone().unwrap_or_default(),
            _ => String::new(),
        };
        self.projects.forms.bin_rename.clear();
        self.projects.asset_filter_draft = match &target {
            Navigation::Open(view) => asset_search::Draft::for_view(view),
            _ => asset_search::Draft::default(),
        };
        if matches!(target, Navigation::Catalog | Navigation::Cleanup) {
            self.projects.sequence_form = false;
            self.projects.source_form = false;
            self.projects.timeline_key_scope = false;
        }
        self.projects.stale = self.projects.group.is_some();
        self.projects.terminal_failure = false;
        self.projects.staging = None;
        self.projects.navigation = Some(target);
        self.project_catalog_request(ctx);
    }
    pub(super) fn project_catalog_request(&mut self, ctx: &egui::Context) {
        let replacement = self
            .projects
            .handles
            .first()
            .map(|handle| handle.id.clone());
        self.status = if replacement.is_some() {
            "Retiring the previous captured project view…"
        } else {
            "Loading readable projects…"
        }
        .into();
        self.query(
            "projects.list",
            json!({"limit":64,"replace_snapshot":replacement}),
            self.project_action(Phase::Catalog),
            ctx,
        );
    }
    pub(super) fn project_refresh(&mut self, ctx: &egui::Context) {
        if let Some(group) = self.projects.group.clone() {
            let mut view = self.projects.restored_view(&group);
            view.revision = None;
            self.project_navigate(Navigation::Open(Box::new(view)), ctx);
        } else {
            self.project_navigate(Navigation::Catalog, ctx);
        }
    }
    pub(super) fn project_reselect(&mut self, mut view: View, ctx: &egui::Context) {
        if !self.request_idle() {
            return;
        }
        self.projects.restoration = None;
        if let Some(group) = &self.projects.group {
            view.revision = Some(group.key.revision.clone());
        }
        self.project_navigate(Navigation::Open(Box::new(view)), ctx);
    }
    pub(super) fn project_search_bin(&mut self, query: Option<String>, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        if let Some(query) = query.as_deref()
            && let Err(error) = nw_domain::projects::label(query)
        {
            self.error = Some(error.message);
            return;
        }
        let mut view = self
            .projects
            .group
            .as_ref()
            .expect("Ready group")
            .view
            .clone();
        if view.bin_query != query || view.has_asset_view_options() {
            view.bin_query = query;
            view.clear_asset_view_options();
            self.project_reselect(view, ctx);
        } else if query.is_none() {
            self.projects.bin_query_input.clear();
        }
    }
    pub(super) fn project_ready(&self) -> bool {
        self.projects.active
            && self.request_idle()
            && self.projects.navigation.is_none()
            && self.projects.staging.is_none()
            && !self.projects.stale
            && self.projects.group.is_some()
    }
    #[cfg(test)]
    pub(crate) fn has_project_group(&self) -> bool {
        self.projects.group.is_some()
    }
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn obsolete_program_response(&self, action: Action) -> bool {
        matches!(
            action,
            Action::Project(ProjectAction {
                phase: Phase::ProgramSegment(generation),
                ..
            }) if generation != self.projects.program_generation
        )
    }
    pub(crate) fn stop_project_playback(&mut self) {
        self.projects.program_generation = self.projects.program_generation.wrapping_add(1).max(1);
        #[cfg(any(target_arch = "wasm32", test))]
        if !self.waiting
            && self
                .pending
                .as_ref()
                .is_some_and(|pending| self.obsolete_program_response(pending.action))
        {
            self.pending = None;
            self.error = None;
            self.status = "Program preview request closed.".into();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.projects.native_picture = None;
        }
        #[cfg(target_arch = "wasm32")]
        self.client.close_browser_playback();
    }
    pub(crate) fn project_monitor_asset(&self) -> Option<&Asset> {
        if self.projects.source_form && self.projects.forms.registered {
            self.projects.asset.as_deref()
        } else {
            None
        }
    }
    pub(crate) fn refresh_project_catalog_if_open(&mut self, ctx: &egui::Context) {
        if self.projects.active && self.projects.group.is_none() {
            self.project_navigate(Navigation::Catalog, ctx);
        }
    }
    pub(crate) fn mark_project_command_stale(&mut self, project_id: &str) {
        if self
            .projects
            .group
            .as_ref()
            .is_some_and(|group| group.key.project == project_id)
        {
            self.projects.stale = true;
            self.projects.preview_frame = None;
            self.projects.export_review = None;
            self.projects.armed_source = None;
            self.stop_project_playback();
        }
    }
    pub(super) fn mutate_project(&mut self, command: &str, params: Value, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let reference = ProjectRef {
            id: group.key.project.clone(),
            expected_revision: Some(group.key.revision.clone()),
        };
        let action = self.project_action(Phase::Mutation);
        if self.mutate_with_project(command, params, Some(reference), action, ctx) {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.projects.native_picture = None;
            }
            #[cfg(target_arch = "wasm32")]
            self.client.close_browser_playback();
            self.projects.stale = true;
        }
    }
    pub(super) fn create_project(&mut self, ctx: &egui::Context) {
        if !self.projects.active
            || !self.request_idle()
            || self.projects.navigation.is_some()
            || self.projects.staging.is_some()
        {
            return;
        }
        if let Err(error) = nw_domain::projects::label(&self.projects.forms.project_name) {
            self.error = Some(error.message);
            return;
        }
        self.mutate_with_project(
            "projects.create",
            json!({"name":self.projects.forms.project_name}),
            None,
            self.project_action(Phase::Create),
            ctx,
        );
    }
    pub(crate) fn recover_project_selection(
        &mut self,
        action: ProjectAction,
        request: &Request,
        error: &nw_domain::DomainError,
        ctx: &egui::Context,
    ) -> Result<bool, String> {
        // Only a correlated canonical entity absence can start this one-read recovery.
        // Transport, malformed replies, policy/expiry errors and failed revalidation
        // continue through the normal terminal/unknown-outcome paths.
        if error.code != "OBJECT_NOT_FOUND"
            || action.generation != self.projects.generation
            || !matches!(action.phase, Phase::Sequence | Phase::Track | Phase::Clip)
        {
            return Ok(false);
        }
        let Some(stage) = self.projects.staging.as_mut() else {
            return Ok(false);
        };
        let Some(group) = stage.group.as_mut() else {
            return Ok(false);
        };
        let (command, field, selected) = match action.phase {
            Phase::Sequence => ("sequences.inspect", "sequence_id", &group.view.sequence),
            Phase::Track => ("projects.inspect", "entity_id", &group.view.track),
            Phase::Clip => ("projects.inspect", "entity_id", &group.view.clip),
            _ => return Ok(false),
        };
        let mut params = json!({"projection":"entity",(field):selected,"limit":PAGE,"revision":group.key.revision});
        if action.phase == Phase::Clip {
            params["include_adjacent"] = json!(true);
        }
        if stage.phase != action.phase
            || group.key.generation != action.generation
            || request
                .project
                .as_ref()
                .map(|reference| reference.id.as_str())
                != Some(group.key.project.as_str())
            || request.command.id != command
            || selected.is_none()
            || request.params != params
        {
            return Ok(false);
        }
        let restoration = group.view.clone();
        if action.phase == Phase::Clip
            && let Some(clip) = &restoration.clip
            && let Some(selection) = self.projects.clip_selection.as_mut()
            && selection.matches(group)
        {
            selection.seeds.remove(clip);
        }
        if action.phase == Phase::Sequence {
            group.view.sequence = None;
            group.sequence = None;
            group.tracks = Page::empty();
            group.page_bytes[1] = 0;
        }
        if matches!(action.phase, Phase::Sequence | Phase::Track) {
            group.view.track = None;
            group.track = None;
            let captured_lanes =
                action.phase == Phase::Track && group.view.show_lanes && group.page_bytes[2] != 0;
            if !captured_lanes {
                group.viewport = Page::empty();
                group.viewport.accuracy = "lower_bound".into();
                group.page_bytes[2] = 0;
            }
        }
        group.view.clip = None;
        group.clip = None;
        group.clip_neighbors = None;
        group.clip_name = None;
        group.clip_label = None;
        group.source = None;
        // Cleared payloads leave a conservative byte bound. The follow-up summary
        // can refresh only the writer observation for this captured ticket.
        self.projects.restoration = Some((action.generation, restoration));
        self.project_query(
            Phase::RevalidateSelection,
            "projects.inspect",
            json!({"projection":"summary","limit":PAGE}),
            ctx,
        )?;
        self.status = "Selected entity is unavailable. Rechecking captured project history…".into();
        Ok(true)
    }
    pub(crate) fn project_request_failed(&mut self, action: Action) {
        #[cfg(any(target_arch = "wasm32", test))]
        if matches!(
            action,
            Action::Project(ProjectAction {
                phase: Phase::ProgramSegment(_),
                ..
            })
        ) {
            return;
        }
        if matches!(
            action,
            Action::Project(ProjectAction {
                phase: Phase::PreviewFrame
                    | Phase::FrameExport
                    | Phase::GifExport
                    | Phase::ScopeImage
                    | Phase::ScopeStatistics
                    | Phase::EdlExport
                    | Phase::TrackExport(_)
                    | Phase::PackagePlan
                    | Phase::MixPeak
                    | Phase::SourceMark(_)
                    | Phase::ReverseMatch
                    | Phase::MatchFrame
                    | Phase::MatchFrameAsset
                    | Phase::MatchFramePreview
                    | Phase::SourceTimecode
                    | Phase::SourceAvailability
                    | Phase::ExportReview
                    | Phase::ExportSubmit
                    | Phase::Markers
                    | Phase::MarkerCsv
                    | Phase::MarkerNavigation
                    | Phase::GapNavigation
                    | Phase::WaveProjection
                    | Phase::ThroughEdits
                    | Phase::Captions,
                ..
            })
        ) {
            return;
        }
        if matches!(action, Action::Project(_))
            || (matches!(action, Action::Scope)
                && self
                    .deferred
                    .as_ref()
                    .is_some_and(|intent| matches!(intent.action, Action::Project(_))))
        {
            self.projects.stale = true;
            self.projects.terminal_failure = true;
            self.projects.staging = None;
            self.projects.navigation = None;
            self.status = "Project view is stale. Explicitly Refresh and review before resubmitting; Return to Cleanup remains available. Retirement is unconfirmed.".into();
        }
    }
    pub(super) fn project_query(
        &mut self,
        phase: Phase,
        command: &str,
        mut params: Value,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let stage = self
            .projects
            .staging
            .as_ref()
            .ok_or("No staged project load")?;
        let project = stage.view.project.clone();
        if let Some(group) = &stage.group {
            params["revision"] = json!(group.key.revision);
            let snapshot = group.key.snapshot.clone();
            self.projects.bind(&snapshot, command, &params)?;
        } else if let Some(revision) = &stage.view.revision {
            params["revision"] = json!(revision);
        }
        self.projects
            .staging
            .as_mut()
            .expect("Staging retained")
            .phase = phase;
        self.query_with_project(
            command,
            params,
            Some(ProjectRef {
                id: project,
                expected_revision: None,
            }),
            self.project_action(phase),
            ctx,
        );
        Ok(())
    }
    pub(super) fn publish_project(&mut self) -> Result<(), String> {
        let stage = self
            .projects
            .staging
            .take()
            .ok_or("No staged project load")?;
        let group = stage.group.ok_or("No captured project summary")?;
        if group.key.generation != self.projects.generation {
            return Err("Project workflow changed before publication".into());
        }
        self.projects.prune_handles();
        if !self
            .projects
            .handles
            .iter()
            .any(|handle| handle.id == group.key.snapshot)
        {
            return Err("Captured view expired before publication; explicitly Refresh".into());
        }
        let unavailable = self
            .projects
            .restoration
            .as_ref()
            .is_some_and(|(generation, view)| {
                *generation == group.key.generation
                    && view.project == group.key.project
                    && view.revision.as_deref() == Some(group.key.revision.as_str())
            });
        if !unavailable {
            self.projects.restoration = None;
        }
        if self
            .projects
            .clip_selection
            .as_ref()
            .is_some_and(|selection| !selection.matches(&group))
        {
            self.projects.clip_selection = None;
        }
        let read_only = group.summary["read_only"] == true;
        let draft_closed = reconcile_effect_draft(&mut self.projects.effect_draft, &group);
        self.projects.group = Some(Arc::new(group));
        self.projects.stale = false;
        self.projects.terminal_failure = false;
        self.status = if unavailable && read_only {
            "Selected entity is unavailable in this captured view. The project is read-only. Explicitly Refresh to recheck the selection."
        } else if unavailable {
            "Selected entity is unavailable in this captured view. History is ready; explicit Refresh or history actions can recheck the same selection."
        } else if draft_closed {
            EFFECT_DRAFT_CLOSED
        } else {
            "Captured project view ready. Changes are applied only after the owner's projected result."
        }.into();
        Ok(())
    }
    pub(super) fn project_next_page(&mut self, phase: Phase, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let (command, params) = match phase {
            Phase::NextBin => {
                let (command, mut params) = group.view.bin_page_request();
                params["cursor"] = json!(group.bins.next);
                params["revision"] = json!(group.key.revision);
                (command, params)
            }
            Phase::NextTracks => (
                "sequences.inspect",
                json!({"projection":"track_page","sequence_id":group.view.sequence,"limit":PAGE,"cursor":group.tracks.next,"revision":group.key.revision}),
            ),
            Phase::NextViewport => match group.viewport_params() {
                Ok(mut params) => {
                    params["cursor"] = json!(group.viewport.next);
                    params["revision"] = json!(group.key.revision);
                    ("sequences.inspect", params)
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            },
            _ => return,
        };
        if !params["cursor"].is_string() {
            return;
        }
        let snapshot = group.key.snapshot.clone();
        let project = group.key.project.clone();
        if let Err(error) = self.projects.bind(&snapshot, command, &params) {
            self.error = Some(error);
            return;
        }
        self.query_with_project(
            command,
            params,
            Some(ProjectRef {
                id: project,
                expected_revision: None,
            }),
            self.project_action(phase),
            ctx,
        );
    }
    pub(super) fn receive_project_page(
        &mut self,
        phase: Phase,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        let current = self
            .projects
            .group
            .as_ref()
            .ok_or("No captured group for continuation")?;
        verify(current, request, &result)?;
        let mut group = current.as_ref().clone();
        let part = match phase {
            Phase::NextBin => 0,
            Phase::NextTracks => 1,
            Phase::NextViewport => 2,
            _ => return Err("Unexpected page continuation".into()),
        };
        let bytes = result_bytes(&result)?;
        group.bytes = group
            .bytes
            .checked_sub(group.page_bytes[part])
            .and_then(|size| size.checked_add(bytes))
            .filter(|size| *size <= GROUP_BYTES)
            .ok_or("Continued group exceeds its two MiB cache bound")?;
        group.page_bytes[part] = bytes;
        match phase {
            Phase::NextBin => {
                group.bins =
                    Page::parse(serde_json::from_value(result).map_err(|error| error.to_string())?)?
            }
            Phase::NextTracks => {
                group.tracks =
                    Page::parse(serde_json::from_value(result).map_err(|error| error.to_string())?)?
            }
            Phase::NextViewport => {
                let viewport = Page::parse(
                    serde_json::from_value(result).map_err(|error| error.to_string())?,
                )?;
                if !group.accepts_viewport(&viewport)? {
                    return Err("Continued viewport changed track or exact interval".into());
                }
                group.viewport = viewport;
                if !group
                    .viewport
                    .items
                    .iter()
                    .any(|clip| Some(clip.id.as_str()) == group.view.clip.as_deref())
                {
                    group.view.clip = None;
                    group.clip = None;
                    group.clip_neighbors = None;
                    group.clip_name = None;
                    group.clip_label = None;
                    group.source = None;
                }
            }
            _ => return Err("Unexpected page continuation".into()),
        }
        // Replace the page; never append a cursor history or accumulate a graph.
        self.projects.prune_handles();
        if !self
            .projects
            .handles
            .iter()
            .any(|handle| handle.id == group.key.snapshot)
        {
            return Err("Captured page expired before publication; explicitly Refresh".into());
        }
        if reconcile_effect_draft(&mut self.projects.effect_draft, &group) {
            self.status = EFFECT_DRAFT_CLOSED.into();
        }
        self.projects.group = Some(Arc::new(group));
        Ok(())
    }
}
