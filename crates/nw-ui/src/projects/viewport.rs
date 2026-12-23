//! Follow a named owner viewport while painting the existing bounded timeline projection.
use super::*;
use nw_domain::{
    commands,
    projects::EntityId,
    viewport::{self, Ack, Attachment, HeightDirection, State, TrackHeights},
};
use std::sync::Mutex;

const POLL_INTERVAL: Duration = Duration::from_secs(1);
const REPLY_LIMIT: Duration = Duration::from_secs(6);

type Inbox = Arc<Mutex<Option<Result<crate::Response, String>>>>;

struct Pending {
    request: Request,
    inbox: Inbox,
    started: Instant,
}

struct Controller {
    id: EntityId,
    next: Revision,
}

#[derive(Default)]
pub(super) struct LiveViewport {
    state: Option<State>,
    controller: Option<Controller>,
    pending: Option<Pending>,
    retry: Option<Request>,
    next_poll: Option<Instant>,
    message: Option<String>,
    follow_id: String,
}

impl LiveViewport {
    fn stop(&mut self) {
        *self = Self::default();
    }

    fn reset_for_detach(&mut self) -> Option<viewport::Detach> {
        let previous = std::mem::take(self);
        let state = previous.state?;
        let controller = previous.controller?;
        Some(viewport::Detach {
            session_id: state.session_id,
            session_generation: state.session_generation,
            sequence_id: state.sequence_id,
            control_stream_id: controller.id,
        })
    }

    fn valid_capture(group: &Group, state: &State) -> bool {
        state.project_id.as_str() == group.key.project
            && Some(state.sequence_id.as_str()) == group.view.sequence.as_deref()
            && state.project_revision.to_string() == group.key.revision
    }

    fn heights(&self) -> TrackHeights {
        self.state
            .as_ref()
            .map_or_else(TrackHeights::default, |state| state.track_heights)
    }

    pub(super) fn lane_height(&self, group: &Group, kind: TrackKind) -> f32 {
        let height = self
            .state
            .as_ref()
            .filter(|state| Self::valid_capture(group, state))
            .map_or(viewport::DEFAULT_TRACK_HEIGHT, |state| {
                state.track_heights.for_kind(kind)
            });
        f32::from(height)
    }

    fn set_state(&mut self, group: &Group, state: State) -> Result<(), String> {
        if !Self::valid_capture(group, &state)
            || viewport::scale(state.range, state.viewport_width).ok() != Some(state.time_scale)
            || state.session_generation.0 == 0
            || state.track_heights.validate().is_err()
        {
            return Err("Owner viewport does not match the captured timeline.".into());
        }
        if let Some(previous) = &self.state {
            if previous.session_id != state.session_id
                || previous.session_generation != state.session_generation
            {
                return Err("Owner changed the live viewport identity.".into());
            }
            // A retried page can acknowledge an earlier action after another
            // controller moved the same session. Wait for a current read.
            if state.session_revision < previous.session_revision {
                self.next_poll = Some(Instant::now());
                return Ok(());
            }
        }
        self.state = Some(state);
        Ok(())
    }

    fn accept(
        &mut self,
        group: &Group,
        request: &Request,
        response: crate::Response,
    ) -> Result<(), String> {
        if response.request_id != request.request_id || response.receipt_id.is_some() {
            return Err("Owner returned an unrelated viewport acknowledgement.".into());
        }
        if !response.ok {
            let reason = response.error.map_or_else(
                || "Viewport command was rejected.".into(),
                |error| error.message,
            );
            return Err(reason);
        }
        let result = response
            .result
            .ok_or("Viewport acknowledgement is missing state.")?;
        let invalid = |error: nw_domain::DomainError| error.message;
        match request.command.id.as_str() {
            viewport::OPEN => {
                let state: State = commands::parse(result).map_err(invalid)?;
                let input: viewport::Open =
                    commands::parse(request.params.clone()).map_err(invalid)?;
                if state.range != input.range
                    || state.viewport_width != input.viewport_width
                    || state.session_revision != Revision(0)
                    || state.track_heights != TrackHeights::default()
                {
                    return Err("Owner changed the requested initial viewport.".into());
                }
                self.set_state(group, state)?;
            }
            viewport::INSPECT | viewport::ATTACH => {
                let target: viewport::Target =
                    commands::parse(request.params.clone()).map_err(invalid)?;
                let (state, controller) = if request.command.id == viewport::INSPECT {
                    (commands::parse(result).map_err(invalid)?, None)
                } else {
                    let attached: Attachment = commands::parse(result).map_err(invalid)?;
                    if attached.next_control_sequence != Revision(1) {
                        return Err(
                            "New viewport controller started at an invalid sequence.".into()
                        );
                    }
                    (
                        attached.state,
                        Some(Controller {
                            id: attached.control_stream_id,
                            next: attached.next_control_sequence,
                        }),
                    )
                };
                if state.session_id != target.session_id {
                    return Err("Owner returned a different viewport session ID.".into());
                }
                self.set_state(group, state)?;
                if controller.is_some() {
                    self.controller = controller;
                }
            }
            command @ (viewport::PAGE | viewport::TRACK_HEIGHTS) => {
                let ack: Ack = commands::parse(result).map_err(invalid)?;
                let control = self
                    .controller
                    .as_ref()
                    .ok_or("Viewport controller was lost.")?;
                let previous = self.state.as_ref().ok_or("Viewport state was lost.")?;
                let mut expected = previous.clone();
                if command == viewport::PAGE {
                    let input: viewport::Page =
                        commands::parse(request.params.clone()).map_err(invalid)?;
                    expected.range = input.range_after(previous).map_err(invalid)?;
                } else {
                    let input: viewport::ResizeTracks =
                        commands::parse(request.params.clone()).map_err(invalid)?;
                    expected.track_heights = input.heights_after(previous).map_err(invalid)?;
                }
                if expected != *previous {
                    expected.session_revision =
                        previous.session_revision.next().map_err(invalid)?;
                }
                if ack.control_stream_id != control.id
                    || ack.applied_control_sequence != control.next
                {
                    return Err("Owner acknowledged a different viewport control.".into());
                }
                if ack.state != expected {
                    return Err("Owner acknowledged a different viewport state.".into());
                }
                let next = Revision(
                    control
                        .next
                        .0
                        .checked_add(1)
                        .ok_or("Viewport control sequence exhausted.")?,
                );
                self.set_state(group, ack.state)?;
                self.controller.as_mut().expect("Validated controller").next = next;
            }
            _ => return Err("Unrecognized viewport acknowledgement.".into()),
        }
        Ok(())
    }
}

impl WizApp {
    pub(super) fn stop_live_viewport(&mut self) {
        let Some(target) = self.projects.viewport_session.reset_for_detach() else {
            return;
        };
        // Stop painting immediately even if the owner has revoked access.
        if let Some(request) = self.new_request(viewport::DETACH, json!(target), None) {
            self.client.send(request, Box::new(|_| {}));
        }
    }

    fn send_viewport(&mut self, request: Request, ctx: &egui::Context) {
        let inbox: Inbox = Arc::new(Mutex::new(None));
        self.projects.viewport_session.pending = Some(Pending {
            request: request.clone(),
            inbox: inbox.clone(),
            started: Instant::now(),
        });
        let repaint = ctx.clone();
        self.client.send(
            request,
            Box::new(move |response| {
                if let Ok(mut slot) = inbox.lock() {
                    *slot = Some(response);
                }
                repaint.request_repaint();
            }),
        );
        ctx.request_repaint_after(REPLY_LIMIT);
    }

    pub(super) fn open_live_viewport(&mut self, group: &Group, width: u32, ctx: &egui::Context) {
        let Some(sequence) = group.view.sequence.as_ref() else {
            return;
        };
        let project = ProjectRef {
            id: group.key.project.clone(),
            expected_revision: None,
        };
        let params = json!({"sequence_id":sequence,"project_revision":group.key.revision,
            "range":group.view.range,"viewport_width":width});
        if let Some(request) = self.new_request(viewport::OPEN, params, Some(project)) {
            self.projects.viewport_session.stop();
            self.send_viewport(request, ctx);
        }
    }

    pub(super) fn follow_live_viewport(&mut self, session_id: &str, ctx: &egui::Context) {
        let active = &self.projects.viewport_session;
        if !self.project_ready() || active.pending.is_some() || active.state.is_some() {
            return;
        }
        let session_id = match EntityId::parse(session_id.trim()) {
            Ok(id) => id,
            Err(error) => {
                self.projects.viewport_session.message = Some(error.message);
                return;
            }
        };
        // Read and verify the capture before reserving an owner controller.
        if let Some(request) =
            self.new_request(viewport::INSPECT, json!({"session_id":session_id}), None)
        {
            self.projects.viewport_session.message = None;
            self.send_viewport(request, ctx);
        }
    }

    pub(super) fn page_live_viewport(&mut self, direction: i8, ctx: &egui::Context) {
        let active = &self.projects.viewport_session;
        if !self.project_ready() || active.pending.is_some() || active.retry.is_some() {
            return;
        }
        let (Some(state), Some(control)) = (&active.state, &active.controller) else {
            return;
        };
        let params = json!({
            "session_id":state.session_id,"session_generation":state.session_generation,
            "expected_session_revision":state.session_revision,"control_stream_id":control.id,
            "control_sequence":control.next,"sequence_id":state.sequence_id,"action":"page",
            "direction":direction,"viewport_width":state.viewport_width,"time_scale":state.time_scale
        });
        if let Some(request) = self.new_request(viewport::PAGE, params, None) {
            self.send_viewport(request, ctx);
        }
    }

    fn resize_live_tracks(
        &mut self,
        kind: TrackKind,
        direction: HeightDirection,
        ctx: &egui::Context,
    ) {
        let active = &self.projects.viewport_session;
        if !self.project_ready() || active.pending.is_some() || active.retry.is_some() {
            return;
        }
        let (Some(state), Some(control)) = (&active.state, &active.controller) else {
            return;
        };
        let input = viewport::ResizeTracks {
            session_id: state.session_id.clone(),
            session_generation: state.session_generation,
            expected_session_revision: state.session_revision,
            control_stream_id: control.id.clone(),
            control_sequence: control.next,
            sequence_id: state.sequence_id.clone(),
            media_kind: kind,
            direction,
        };
        if let Some(request) = self.new_request(viewport::TRACK_HEIGHTS, json!(input), None) {
            self.send_viewport(request, ctx);
        }
    }

    pub(super) fn update_live_viewport(&mut self, group: &Group, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        if self
            .projects
            .viewport_session
            .state
            .as_ref()
            .is_some_and(|state| !LiveViewport::valid_capture(group, state))
        {
            self.stop_live_viewport();
            lanes::cancel_lane_drag(ctx);
            return;
        }
        let active = &mut self.projects.viewport_session;
        let previous_heights = active.heights();
        if let Some(pending) = active.pending.take() {
            let reply = pending.inbox.lock().ok().and_then(|mut inbox| inbox.take());
            let reply = match reply {
                Some(reply) => reply,
                None if pending.started.elapsed() >= REPLY_LIMIT => {
                    Err("Viewport acknowledgement timed out.".into())
                }
                None => {
                    ctx.request_repaint_after(
                        REPLY_LIMIT.saturating_sub(pending.started.elapsed()),
                    );
                    active.pending = Some(pending);
                    return;
                }
            };
            active.next_poll = Some(Instant::now() + POLL_INTERVAL);
            match reply {
                Ok(response)
                    if response.request_id == pending.request.request_id
                        && response.receipt_id.is_none() =>
                {
                    let uncertain_control = response.ok
                        && matches!(
                            pending.request.command.id.as_str(),
                            viewport::PAGE | viewport::TRACK_HEIGHTS
                        );
                    let error_code = response.error.as_ref().map(|error| error.code.clone());
                    let accepted = active.accept(group, &pending.request, response);
                    if let Err(reason) = accepted {
                        if uncertain_control {
                            active.retry = Some(pending.request);
                        } else {
                            match error_code.as_deref() {
                                Some("SESSION_REVISION_CONFLICT") => {
                                    active.next_poll = Some(Instant::now())
                                }
                                Some("SESSION_CONTROL_CONFLICT") => active.controller = None,
                                _ => active.stop(),
                            }
                        }
                        active.message = Some(reason);
                    } else {
                        active.message = None;
                    }
                }
                other => {
                    active.message = Some(
                        other
                            .err()
                            .unwrap_or_else(|| "Unrelated viewport reply.".into()),
                    );
                    if matches!(
                        pending.request.command.id.as_str(),
                        viewport::PAGE | viewport::TRACK_HEIGHTS
                    ) {
                        active.retry = Some(pending.request);
                    } else {
                        // An expired or interrupted session has no durable
                        // work to replay. The editor can explicitly reopen.
                        active.state = None;
                        active.controller = None;
                    }
                }
            }
        }
        if active.heights() != previous_heights {
            lanes::cancel_lane_drag(ctx);
        }
        let Some(state) = &active.state else { return };
        if state.range != group.view.range
            && active.controller.is_some()
            && !self.projects.sequence_form
            && !self.projects.source_form
            && !ctx.text_edit_focused()
        {
            let mut view = group.view.clone();
            view.range = state.range;
            view.clip = None;
            self.projects.forms.viewport_start = exact_form(view.range.start);
            self.projects.forms.viewport_end = exact_form(view.range.end);
            self.project_reselect(view, ctx);
            return;
        }
        if active.retry.is_some() {
            return;
        }
        let command = if active.controller.is_none() {
            viewport::ATTACH
        } else if let Some(due) = active.next_poll.filter(|due| Instant::now() < *due) {
            ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            return;
        } else {
            viewport::INSPECT
        };
        let params = json!({"session_id":state.session_id});
        if let Some(request) = self.new_request(command, params, None) {
            self.send_viewport(request, ctx);
        }
    }

    pub(super) fn live_viewport_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        if group.view.sequence.is_none() {
            return;
        }
        ui.collapsing("Live viewport session", |ui| {
            let active = &self.projects.viewport_session;
            if let Some(message) = &active.message {
                ui.small(message);
            }
            if let Some(state) = &active.state {
                ui.monospace(state.session_id.as_str());
                let copy = ui.button("Copy session ID").clicked();
                if copy {
                    ui.ctx().copy_text(state.session_id.to_string());
                }
                let can_page = active.pending.is_none()
                    && active.controller.is_some()
                    && active.retry.is_none();
                let heights = active.heights();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(can_page, egui::Button::new("Previous screen"))
                        .clicked()
                    {
                        self.page_live_viewport(-1, ui.ctx());
                    }
                    if ui
                        .add_enabled(can_page, egui::Button::new("Next screen"))
                        .clicked()
                    {
                        self.page_live_viewport(1, ui.ctx());
                    }
                });
                for (kind, label) in [(TrackKind::Video, "Video"), (TrackKind::Audio, "Audio")] {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{label} track height: {}", heights.for_kind(kind)));
                        if ui
                            .add_enabled(
                                can_page,
                                egui::Button::new(format!("Shorter {label} tracks")),
                            )
                            .clicked()
                        {
                            self.resize_live_tracks(kind, HeightDirection::Decrease, ui.ctx());
                        }
                        if ui
                            .add_enabled(
                                can_page,
                                egui::Button::new(format!("Taller {label} tracks")),
                            )
                            .clicked()
                        {
                            self.resize_live_tracks(kind, HeightDirection::Increase, ui.ctx());
                        }
                    });
                }
                if self.projects.viewport_session.retry.is_some()
                    && ui.button("Retry exact viewport control").clicked()
                    && let Some(request) = self.projects.viewport_session.retry.take()
                {
                    self.send_viewport(request, ui.ctx());
                }
                if ui.button("Stop following viewport").clicked() {
                    self.stop_live_viewport();
                    lanes::cancel_lane_drag(ui.ctx());
                }
            } else if active.pending.is_some() {
                ui.spinner();
            } else {
                let ready = self.project_ready();
                ui.add_enabled_ui(ready, |ui| {
                    if ui.button("Open live viewport").clicked() {
                        let width =
                            ui.available_width().clamp(1.0, viewport::MAX_WIDTH as f32) as u32;
                        self.open_live_viewport(group, width, ui.ctx());
                        return;
                    }
                    ui.horizontal_wrapped(|ui| {
                        let draft = &mut self.projects.viewport_session.follow_id;
                        ui.add(
                            egui::TextEdit::singleline(draft)
                                .hint_text("Session ID")
                                .char_limit(64)
                                .desired_width(270.0),
                        );
                        if ui
                            .add_enabled(
                                !draft.trim().is_empty(),
                                egui::Button::new("Follow viewport"),
                            )
                            .clicked()
                        {
                            let id = draft.clone();
                            self.follow_live_viewport(&id, ui.ctx());
                        }
                    });
                });
            }
        });
    }
}

fn exact_form(value: Rational) -> forms::ExactForm {
    forms::ExactForm::new(
        &value.numerator().to_string(),
        &value.denominator().to_string(),
    )
}
