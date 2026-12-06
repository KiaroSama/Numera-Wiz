//! Typed sequence marker commands.
use super::*;

#[derive(Subcommand)]
pub enum Markers {
    Place {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        at: String,
        #[arg(long, default_value = "0")]
        length: String,
        #[arg(long, default_value = "blue", value_parser = ["blue", "green", "orange", "red", "violet"])]
        color: String,
        #[arg(long, value_parser = ["standard", "cue"])]
        kind: Option<String>,
        /// A UTF-8 comment stored with the marker.
        #[arg(long)]
        comment: Option<String>,
    },
    /// Update an existing sequence marker without changing its ID.
    Update {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        marker: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        at: String,
        #[arg(long)]
        length: String,
        #[arg(long, value_parser = ["blue", "green", "orange", "red", "violet"])]
        color: String,
        /// Choose a new kind. Omit it to keep the existing kind.
        #[arg(long, value_parser = ["standard", "cue"])]
        kind: Option<String>,
        /// A UTF-8 comment. Omit it to clear the current comment.
        #[arg(long)]
        comment: Option<String>,
    },
    Remove {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        marker: String,
    },
    /// Export exact sequence markers as a CSV. Omit --marker to include the whole sequence.
    Export {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        #[arg(long = "marker")]
        markers: Vec<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Find a marker start strictly before or after an exact sequence playhead.
    Navigate {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        at: String,
        #[arg(long, value_parser = ["previous", "next"])]
        direction: String,
    },
    WaveProjection {
        #[arg(long)]
        project: String,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        revision: String,
    },
}

#[cfg(test)]
pub(in crate::human) fn exercise() {
    use clap::Parser;

    #[derive(Parser)]
    struct MarkerCli {
        #[command(subcommand)]
        command: Markers,
    }

    let id = "11111111-1111-4111-8111-111111111111";
    let cli = MarkerCli::try_parse_from([
        "markers",
        "place",
        "--project",
        id,
        "--sequence",
        id,
        "--expected-revision",
        "8",
        "--name",
        "Dialogue cue",
        "--at",
        "1/25",
        "--kind",
        "cue",
        "--comment",
        "Dialogue pickup",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "dialogue-cue",
    ])
    .unwrap();
    let request = cli.command.prepare().unwrap();
    assert_eq!(request.command.id, "markers.place");
    assert_eq!(
        request.project.unwrap().expected_revision.as_deref(),
        Some("8")
    );
    assert_eq!(request.idempotency_key.as_deref(), Some("dialogue-cue"));
    let input: model::SequenceMarkerInput = serde_json::from_value(request.params).unwrap();
    assert_eq!(input.kind, model::MarkerKind::Cue);
    assert_eq!(input.comment.as_deref(), Some("Dialogue pickup"));
}
impl Markers {
    pub(in crate::human) fn prepare(self) -> Result<Request> {
        match self {
            Self::Place {
                context,
                sequence,
                name,
                at,
                length,
                color,
                kind,
                comment,
            } => {
                model::validate_id(&sequence)?;
                model::label(&name)?;
                let mut params = json!({"sequence_id":sequence,"name":name,
                    "at":rational(&at)?,"length":rational(&length)?,"color":color});
                if let Some(kind) = kind {
                    params["kind"] = json!(kind);
                }
                if let Some(comment) = comment {
                    params["comment"] = json!(comment);
                }
                context.request("markers.place", params)
            }
            Self::Update {
                context,
                sequence,
                marker,
                name,
                at,
                length,
                color,
                kind,
                comment,
            } => {
                model::label(&name)?;
                let mut params = json!({
                    "sequence_id":model::EntityId::parse(sequence)?,
                    "marker_id":model::EntityId::parse(marker)?,
                    "name":name,"at":rational(&at)?,"length":rational(&length)?,
                    "color":color,"comment":comment
                });
                if let Some(kind) = kind {
                    params["kind"] = json!(kind);
                }
                context.request(model::MARKER_UPDATE, params)
            }
            Self::Remove {
                context,
                sequence,
                marker,
            } => {
                model::validate_id(&sequence)?;
                model::validate_id(&marker)?;
                context.request(
                    "markers.remove",
                    json!({"sequence_id":sequence,"marker_id":marker}),
                )
            }
            Self::Export {
                project,
                sequence,
                revision,
                markers,
                ..
            } => {
                let input = model::marker_csv::Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                    marker_ids: markers
                        .into_iter()
                        .map(model::EntityId::parse)
                        .collect::<nw_domain::Result<_>>()?,
                    format: model::marker_csv::Format::Csv,
                };
                input.validate()?;
                model::validate_id(&project)?;
                let mut request = query(model::marker_csv::COMMAND, json!(input));
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::Navigate {
                project,
                sequence,
                revision,
                at,
                direction,
            } => {
                let input = model::marker_navigation::Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    revision: model::Revision::parse(&revision)?,
                    at: rational(&at)?,
                    direction: serde_json::from_value(json!(direction))?,
                };
                model::validate_id(&project)?;
                let mut request = query(model::marker_navigation::COMMAND, json!(input));
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::WaveProjection {
                project,
                clip,
                revision,
            } => {
                model::validate_id(&clip)?;
                read_request(
                    ReadContext {
                        project,
                        revision: Some(revision),
                        replace_snapshot: None,
                    },
                    "markers.wave_projection",
                    json!({"clip_id":clip}),
                )
            }
        }
    }
}
