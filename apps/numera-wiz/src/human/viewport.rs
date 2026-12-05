//! Map named viewport controls to the same owner contract used by both GUIs.
use super::*;
use nw_domain::{
    projects::{EntityId, Revision, TrackKind, validate_id},
    time::TimeRange,
    viewport,
};

#[derive(Subcommand)]
pub enum Command {
    /// Open a viewport at an explicit sequence revision and exact time range.
    Open {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        start: String,
        #[arg(long)]
        end: String,
        #[arg(long)]
        viewport_width: u32,
    },
    /// Read the current range and expiry-renewed state.
    Inspect {
        #[arg(long)]
        session: String,
    },
    /// Obtain an independent ordered control stream for a live viewport.
    Attach {
        #[arg(long)]
        session: String,
    },
    /// Release an attachment without closing its shared viewport.
    Detach {
        #[arg(long)]
        session: String,
        #[arg(long)]
        generation: String,
        #[arg(long)]
        control_stream: String,
        #[arg(long)]
        sequence: String,
    },
    /// Move a named viewport by one visible page, using its current scale and revision.
    Page {
        #[arg(long)]
        session: String,
        #[arg(long)]
        generation: String,
        #[arg(long)]
        session_revision: String,
        #[arg(long)]
        control_stream: String,
        #[arg(long)]
        control_sequence: String,
        #[arg(long)]
        sequence: String,
        #[arg(long, value_parser = ["previous", "next"])]
        direction: String,
        #[arg(long)]
        viewport_width: u32,
        /// Exact seconds per logical viewport point.
        #[arg(long)]
        time_scale: String,
    },
    /// Make all picture or audio lanes in the live viewport taller or shorter.
    ResizeTracks {
        #[arg(long)]
        session: String,
        #[arg(long)]
        generation: String,
        #[arg(long)]
        session_revision: String,
        #[arg(long)]
        control_stream: String,
        #[arg(long)]
        control_sequence: String,
        #[arg(long)]
        sequence: String,
        #[arg(long, value_parser = ["video", "audio"])]
        media_kind: String,
        #[arg(long, value_parser = ["increase", "decrease"])]
        direction: String,
    },
}

impl Command {
    pub(super) fn prepare(self) -> Result<Request> {
        use super::projects::rational;
        match self {
            Self::Open {
                project,
                revision,
                sequence,
                start,
                end,
                viewport_width,
            } => {
                validate_id(&project)?;
                let range = TimeRange {
                    start: rational(&start)?,
                    end: rational(&end)?,
                };
                viewport::scale(range, viewport_width)?;
                let input = viewport::Open {
                    sequence_id: EntityId::parse(sequence)?,
                    project_revision: Revision::parse(&revision)?,
                    range,
                    viewport_width,
                };
                let mut request = query(viewport::OPEN, serde_json::to_value(input)?);
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::Inspect { session } => target(viewport::INSPECT, session),
            Self::Attach { session } => target(viewport::ATTACH, session),
            Self::Detach {
                session,
                generation,
                control_stream,
                sequence,
            } => {
                let input = viewport::Detach {
                    session_id: EntityId::parse(session)?,
                    session_generation: Revision::parse(&generation)?,
                    sequence_id: EntityId::parse(sequence)?,
                    control_stream_id: EntityId::parse(control_stream)?,
                };
                Ok(query(viewport::DETACH, serde_json::to_value(input)?))
            }
            Self::Page {
                session,
                generation,
                session_revision,
                control_stream,
                control_sequence,
                sequence,
                direction,
                viewport_width,
                time_scale,
            } => {
                let direction = match direction.as_str() {
                    "previous" => -1,
                    "next" => 1,
                    _ => anyhow::bail!("Direction must be previous or next"),
                };
                let input = viewport::Page {
                    session_id: EntityId::parse(session)?,
                    session_generation: Revision::parse(&generation)?,
                    expected_session_revision: Revision::parse(&session_revision)?,
                    control_stream_id: EntityId::parse(control_stream)?,
                    control_sequence: Revision::parse(&control_sequence)?,
                    sequence_id: EntityId::parse(sequence)?,
                    action: viewport::Action::Page,
                    direction,
                    viewport_width,
                    time_scale: rational(&time_scale)?,
                };
                input.validate()?;
                Ok(query(viewport::PAGE, serde_json::to_value(input)?))
            }
            Self::ResizeTracks {
                session,
                generation,
                session_revision,
                control_stream,
                control_sequence,
                sequence,
                media_kind,
                direction,
            } => {
                let input = viewport::ResizeTracks {
                    session_id: EntityId::parse(session)?,
                    session_generation: Revision::parse(&generation)?,
                    expected_session_revision: Revision::parse(&session_revision)?,
                    control_stream_id: EntityId::parse(control_stream)?,
                    control_sequence: Revision::parse(&control_sequence)?,
                    sequence_id: EntityId::parse(sequence)?,
                    media_kind: commands::parse::<TrackKind>(json!(media_kind))?,
                    direction: commands::parse(json!(direction))?,
                };
                input.validate()?;
                Ok(query(viewport::TRACK_HEIGHTS, serde_json::to_value(input)?))
            }
        }
    }
}

fn target(command: &str, session: String) -> Result<Request> {
    let input = viewport::Target {
        session_id: EntityId::parse(session)?,
    };
    Ok(query(command, serde_json::to_value(input)?))
}

#[cfg(test)]
pub(super) fn exercise_command_line() {
    use clap::Parser;
    let session = "10000000-0000-4000-8000-000000000001";
    let controller = "10000000-0000-4000-8000-000000000002";
    let sequence = "10000000-0000-4000-8000-000000000003";
    let args = crate::Args::try_parse_from([
        "numera-wiz",
        "timeline",
        "viewport",
        "page",
        "--session",
        session,
        "--generation",
        "4",
        "--session-revision",
        "2",
        "--control-stream",
        controller,
        "--control-sequence",
        "3",
        "--sequence",
        sequence,
        "--direction",
        "previous",
        "--viewport-width",
        "800",
        "--time-scale",
        "1/100",
    ])
    .unwrap();
    let Some(crate::Mode::Timeline { command }) = args.command else {
        panic!("Expected the real typed viewport CLI");
    };
    let request = super::prepare(super::Command::Timeline(command)).unwrap();
    assert_eq!(request.command.id, viewport::PAGE);
    assert_eq!(
        request.params,
        json!({
            "session_id":session,"session_generation":"4","expected_session_revision":"2",
            "control_stream_id":controller,"control_sequence":"3","sequence_id":sequence,
            "action":"page","direction":-1,"viewport_width":800,"time_scale":{"num":"1","den":"100"}
        })
    );
    assert!(request.idempotency_key.is_none() && request.replay_scope.is_none());

    let args = crate::Args::try_parse_from([
        "numera-wiz",
        "timeline",
        "viewport",
        "resize-tracks",
        "--session",
        session,
        "--generation",
        "4",
        "--session-revision",
        "2",
        "--control-stream",
        controller,
        "--control-sequence",
        "3",
        "--sequence",
        sequence,
        "--media-kind",
        "audio",
        "--direction",
        "decrease",
    ])
    .unwrap();
    let Some(crate::Mode::Timeline { command }) = args.command else {
        panic!("Expected the real typed viewport resize CLI");
    };
    let request = super::prepare(super::Command::Timeline(command)).unwrap();
    assert_eq!(request.command.id, viewport::TRACK_HEIGHTS);
    assert_eq!(
        request.params,
        json!({
            "session_id":session,"session_generation":"4","expected_session_revision":"2",
            "control_stream_id":controller,"control_sequence":"3","sequence_id":sequence,
            "media_kind":"audio","direction":"decrease"
        })
    );
    assert!(request.project.is_none());
    assert!(request.idempotency_key.is_none() && request.replay_scope.is_none());

    let args = crate::Args::try_parse_from([
        "numera-wiz",
        "timeline",
        "viewport",
        "detach",
        "--session",
        session,
        "--generation",
        "4",
        "--control-stream",
        controller,
        "--sequence",
        sequence,
    ])
    .unwrap();
    let Some(crate::Mode::Timeline { command }) = args.command else {
        panic!("Expected the real typed viewport detach CLI");
    };
    let request = super::prepare(super::Command::Timeline(command)).unwrap();
    assert_eq!(request.command.id, viewport::DETACH);
    assert_eq!(
        request.params,
        json!({"session_id":session,"session_generation":"4",
            "control_stream_id":controller,"sequence_id":sequence})
    );
    assert!(request.project.is_none());
    assert!(request.idempotency_key.is_none() && request.replay_scope.is_none());
}
