//! Observe the same bounded cross-lane edit through each real machine adapter.
use super::{Adapter, Invocation, args, bounded, text};
use nw_domain::{
    projects::{Clip, clip_participation, hash, track_remove},
    time::Rational,
};
use serde_json::{Value, json, value::RawValue};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::Path,
};
use tokio_util::sync::CancellationToken;

const FRAME_RATE: i64 = 25;
const MOVE_TICKS: i64 = 50;
const SOURCE_SECONDS: i64 = 4;
const SOLID_RGBA: [f64; 4] = [0.2, 0.4, 0.8, 1.0];
const VARIANT: &str = "clips.move/unlinked-solid-cross-lane-and-undo";

fn time(seconds: i64) -> Value {
    json!(Rational::new(seconds, 1).unwrap())
}

fn source_interval() -> Value {
    json!({"start":time(0),"end":time(SOURCE_SECONDS)})
}

fn settings() -> Value {
    json!({"width":1920,"height":1080,"frame_rate":time(FRAME_RATE),"sample_rate":48000,"audio_layout":"stereo"})
}

fn solid() -> Value {
    json!({"kind":"solid_color","duration":time(SOURCE_SECONDS),"rgba":SOLID_RGBA})
}

fn delta() -> Rational {
    Rational::new(MOVE_TICKS, FRAME_RATE).unwrap()
}

struct Journey<'a> {
    adapter: Adapter<'a>,
    surface: &'static str,
    scope: String,
    snapshot: Option<String>,
}

impl Journey<'_> {
    async fn write(
        &self,
        command: &'static str,
        key: &str,
        params: Value,
        cli_args: Vec<String>,
        project: Option<(&str, u64)>,
    ) -> (Value, Value) {
        let identity = format!("track-lane-{}-{key}", self.surface);
        let request =
            Invocation::scoped_write(command, params, cli_args, &self.scope, &identity, project);
        let response = self.adapter.invoke(&request).await;
        let result = &response["result"];
        let receipt = text(&response, "receipt_id");
        let revision = text(result, "revision");
        if let Some((id, base)) = project {
            assert_eq!(result["project_id"], id);
            assert_eq!(result["base_revision"], base.to_string());
            assert_eq!(revision, (base + 1).to_string());
            assert!(result.get("no_change").is_none());
            text(result, "operation_id");
        } else {
            assert_eq!(revision, "0");
        }
        // Retain the command and accepted response without replay scopes or credentials.
        let evidence = json!({
            "command": request.command,
            "params": request.params,
            "request_id": response["request_id"],
            "project_id": result["project_id"],
            "base_revision": result["base_revision"],
            "revision": revision,
            "receipt_id": receipt,
            "operation_id": result["operation_id"]
        });
        (result.clone(), evidence)
    }

    async fn read(
        &mut self,
        project: &str,
        revision: u64,
        command: &'static str,
        params: Value,
        cli_args: Vec<String>,
    ) -> Value {
        let request = Invocation::project_projection(
            command,
            params,
            cli_args,
            project,
            revision,
            self.snapshot.take(),
        );
        let response = self.adapter.invoke(&request).await;
        assert!(response.get("receipt_id").is_none_or(Value::is_null));
        let result = &response["result"];
        assert_eq!(result["project_revision"], revision.to_string());
        self.snapshot = Some(text(result, "snapshot_id"));
        result.clone()
    }

    async fn entity(&mut self, project: &str, revision: u64, id: &str) -> Value {
        let projected = self
            .read(
                project,
                revision,
                "projects.inspect",
                json!({"projection":"entity","entity_id":id}),
                args(&[
                    "projects",
                    "inspect",
                    "--projection",
                    "entity",
                    "--entity",
                    id,
                ]),
            )
            .await;
        assert_eq!(projected["entity"]["id"], id);
        projected["entity"].clone()
    }
}

struct LaneCase {
    project: String,
    sequence: String,
    tracks: [String; 2],
    source: String,
    clip: String,
}

struct Checkpoint {
    clip: Value,
    source: Value,
    viewport: Value,
    revision: u64,
}

impl LaneCase {
    async fn checkpoint(&self, journey: &mut Journey<'_>, revision: u64) -> Checkpoint {
        let clip = journey.entity(&self.project, revision, &self.clip).await;
        let source = journey.entity(&self.project, revision, &self.source).await;
        let viewport = journey
            .read(
                &self.project,
                revision,
                "sequences.inspect",
                json!({"sequence_id":self.sequence,"projection":"viewport","track_ids":self.tracks,
                "range":{"start":time(0),"end":time(8)}}),
                args(&[
                    "sequences",
                    "inspect",
                    "--sequence",
                    &self.sequence,
                    "--projection",
                    "viewport",
                    "--track",
                    &self.tracks[0],
                    "--track",
                    &self.tracks[1],
                    "--start",
                    "0/1",
                    "--end",
                    "8/1",
                    "--limit",
                    "128",
                ]),
            )
            .await;
        assert!(viewport["next_cursor"].is_null());
        assert_eq!(viewport["count_accuracy"], "exact");
        let rows = viewport["items"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        for field in ["id", "track_id", "source_id", "sequence_start", "duration"] {
            assert_eq!(rows[0][field], clip[field]);
        }
        Checkpoint {
            clip,
            source,
            viewport: viewport["items"].clone(),
            revision,
        }
    }

    fn geometry(&self, checkpoint: &Checkpoint) -> Value {
        let clip = &checkpoint.clip;
        let lane = self
            .tracks
            .iter()
            .position(|id| clip["track_id"] == id.as_str())
            .unwrap();
        let start: Rational = serde_json::from_value(clip["sequence_start"].clone()).unwrap();
        let tick =
            nw_domain::projects::grid_tick(start, Rational::new(FRAME_RATE, 1).unwrap()).unwrap();
        json!({
            "revision":checkpoint.revision, "lane":lane, "start_tick":tick, "start":clip["sequence_start"],
            "duration":clip["duration"], "source_range":clip["source_range"],
            "link_group_id":clip["link_group_id"], "viewport_rows":checkpoint.viewport.as_array().unwrap().len(),
            "source_kind":checkpoint.source["source_kind"],"source_duration":checkpoint.source["duration"],
            "source_rgba":checkpoint.source["rgba"]
        })
    }
}

fn typed_clip_json(entity: &Value) -> String {
    let payload: Clip = serde_json::from_value(entity.clone()).unwrap();
    serde_json::to_string(&payload).unwrap()
}

fn updated_clip_payload_sha256(entity: &Value) -> String {
    let fields: BTreeMap<String, Box<RawValue>> =
        serde_json::from_str(&typed_clip_json(entity)).unwrap();
    hash(&serde_json::to_vec(&fields).unwrap())
}

async fn setup(journey: &Journey<'_>) -> LaneCase {
    let name = format!("Track lane {}", journey.surface);
    let (created, _) = journey
        .write(
            "projects.create",
            "create",
            json!({"name":name}),
            args(&["projects", "create", "--name", &name]),
            None,
        )
        .await;
    let project = text(&created, "project_id");
    let (sequence, _) = journey
        .write(
            "sequences.create",
            "sequence",
            json!({"name":"Track lane","settings":settings(),
            "tracks":[{"kind":"video","name":"Original"},{"kind":"video","name":"Target"}]}),
            args(&[
                "sequences",
                "create",
                "--name",
                "Track lane",
                "--width",
                "1920",
                "--height",
                "1080",
                "--frame-rate",
                "25/1",
                "--sample-rate",
                "48000",
                "--audio-layout",
                "stereo",
                "--video-track",
                "Original",
                "--video-track",
                "Target",
            ]),
            Some((&project, 0)),
        )
        .await;
    let sequence = &sequence["created"];
    let sequence_id = text(sequence, "sequence_id");
    let tracks = sequence["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    assert!(tracks.iter().all(|track| track["kind"] == "video"));
    let tracks = [text(&tracks[0], "id"), text(&tracks[1], "id")];
    assert_ne!(tracks[0], tracks[1]);
    let (placed, _) = journey
        .write(
            "clips.place",
            "place",
            json!({"sequence_id":sequence_id,"track_id":tracks[0],"source":solid(),
            "source_range":source_interval(),"sequence_start":time(0),"collision":"reject"}),
            args(&[
                "clips",
                "place",
                "--sequence",
                &sequence_id,
                "--track",
                &tracks[0],
                "--rgba",
                "0.2,0.4,0.8,1",
                "--source-duration",
                "4/1",
                "--source-start",
                "0/1",
                "--source-end",
                "4/1",
                "--sequence-start",
                "0/1",
            ]),
            Some((&project, 1)),
        )
        .await;
    let placed = &placed["created"];
    let clips = placed["clip_ids"].as_array().unwrap();
    assert_eq!(clips.len(), 1);
    LaneCase {
        project,
        sequence: sequence_id,
        tracks,
        source: text(placed, "source_id"),
        clip: clips[0].as_str().unwrap().to_owned(),
    }
}

pub(super) async fn run(adapter: Adapter<'_>, surface: &'static str) -> Value {
    let scope = adapter.scope(surface).await;
    let mut journey = Journey {
        adapter,
        surface,
        scope,
        snapshot: None,
    };
    let case = setup(&journey).await;
    let sequence = journey
        .read(
            &case.project,
            2,
            "sequences.inspect",
            json!({"sequence_id":case.sequence,"projection":"entity"}),
            args(&[
                "sequences",
                "inspect",
                "--sequence",
                &case.sequence,
                "--projection",
                "entity",
            ]),
        )
        .await;
    assert_eq!(sequence["entity"]["settings"], settings());
    assert_eq!(sequence["entity"]["track_count"], 2);

    let before = case.checkpoint(&mut journey, 2).await;
    assert_eq!(before.clip["sequence_id"], case.sequence);
    assert_eq!(before.clip["source_id"], case.source);
    assert_eq!(before.clip["source_range"], source_interval());
    assert_eq!(before.clip["duration"], time(SOURCE_SECONDS));
    assert_eq!(before.clip["sequence_start"], time(0));
    assert_eq!(before.clip.get("link_group_id"), Some(&Value::Null));
    assert_eq!(before.source["source_kind"], "solid_color");
    assert_eq!(before.source["rgba"], json!(SOLID_RGBA));
    assert_eq!(before.source["duration"], time(SOURCE_SECONDS));
    text(&before.clip, "occurrence_id");
    assert_eq!(
        before.clip["payload_sha256"],
        hash(typed_clip_json(&before.clip).as_bytes())
    );

    let (_, moved_receipt) = journey
        .write(
            "clips.move",
            "move",
            json!({"clip_ids":[case.clip],"target_track_id":case.tracks[1],"delta":delta(),
            "collision":"reject","link_policy":"expand"}),
            args(&[
                "clips",
                "move",
                "--clip",
                &case.clip,
                "--target-track",
                &case.tracks[1],
                "--delta",
                "50/25",
            ]),
            Some((&case.project, 2)),
        )
        .await;
    let moved = case.checkpoint(&mut journey, 3).await;
    assert_eq!(moved.clip["sequence_start"], json!(delta()));
    assert_eq!(moved.source, before.source);

    let mut expected = before.clip.clone();
    for key in ["track_id", "owner_id"] {
        assert_eq!(before.clip[key], case.tracks[0]);
        expected[key] = json!(case.tracks[1]);
    }
    let owner = expected["references"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|reference| reference["role"] == "ownership")
        .unwrap();
    assert_eq!(owner["target"], case.tracks[0]);
    owner["target"] = json!(case.tracks[1]);
    expected["sequence_start"] = json!(delta());
    expected["payload_sha256"] = json!(updated_clip_payload_sha256(&expected));
    assert_ne!(before.clip["payload_sha256"], expected["payload_sha256"]);
    assert_eq!(moved.clip, expected);

    let (_, undo_receipt) = journey
        .write(
            "history.undo",
            "undo",
            json!({}),
            args(&["history", "undo"]),
            Some((&case.project, 3)),
        )
        .await;
    let restored = case.checkpoint(&mut journey, 4).await;
    assert_eq!(restored.clip, before.clip);
    assert_eq!(restored.source, before.source);
    assert_eq!(restored.viewport, before.viewport);

    verify_track_removal(&case, &mut journey, &restored).await;
    verify_clip_participation(&case, &mut journey, &restored.clip, restored.revision + 2).await;

    let geometry = [
        case.geometry(&before),
        case.geometry(&moved),
        case.geometry(&restored),
    ];
    assert_eq!(
        geometry
            .each_ref()
            .map(|fact| fact["lane"].as_u64().unwrap()),
        [0, 1, 0]
    );
    assert_eq!(
        geometry
            .each_ref()
            .map(|fact| fact["start_tick"].as_i64().unwrap()),
        [0, MOVE_TICKS, 0]
    );
    json!({"surface":surface,"sequence_id":case.sequence,"clip_id":case.clip,"source_id":case.source,
        "track_ids":case.tracks,"observed_geometry":geometry,"mutations":[moved_receipt,undo_receipt]})
}

async fn track_page(case: &LaneCase, journey: &mut Journey<'_>, revision: u64) -> Value {
    journey
        .read(
            &case.project,
            revision,
            "sequences.inspect",
            json!({"sequence_id":case.sequence,"projection":"track_page"}),
            args(&[
                "sequences",
                "inspect",
                "--sequence",
                &case.sequence,
                "--projection",
                "track_page",
            ]),
        )
        .await
}

async fn verify_track_removal(case: &LaneCase, journey: &mut Journey<'_>, before: &Checkpoint) {
    let empty = &case.tracks[1];
    let original_tracks = track_page(case, journey, before.revision).await;
    let (removed, _) = journey
        .write(
            track_remove::COMMAND,
            "remove-empty",
            json!({"sequence_id":case.sequence,"track_ids":[empty],
                "content_policy":"require_empty","reroute_policy":"reject_dependents"}),
            args(&["tracks", "remove", empty, "--sequence", &case.sequence]),
            Some((&case.project, before.revision)),
        )
        .await;
    let changed: BTreeSet<String> = serde_json::from_value(removed["changed_ids"].clone()).unwrap();
    assert_eq!(
        changed,
        BTreeSet::from([case.sequence.clone(), empty.clone()])
    );
    let revision = before.revision + 1;
    let tracks = track_page(case, journey, revision).await;
    assert_eq!(tracks["total_count"], 1);
    let rows = tracks["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], case.tracks[0]);
    assert_eq!(rows[0]["order"], 0);
    assert_eq!(rows[0]["kind"], "video");
    assert_eq!(
        journey.entity(&case.project, revision, &case.clip).await,
        before.clip
    );
    assert_eq!(
        journey.entity(&case.project, revision, &case.source).await,
        before.source
    );

    journey
        .write(
            "history.undo",
            "undo-remove-empty",
            json!({}),
            args(&["history", "undo"]),
            Some((&case.project, revision)),
        )
        .await;
    let restored = case.checkpoint(journey, revision + 1).await;
    let restored_tracks = track_page(case, journey, revision + 1).await;
    assert_eq!(
        restored_tracks["total_count"],
        original_tracks["total_count"]
    );
    assert_eq!(restored_tracks["items"], original_tracks["items"]);
    assert_eq!(restored.clip, before.clip);
    assert_eq!(restored.source, before.source);
    assert_eq!(restored.viewport, before.viewport);
}

async fn verify_clip_participation(
    case: &LaneCase,
    journey: &mut Journey<'_>,
    original: &Value,
    revision: u64,
) {
    assert_eq!(original["enabled"], true);
    let mut disabled = original.clone();
    disabled["enabled"] = json!(false);
    for (offset, (step, enabled, cli, expected)) in [
        ("disable", json!(false), "false", &disabled),
        ("toggle", json!("toggle_each"), "toggle-each", original),
    ]
    .into_iter()
    .enumerate()
    {
        let base = revision + offset as u64;
        let (result, _) = journey
            .write(
                clip_participation::COMMAND,
                step,
                json!({"clip_ids":[case.clip,case.clip],"enabled":enabled,"link_policy":"expand"}),
                args(&[
                    "clips",
                    "update",
                    "--clip",
                    &case.clip,
                    "--clip",
                    &case.clip,
                    "--enabled",
                    cli,
                ]),
                Some((&case.project, base)),
            )
            .await;
        assert_eq!(result["changed_ids"], json!([case.clip]));
        assert_eq!(
            &journey.entity(&case.project, base + 1, &case.clip).await,
            expected
        );
    }
}

pub(super) fn retain(observations: [Value; 3]) {
    let mut receipts = BTreeSet::new();
    let mut requests = BTreeSet::new();
    let mut projects = BTreeSet::new();
    let mut operations = BTreeSet::new();
    for (row, surface) in observations.iter().zip(["cli", "stdio-mcp", "http-mcp"]) {
        assert_eq!(row["surface"], surface);
        assert_eq!(
            row["observed_geometry"],
            observations[0]["observed_geometry"]
        );
        let mutations = row["mutations"].as_array().unwrap();
        assert_eq!(mutations.len(), 2);
        assert_eq!(mutations[0]["project_id"], mutations[1]["project_id"]);
        assert_eq!(mutations[0]["command"], "clips.move");
        assert_eq!(mutations[0]["params"]["clip_ids"], json!([row["clip_id"]]));
        assert_eq!(
            mutations[0]["params"]["target_track_id"],
            row["track_ids"][1]
        );
        assert_eq!(mutations[0]["params"]["delta"], json!(delta()));
        assert_eq!(mutations[1]["command"], "history.undo");
        assert_eq!(mutations[1]["params"], json!({}));
        assert!(projects.insert(text(&mutations[0], "project_id")));
        for mutation in mutations {
            assert!(requests.insert(text(mutation, "request_id")));
            assert!(receipts.insert(text(mutation, "receipt_id")));
            assert!(operations.insert(text(mutation, "operation_id")));
        }
    }
    let Some(destination) = std::env::var_os("NW_TRACK_LANE_MACHINE_EVIDENCE") else {
        return;
    };
    assert_eq!(std::env::consts::OS, "linux");
    assert_eq!(std::env::consts::ARCH, "x86_64");
    let source_sha = std::env::var("NW_SOURCE_SHA").unwrap();
    assert!(
        source_sha.len() == 40
            && source_sha
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    let ci_run = std::env::var("GITHUB_RUN_ID").unwrap();
    assert!(ci_run.parse::<u64>().is_ok_and(|id| id > 0));
    let ci_attempt = std::env::var("GITHUB_RUN_ATTEMPT")
        .unwrap()
        .parse::<u32>()
        .unwrap();
    assert!(ci_attempt > 0);
    let executable = nw_platform::files::identity(
        Path::new(env!("CARGO_BIN_EXE_numera-wiz")),
        &CancellationToken::new(),
    )
    .unwrap();
    let fixture = json!({
        "settings":settings(),"video_lanes":["Original","Target"],"source":solid(),
        "sequence_start":time(0),"source_range":source_interval(),
        "move":{"source_lane":0,"target_lane":1,"delta":delta(),"delta_ticks":MOVE_TICKS,"collision":"reject","link_policy":"expand"},
        "undo":true
    });
    let report = json!({
        "schema_version":1,"scope":"partial_machine_track_lanes","release_qualified":false,
        "source_sha":source_sha,"rust_ci_run":ci_run,"rust_ci_attempt":ci_attempt,
        "platform":"linux-x64","executable_sha256":executable.sha256,
        "subject_id":"CD19","related_source_obligation":"C:filmcraft:timeline.move","variant":VARIANT,
        "fixture":fixture,"fixture_sha256":hash(&serde_json::to_vec(&fixture).unwrap()),
        "access":{"profile":"topology","mode":"operate","owned_object_access":true,"file_roots":[]},
        "observations":observations
    });
    bounded(&report);
    let destination = Path::new(&destination);
    let mut temporary = tempfile::NamedTempFile::new_in(destination.parent().unwrap()).unwrap();
    serde_json::to_writer_pretty(temporary.as_file_mut(), &report).unwrap();
    temporary.write_all(b"\n").unwrap();
    temporary.as_file().sync_all().unwrap();
    temporary.persist_noclobber(destination).unwrap();
}
