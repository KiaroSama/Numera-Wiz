//! A bounded owner-memory ledger for authorized timeline viewport sessions.
use super::*;
use nw_domain::{
    projects::{EntityId, ProjectId, Revision, edit::ProjectRead},
    viewport::{self, Ack, Attachment, Detach, Detached, Page, ResizeTracks, State},
};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

const MAX_SESSIONS: usize = 16;
const MAX_CONTROLLERS: usize = 8;
const RECENT: usize = 8;
const IDLE_LIMIT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Sessions {
    generation: u64,
    sessions: BTreeMap<EntityId, Session>,
}

struct Session {
    owner: Context,
    state: State,
    expires: Instant,
    controllers: BTreeMap<EntityId, Controller>,
}

#[derive(Default)]
struct Controller {
    high: u64,
    recent: VecDeque<(String, Ack)>,
}

fn sequence_conflict() -> DomainError {
    DomainError::new(
        "SESSION_CONTROL_CONFLICT",
        "Inspect or attach again before applying another viewport control",
    )
}

fn exhaustion() -> DomainError {
    DomainError::new(
        "RESOURCE_LIMIT",
        "Viewport session or controller capacity is exhausted",
    )
}

fn uuid() -> Result<EntityId> {
    EntityId::parse(Uuid::new_v4().to_string())
}

impl Session {
    fn attach(&mut self) -> Result<Attachment> {
        if self.controllers.len() >= MAX_CONTROLLERS {
            return Err(exhaustion());
        }
        let id = uuid()?;
        self.controllers.insert(id.clone(), Controller::default());
        Ok(Attachment {
            state: self.state.clone(),
            control_stream_id: id,
            next_control_sequence: Revision(1),
        })
    }

    fn check_scope(&self, generation: Revision, sequence: &EntityId) -> Result<()> {
        if generation != self.state.session_generation || sequence != &self.state.sequence_id {
            return Err(sequence_conflict());
        }
        Ok(())
    }

    fn detach(&mut self, input: Detach) -> Result<Detached> {
        self.check_scope(input.session_generation, &input.sequence_id)?;
        let released = self.controllers.remove(&input.control_stream_id).is_some();
        Ok(Detached {
            controller: input,
            released,
        })
    }

    fn page(&mut self, input: Page, digest: String) -> Result<Ack> {
        input.validate()?;
        self.check_scope(input.session_generation, &input.sequence_id)?;
        self.control(
            input.control_stream_id.clone(),
            input.control_sequence,
            input.expected_session_revision,
            digest,
            |state| {
                state.range = input.range_after(state)?;
                Ok(())
            },
        )
    }

    fn resize_tracks(&mut self, input: ResizeTracks, digest: String) -> Result<Ack> {
        input.validate()?;
        self.check_scope(input.session_generation, &input.sequence_id)?;
        self.control(
            input.control_stream_id.clone(),
            input.control_sequence,
            input.expected_session_revision,
            digest,
            |state| {
                state.track_heights = input.heights_after(state)?;
                Ok(())
            },
        )
    }

    fn control(
        &mut self,
        stream: EntityId,
        sequence: Revision,
        expected: Revision,
        digest: String,
        edit: impl FnOnce(&mut State) -> Result<()>,
    ) -> Result<Ack> {
        let controller = self
            .controllers
            .get_mut(&stream)
            .ok_or_else(sequence_conflict)?;
        if sequence.0 <= controller.high {
            return controller
                .recent
                .iter()
                .find(|(hash, ack)| *hash == digest && ack.applied_control_sequence == sequence)
                .map(|(_, ack)| ack.clone())
                .ok_or_else(sequence_conflict);
        }
        if controller.high.checked_add(1) != Some(sequence.0) {
            return Err(sequence_conflict());
        }
        if expected != self.state.session_revision {
            return Err(DomainError::new(
                "SESSION_REVISION_CONFLICT",
                "Timeline viewport changed; inspect it before another control",
            ));
        }
        let mut candidate = self.state.clone();
        edit(&mut candidate)?;
        if candidate != self.state {
            candidate.session_revision = self
                .state
                .session_revision
                .0
                .checked_add(1)
                .map(Revision)
                .ok_or_else(exhaustion)?;
            self.state = candidate;
        }
        let ack = Ack {
            state: self.state.clone(),
            control_stream_id: stream,
            applied_control_sequence: sequence,
        };
        controller.high = sequence.0;
        if controller.recent.len() == RECENT {
            controller.recent.pop_front();
        }
        controller.recent.push_back((digest, ack.clone()));
        Ok(ack)
    }
}

impl Service {
    pub(super) fn viewport_command(
        &self,
        context: &Context,
        request: &Request,
        params: Value,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        // The dispatcher holds the mutation guard while checking the current
        // project and moving a view. No project write or replay receipt occurs.
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Viewport control was cancelled",
            ));
        }
        // Recheck the profile after acquiring the shared mutation guard.
        if self
            .policy(context)?
            .is_some_and(|policy| !policy.allows_command(&request.command.id))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The current profile does not admit this viewport operation",
            ));
        }
        let mut sessions = self.viewports.lock().map_err(|_| lock_error())?;
        let now = Instant::now();
        sessions.sessions.retain(|_, session| now < session.expires);
        let result = match request.command.id.as_str() {
            viewport::OPEN => {
                let input: viewport::Open = commands::parse(params)?;
                let project = request.project.as_ref().ok_or_else(|| {
                    DomainError::new("VALIDATION_ERROR", "Viewport requires a project context")
                })?;
                let project_id = ProjectId::parse(&project.id)?;
                self.check_viewport_capture(
                    context,
                    &project_id,
                    input.project_revision,
                    &input.sequence_id,
                )?;
                let time_scale = viewport::scale(input.range, input.viewport_width)?;
                if sessions.sessions.len() >= MAX_SESSIONS {
                    return Err(exhaustion());
                }
                sessions.generation = sessions.generation.checked_add(1).ok_or_else(exhaustion)?;
                let state = State {
                    session_id: uuid()?,
                    session_generation: Revision(sessions.generation),
                    session_revision: Revision(0),
                    project_id,
                    project_revision: input.project_revision,
                    sequence_id: input.sequence_id,
                    range: input.range,
                    viewport_width: input.viewport_width,
                    time_scale,
                    track_heights: viewport::TrackHeights::default(),
                };
                sessions.sessions.insert(
                    state.session_id.clone(),
                    Session {
                        owner: context.clone(),
                        state: state.clone(),
                        expires: now + IDLE_LIMIT,
                        controllers: BTreeMap::new(),
                    },
                );
                value(&state)?
            }
            command => {
                let detach = (command == viewport::DETACH)
                    .then(|| commands::parse::<Detach>(params.clone()))
                    .transpose()?;
                let input = if command == viewport::PAGE {
                    Some(commands::parse::<Page>(params.clone())?)
                } else {
                    None
                };
                let resize = (command == viewport::TRACK_HEIGHTS)
                    .then(|| commands::parse::<ResizeTracks>(params.clone()))
                    .transpose()?;
                let id = match (&input, &detach, &resize) {
                    (Some(input), _, _) => input.session_id.clone(),
                    (_, Some(input), _) => input.session_id.clone(),
                    (_, _, Some(input)) => input.session_id.clone(),
                    _ => commands::parse::<viewport::Target>(params)?.session_id,
                };
                let session = sessions
                    .sessions
                    .get_mut(&id)
                    .filter(|session| {
                        session.owner.principal == context.principal
                            && session.owner.profile == context.profile
                    })
                    .ok_or_else(|| {
                        DomainError::new(
                            "SESSION_UNAVAILABLE",
                            "Timeline viewport session is unavailable",
                        )
                    })?;
                if let Some(input) = detach {
                    // Release still works after an edit if project read access remains.
                    self.read_project(
                        context,
                        session.state.project_id.as_str(),
                        ObjectAction::Read,
                    )?;
                    let released = value(&session.detach(input)?)?;
                    return Ok(Response::success(&request.request_id, released));
                }
                self.check_viewport_capture(
                    context,
                    &session.state.project_id,
                    session.state.project_revision,
                    &session.state.sequence_id,
                )?;
                let view = match (command, input, resize) {
                    (viewport::INSPECT, None, None) => value(&session.state)?,
                    (viewport::ATTACH, None, None) => value(&session.attach()?)?,
                    (viewport::PAGE, Some(input), None) => {
                        value(&session.page(input, request.structural_digest())?)?
                    }
                    (viewport::TRACK_HEIGHTS, None, Some(input)) => {
                        value(&session.resize_tracks(input, request.structural_digest())?)?
                    }
                    _ => {
                        return Err(DomainError::new(
                            "UNKNOWN_COMMAND",
                            "Unknown viewport command",
                        ));
                    }
                };
                session.expires = Instant::now() + IDLE_LIMIT;
                view
            }
        };
        Ok(Response::success(&request.request_id, result))
    }

    fn check_viewport_capture(
        &self,
        context: &Context,
        project: &ProjectId,
        revision: Revision,
        sequence: &EntityId,
    ) -> Result<()> {
        let read = self.read_project(context, project.as_str(), ObjectAction::Read)?;
        if read.header().revision != revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project revision changed; open a new viewport session",
            ));
        }
        if read.entity(sequence)?.kind != "sequence" {
            return Err(DomainError::object_not_found());
        }
        Ok(())
    }
}
