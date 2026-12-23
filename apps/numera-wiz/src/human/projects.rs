//! Typed human project verbs lower to the same envelope used by HTTP and MCP.
use super::*;
mod channel_arithmetic;
mod channel_matrix;
mod clip_options;
mod clip_requests;
mod curves;
mod markers;
pub use clip_options::Clips;
pub use markers::Markers;
#[cfg(test)]
pub(super) use markers::exercise as exercise_markers;
use nw_domain::{projects as model, time::Rational};

#[derive(Args)]
pub struct ReadContext {
    #[arg(long)]
    pub project: String,
    #[arg(long)]
    pub revision: Option<String>,
    #[arg(long, conflicts_with = "cursor")]
    pub replace_snapshot: Option<String>,
}
#[derive(Args)]
pub struct WriteContext {
    #[arg(long)]
    pub project: String,
    #[arg(long)]
    pub expected_revision: String,
    #[command(flatten)]
    pub identity: MutationIdentity,
}
impl WriteContext {
    pub(super) fn request(self, id: &str, params: Value) -> Result<Request> {
        let mut request = query(id, params);
        model::validate_id(&self.project)?;
        model::Revision::parse(&self.expected_revision)?;
        request.project = Some(commands::ProjectRef {
            id: self.project,
            expected_revision: Some(self.expected_revision),
        });
        self.identity.apply(&mut request)?;
        Ok(request)
    }
}
pub(super) fn rational(value: &str) -> Result<Rational> {
    let (num, den) = value.split_once('/').unwrap_or((value, "1"));
    Ok(Rational::new(num.parse::<i64>()?, den.parse::<i64>()?)?)
}
pub(super) fn read_request(context: ReadContext, id: &str, mut params: Value) -> Result<Request> {
    model::validate_id(&context.project)?;
    if let Some(revision) = context.revision {
        model::Revision::parse(&revision)?;
        params["revision"] = json!(revision);
    }
    if let Some(replacement) = context.replace_snapshot {
        params["replace_snapshot"] = json!(replacement);
    }
    let mut request = query(id, params);
    request.project = Some(commands::ProjectRef {
        id: context.project,
        expected_revision: None,
    });
    Ok(request)
}
#[derive(Subcommand)]
pub enum Projects {
    /// Read project notes at an exact committed revision.
    Notes {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
    },
    /// Replace project notes with a bounded UTF-8 text file.
    UpdateNotes {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        file: PathBuf,
    },
    List {
        #[command(flatten)]
        page: Page,
    },
    Create {
        #[arg(long)]
        name: String,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    Inspect {
        #[command(flatten)]
        context: ReadContext,
        #[arg(long, default_value = "summary", value_parser = ["summary", "entity", "bin_page"])]
        projection: String,
        #[arg(long)]
        entity: Option<String>,
        #[arg(long)]
        bin: Option<String>,
        /// Match a case-insensitive display-name substring in a bin page.
        #[arg(long, requires = "bin")]
        query: Option<String>,
        #[arg(long, default_value_t = 128)]
        limit: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Preview direct whole-file source registrations for one sequence.
    PackagePlan {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        /// Check held original content and include unresolved dependencies.
        #[arg(long)]
        verify_content: bool,
    },
}
impl Projects {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Notes { project, revision } => {
                model::validate_id(&project)?;
                let revision = model::Revision::parse(&revision)?;
                let mut request = query(model::notes::GET, json!({"revision":revision}));
                request.project = Some(commands::ProjectRef {
                    id: project,
                    expected_revision: None,
                });
                Ok(request)
            }
            Self::UpdateNotes { context, file } => {
                let mut body = String::new();
                std::fs::File::open(file)?
                    .take((model::notes::MAX_BYTES + 1) as u64)
                    .read_to_string(&mut body)?;
                model::notes::validate(&body)?;
                context.request(model::notes::UPDATE, json!({"body":body}))
            }
            Self::List { page } => Ok(query("projects.list", page.params())),
            Self::Create { name, identity } => {
                model::label(&name)?;
                let mut request = query("projects.create", json!({"name":name}));
                identity.apply(&mut request)?;
                Ok(request)
            }
            Self::Inspect {
                context,
                projection,
                entity,
                bin,
                query,
                limit,
                cursor,
            } => {
                let mut params = json!({"projection":projection,"entity_id":entity,"bin_id":bin,"limit":limit,"cursor":cursor});
                if let Some(query) = query {
                    if projection != "bin_page" {
                        let error = model::invalid("Bin name search requires bin_page");
                        return Err(error.into());
                    }
                    model::label(&query)?;
                    params["query"] = json!(query);
                }
                read_request(context, "projects.inspect", params)
            }
            Self::PackagePlan {
                project,
                sequence,
                revision,
                verify_content,
            } => {
                let mut params = json!({"sequence_id":model::EntityId::parse(sequence)?});
                if verify_content {
                    params["verify_content"] = json!(true);
                }
                read_request(
                    ReadContext {
                        project,
                        revision: Some(revision),
                        replace_snapshot: None,
                    },
                    model::package_plan::COMMAND,
                    params,
                )
            }
        }
    }
}
#[derive(Subcommand)]
pub enum Bins {
    /// Create an empty child bin in the selected project.
    Add {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        parent: String,
        #[arg(long)]
        name: String,
    },
    /// Rename an existing bin as an undoable project edit.
    Rename {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        bin: String,
        #[arg(long)]
        name: String,
    },
}
impl Bins {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Add {
                context,
                parent,
                name,
            } => {
                model::label(&name)?;
                let input = model::CreateBinInput {
                    parent_id: model::EntityId::parse(parent)?,
                    name,
                };
                context.request("bins.add", serde_json::to_value(input)?)
            }
            Self::Rename { context, bin, name } => {
                model::label(&name)?;
                let input = model::RenameBinInput {
                    bin_id: model::EntityId::parse(bin)?,
                    name,
                };
                context.request(model::BIN_UPDATE, serde_json::to_value(input)?)
            }
        }
    }
}

#[derive(Subcommand)]
pub enum Sequences {
    Create {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        name: String,
        #[arg(long)]
        width: u32,
        #[arg(long)]
        height: u32,
        /// Exact numerator/denominator, for example 30000/1001.
        #[arg(long)]
        frame_rate: String,
        #[arg(long, default_value_t = 48000)]
        sample_rate: u32,
        #[arg(long, default_value = "stereo")]
        audio_layout: String,
        /// Enable straight-alpha RGB8 solids over a plain opaque color or black.
        #[arg(long)]
        straight_alpha: bool,
        #[arg(long = "video-track")]
        video_tracks: Vec<String>,
        #[arg(long = "audio-track")]
        audio_tracks: Vec<String>,
    },
    /// Copy a half-open time range on selected tracks into a new sequence.
    ExtractSubsequence {
        #[command(flatten)]
        context: WriteContext,
        #[arg(long)]
        sequence: String,
        #[arg(long = "track", required = true)]
        tracks: Vec<String>,
        #[arg(long)]
        start: String,
        #[arg(long)]
        end: String,
        #[arg(long)]
        name: String,
    },
    Inspect {
        #[command(flatten)]
        context: ReadContext,
        #[arg(long)]
        sequence: String,
        #[arg(long, default_value = "entity", value_parser = ["entity", "track_page", "marker_page", "viewport"])]
        projection: String,
        /// Open a separate marker page snapshot. Requires marker_page and --revision.
        #[arg(long)]
        marker_snapshot: bool,
        #[arg(long = "track")]
        tracks: Vec<String>,
        #[arg(long, requires = "end")]
        start: Option<String>,
        #[arg(long, requires = "start")]
        end: Option<String>,
        #[arg(long, default_value_t = 128)]
        limit: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
}
impl Sequences {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Create {
                context,
                name,
                width,
                height,
                frame_rate,
                sample_rate,
                audio_layout,
                straight_alpha,
                video_tracks,
                audio_tracks,
            } => {
                let settings = model::SequenceSettings {
                    width,
                    height,
                    frame_rate: rational(&frame_rate)?,
                    sample_rate,
                    audio_layout,
                    composition: straight_alpha
                        .then_some(model::CompositionPolicy::EncodedRgb8StraightSourceOverV1),
                };
                settings.validate()?;
                let tracks: Vec<_> = video_tracks
                    .into_iter()
                    .map(|name| model::TrackInput {
                        kind: model::TrackKind::Video,
                        name,
                    })
                    .chain(audio_tracks.into_iter().map(|name| model::TrackInput {
                        kind: model::TrackKind::Audio,
                        name,
                    }))
                    .collect();
                context.request(
                    "sequences.create",
                    json!({"name":name,"settings":settings,"tracks":tracks}),
                )
            }
            Self::ExtractSubsequence {
                context,
                sequence,
                tracks,
                start,
                end,
                name,
            } => {
                use model::subsequence::{COMMAND, Input};
                let input = Input {
                    sequence_id: model::EntityId::parse(sequence)?,
                    track_ids: tracks
                        .into_iter()
                        .map(model::EntityId::parse)
                        .collect::<nw_domain::Result<_>>()?,
                    range: nw_domain::time::TimeRange {
                        start: rational(&start)?,
                        end: rational(&end)?,
                    },
                    name,
                    source_removal: false,
                };
                input.validate()?;
                context.request(COMMAND, serde_json::to_value(input)?)
            }
            Self::Inspect {
                context,
                sequence,
                projection,
                marker_snapshot,
                tracks,
                start,
                end,
                limit,
                cursor,
            } => {
                let range = match (start, end) {
                    (Some(start), Some(end)) => {
                        Some(json!({"start":rational(&start)?,"end":rational(&end)?}))
                    }
                    (None, None) => None,
                    _ => return Err(model::invalid("Viewport requires both start and end").into()),
                };
                let mut params = json!({"sequence_id":sequence,"projection":projection,
                    "track_ids":tracks,"range":range,"limit":limit,"cursor":cursor});
                if marker_snapshot {
                    params["marker_snapshot"] = json!(true);
                }
                read_request(context, "sequences.inspect", params)
            }
        }
    }
}
#[derive(Subcommand)]
pub enum Tracks {
    /// Remove one empty, unlocked track that has no live dependents.
    Remove {
        #[command(flatten)]
        context: WriteContext,
        track: String,
        #[arg(long)]
        sequence: String,
    },
    /// Set the audio track gain in hundredths of a decibel before mixing.
    #[command(name = "set-gain")]
    Gain {
        #[command(flatten)]
        context: WriteContext,
        track: String,
        #[arg(long, allow_hyphen_values = true)]
        centidb: i16,
    },
    /// Lock or unlock a track at the expected project revision.
    #[command(name = "set-locked")]
    Locked {
        #[command(flatten)]
        context: WriteContext,
        track: String,
        #[arg(long, action = clap::ArgAction::Set)]
        locked: bool,
    },
    /// Enable or mute a track at the expected project revision.
    #[command(name = "set-enabled")]
    Enabled {
        #[command(flatten)]
        context: WriteContext,
        track: String,
        #[arg(long, action = clap::ArgAction::Set)]
        enabled: bool,
    },
}

impl Tracks {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Remove {
                context,
                track,
                sequence,
            } => {
                let input = model::track_remove::Input::empty(
                    model::EntityId::parse(sequence)?,
                    model::EntityId::parse(track)?,
                );
                context.request(model::track_remove::COMMAND, json!(input))
            }
            Self::Enabled {
                context,
                track,
                enabled,
            } => context.request(
                "tracks.set_enabled",
                json!({"track_id":track,"enabled":enabled}),
            ),
            Self::Locked {
                context,
                track,
                locked,
            } => context.request(
                "tracks.set_locked",
                json!({"track_id":track,"locked":locked}),
            ),
            Self::Gain {
                context,
                track,
                centidb,
            } => {
                model::validate_track_gain(centidb)?;
                context.request(
                    "mixer.set_track_gain",
                    json!({"track_id":track,"gain_centidb":centidb}),
                )
            }
        }
    }
}

#[derive(Subcommand)]
pub enum History {
    Undo {
        #[command(flatten)]
        context: WriteContext,
    },
    Redo {
        #[command(flatten)]
        context: WriteContext,
    },
}
impl History {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Undo { context } => context.request("history.undo", json!({})),
            Self::Redo { context } => context.request("history.redo", json!({})),
        }
    }
}

#[cfg(test)]
pub(super) fn verify_move_destination() {
    #[derive(clap::Parser)]
    struct ClipCommand {
        #[command(subcommand)]
        edit: Clips,
    }
    use clap::Parser as _;
    let source = "00000000-0000-4000-8000-000000000001";
    let target = "00000000-0000-4000-8000-000000000002";
    let args = [
        "numera-wiz",
        "move",
        "--project",
        source,
        "--expected-revision",
        "4",
        "--clip",
        source,
        "--delta",
        "0",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "move-source",
    ];
    let legacy = ClipCommand::try_parse_from(args)
        .unwrap()
        .edit
        .prepare()
        .unwrap();
    assert!(legacy.params.get("target_track_id").is_none());
    let relocated = ClipCommand::try_parse_from(args.into_iter().chain(["--target-track", target]))
        .unwrap()
        .edit
        .prepare()
        .unwrap();
    assert_eq!(
        relocated.params,
        json!({"clip_ids":[source],"delta":{"num":"0","den":"1"},
        "collision":"reject","link_policy":"expand","target_track_id":target})
    );
    assert_eq!(
        relocated.project.unwrap().expected_revision.as_deref(),
        Some("4")
    );
    let middle = "00000000-0000-4000-8000-000000000003";
    let left_pair = format!("{source},{middle}");
    let right_pair = format!("{middle},{target}");
    let joins = ClipCommand::try_parse_from([
        "numera-wiz",
        "join-through-edits",
        "--project",
        source,
        "--expected-revision",
        "4",
        "--pair",
        right_pair.as_str(),
        "--pair",
        left_pair.as_str(),
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "join-two-cuts",
    ])
    .unwrap()
    .edit
    .prepare()
    .unwrap();
    assert_eq!(joins.command.id, nw_domain::projects::through_edits::JOIN);
    assert_eq!(
        joins.params,
        json!({"adjacent_clip_pairs":[
        {"left_id":middle,"right_id":target}, {"left_id":source,"right_id":middle}
    ],"attribute_equality_policy":"exact"})
    );
    let placement = [
        "numera-wiz",
        "place",
        "--project",
        source,
        "--expected-revision",
        "4",
        "--sequence",
        source,
        "--track",
        target,
        "--asset",
        source,
        "--stream-index",
        "0",
        "--source-start",
        "1/2",
        "--source-end",
        "3/2",
        "--sequence-start",
        "0",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "place-source",
    ];
    let original = ClipCommand::try_parse_from(placement)
        .unwrap()
        .edit
        .prepare()
        .unwrap();
    assert!(original.params.get("source_clock").is_none());
    let relative = ClipCommand::try_parse_from(placement.into_iter().chain(["--asset-relative"]))
        .unwrap()
        .edit
        .prepare()
        .unwrap();
    assert_eq!(relative.params["source_clock"], "asset_relative");
    assert_eq!(
        relative.params["source_range"],
        original.params["source_range"]
    );
    let first = json!({"stream_index":0,"track_id":target,"source_range":original.params["source_range"],"offset":{"num":"0","den":"1"}});
    let encoded = first.to_string();
    let patched = ClipCommand::try_parse_from([
        "numera-wiz",
        "place-patched",
        "--project",
        source,
        "--expected-revision",
        "4",
        "--sequence",
        source,
        "--asset",
        source,
        "--sequence-start",
        "0",
        "--collision",
        "insert",
        "--patch",
        encoded.as_str(),
        "--sync-track",
        source,
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "patch-source",
    ])
    .unwrap()
    .edit
    .prepare()
    .unwrap();
    assert_eq!(patched.command.id, "clips.place_patched");
    assert_eq!(patched.params["patches"], json!([first]));
    assert_eq!(patched.params["sync_track_ids"], json!([source]));
    let copied = ClipCommand::try_parse_from([
        "numera-wiz",
        "copy",
        "--project",
        source,
        "--sequence",
        source,
        "--clip",
        target,
        "--revision",
        "4",
    ])
    .unwrap()
    .edit
    .prepare()
    .unwrap();
    assert_eq!(copied.command.id, model::clipboard::COPY);
    assert_eq!(
        copied.params,
        json!({"sequence_id":source,"clip_ids":[target],"link_policy":"expand","revision":"4"})
    );
    let directory = tempfile::tempdir().unwrap();
    let clipboard = directory.path().join("copied-clips.json");
    let digest = "ab".repeat(32);
    let capture = json!({"schema_version":1,"project_id":source,"sequence_id":source,
        "source_revision":"4","clip_ids":[target],"linked_clip_ids":[target],"clipboard_digest":digest,
        "timeline_span":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}}});
    std::fs::write(
        &clipboard,
        serde_json::to_vec(&Response::success(&copied.request_id, capture)).unwrap(),
    )
    .unwrap();
    let pasted = ClipCommand::try_parse_from([
        "numera-wiz",
        "paste",
        "--project",
        source,
        "--expected-revision",
        "5",
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "paste-clip",
        "--clipboard",
        clipboard.to_str().unwrap(),
        "--at",
        "3/2",
    ])
    .unwrap()
    .edit
    .prepare()
    .unwrap();
    assert_eq!(pasted.command.id, model::clipboard::DUPLICATE);
    assert_eq!(
        pasted.params,
        json!({"sequence_id":source,"clip_ids":[target],"sequence_start":{"num":"3","den":"2"},
        "clipboard_digest":digest,"link_policy":"expand","collision":"reject"})
    );
    assert_eq!(
        pasted.project.unwrap().expected_revision.as_deref(),
        Some("5")
    );
    for (mode, argument, value) in [("set", "-9600", -9600), ("adjust", "12000", 12000)] {
        let gain = ClipCommand::try_parse_from([
            "numera-wiz",
            "gain",
            "--project",
            source,
            "--expected-revision",
            "5",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "audio-clip-gain",
            "--clip",
            target,
            "--clip",
            source,
            "--mode",
            mode,
            "--centidb",
            argument,
        ])
        .unwrap()
        .edit
        .prepare()
        .unwrap();
        assert_eq!(gain.command.id, model::clip_gain::COMMAND);
        assert_eq!(
            gain.params,
            json!({"clip_ids":[target,source],"mode":mode,"value_centidb":value})
        );
        assert_eq!(
            gain.project.unwrap().expected_revision.as_deref(),
            Some("5")
        );
        assert_eq!(gain.replay_scope.as_deref(), Some("retained-scope"));
        assert_eq!(gain.idempotency_key.as_deref(), Some("audio-clip-gain"));
    }
}
