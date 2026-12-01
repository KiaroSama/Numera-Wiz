//! Exercise topology edits, retained responses and every checkpoint projection.
use super::{Adapter, Invocation, args, flag, schema_validation, text};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn rational(num: u64) -> Value {
    json!({"num":num.to_string(),"den":"1"})
}
fn sorted(values: &[String]) -> Value {
    let mut values = values.to_vec();
    values.sort();
    assert_eq!(values.iter().collect::<BTreeSet<_>>().len(), values.len());
    json!(values)
}

struct Journey<'a, 'b> {
    conformance: &'b mut schema_validation::Batch,
    case_base: u16,
    initial_projections: u16,
    adapter: Adapter<'a>,
    tag: &'static str,
    scope: String,
    accepted: Vec<(Invocation, Value)>,
    receipts: BTreeSet<String>,
    request_ids: BTreeSet<String>,
    snapshot: Option<String>,
}
impl Journey<'_, '_> {
    async fn write(
        &mut self,
        step: &str,
        command: &'static str,
        params: Value,
        mut cli_args: Vec<String>,
        project: Option<(&str, u64)>,
    ) -> Value {
        let identity = format!("topology-{}-{step}", self.tag);
        assert!(
            self.request_ids.insert(identity.clone()),
            "Fresh topology request identity reused"
        );
        let mut context =
            json!({"request_id":identity,"replay_scope":self.scope,"idempotency_key":identity});
        let mut selected = args(&["--access-profile", "topology"]);
        selected.append(&mut cli_args);
        if let Some((id, base)) = project {
            context["project"] = json!({"id":id,"expected_revision":base.to_string()});
            flag(&mut selected, "--project", id);
            flag(&mut selected, "--expected-revision", &base.to_string());
        }
        flag(&mut selected, "--replay-scope", &self.scope);
        flag(&mut selected, "--idempotency-key", &identity);
        flag(&mut selected, "--request-id", &identity);
        let saved = Invocation::new(command, params, context, selected);
        let response = self.conformance.capture(
            self.case_base + self.accepted.len() as u16 + 1,
            command,
            self.adapter.invoke(&saved).await,
        );
        assert!(
            self.receipts.insert(text(&response, "receipt_id")),
            "Fresh topology receipt reused"
        );
        let result = response["result"].clone();
        if let Some((id, base)) = project {
            assert_eq!(result["project_id"], id);
            assert_eq!(result["base_revision"], base.to_string());
            assert_eq!(result["revision"], (base + 1).to_string());
            assert!(
                result.get("no_change").is_none(),
                "Durable topology edit must advance"
            );
            assert!(!text(&result, "operation_id").is_empty());
        } else {
            assert_eq!(result["revision"], "0");
            assert_eq!(
                result["history"],
                json!({"can_undo":false,"can_redo":false})
            );
        }
        self.accepted.push((saved, response));
        result
    }
    async fn projection(
        &mut self,
        project: &str,
        revision: u64,
        command: &'static str,
        mut params: Value,
        mut cli_args: Vec<String>,
    ) -> Value {
        // Match the real typed query lowering, including its optional defaults.
        let fields = params.as_object_mut().unwrap();
        fields.entry("limit").or_insert(json!(128));
        fields.entry("cursor").or_insert(Value::Null);
        if command == "projects.inspect" {
            fields.entry("entity_id").or_insert(Value::Null);
            fields.entry("bin_id").or_insert(Value::Null);
        } else {
            fields.entry("track_ids").or_insert(json!([]));
            fields.entry("range").or_insert(Value::Null);
        }
        params["revision"] = json!(revision.to_string());
        flag(&mut cli_args, "--project", project);
        flag(&mut cli_args, "--revision", &revision.to_string());
        if let Some(snapshot) = self.snapshot.take() {
            params["replace_snapshot"] = json!(snapshot);
            flag(&mut cli_args, "--replace-snapshot", &snapshot);
        }
        let mut selected = args(&["--access-profile", "topology"]);
        selected.append(&mut cli_args);
        // A query's expected_revision is absent (never JSON null).
        let context = json!({"project":{"id":project}});
        assert!(context["project"].get("expected_revision").is_none());
        let response = self
            .adapter
            .invoke(&Invocation::new(command, params, context, selected))
            .await;
        // Select the complete first checkpoint explicitly; later checkpoints retain their
        // original equality oracles without creating unbounded repeated observations.
        if revision == 3 {
            self.conformance.observe(
                self.case_base + 20 + self.initial_projections,
                command,
                &response,
            );
            self.initial_projections += 1;
        }
        assert!(response.get("receipt_id").is_none_or(Value::is_null));
        let result = response["result"].clone();
        assert_eq!(result["project_revision"], revision.to_string());
        self.snapshot = Some(text(&result, "snapshot_id"));
        result
    }
    async fn replay(&self) {
        assert_eq!(self.accepted.len(), 9);
        for (saved, accepted) in &self.accepted {
            // All original bases are stale now. No rebase, new scope, key or ID.
            let retry = self.adapter.invoke(saved).await;
            for field in ["ok", "request_id", "receipt_id", "result"] {
                assert_eq!(
                    retry.get(field),
                    accepted.get(field),
                    "Topology retained mutation field {field} differs for {}",
                    saved.command
                );
            }
            assert_eq!(&retry, accepted, "Topology full canonical replay differs");
        }
    }
    async fn retire(&mut self) {
        let snapshot = self.snapshot.take().expect("Final topology project ticket");
        let mut cli_args = args(&[
            "--access-profile",
            "topology",
            "projects",
            "list",
            "--limit",
            "64",
        ]);
        flag(&mut cli_args, "--replace-snapshot", &snapshot);
        let response = self
            .adapter
            .invoke(&Invocation::new(
                "projects.list",
                json!({"limit":64,"cursor":null,"replace_snapshot":snapshot}),
                json!({}),
                cli_args,
            ))
            .await;
        self.conformance
            .observe(self.case_base + 40, "projects.list", &response);
        assert!(response.get("receipt_id").is_none_or(Value::is_null));
        assert_eq!(response["result"]["projection"], "projects.summary.v1");
        assert!(
            response["result"]["next_cursor"].is_null(),
            "Finite topology catalog must fit one page"
        );
    }
}

struct Project {
    id: String,
    bin: String,
    sequence: String,
    tracks: [String; 2],
    sources: [String; 2],
    clips: [String; 2],
}
impl Project {
    fn entities(&self) -> Vec<String> {
        vec![
            self.bin.clone(),
            self.sequence.clone(),
            self.tracks[0].clone(),
            self.tracks[1].clone(),
            self.sources[0].clone(),
            self.sources[1].clone(),
            self.clips[0].clone(),
            self.clips[1].clone(),
        ]
    }
}
struct Facts {
    clips: [Value; 2],
    nonclips: BTreeMap<String, Value>,
}
fn clip_facts(mut entity: Value) -> Value {
    let fields = entity.as_object_mut().expect("Projected clip object");
    // Hash changes with the two independently asserted mutable payload fields.
    for field in ["payload_sha256", "link_group_id", "sequence_start"] {
        fields.remove(field);
    }
    entity
}
async fn checkpoint(
    journey: &mut Journey<'_, '_>,
    project: &Project,
    revision: u64,
    group: Option<&str>,
    baseline: Option<&Facts>,
) -> Facts {
    let summary = journey
        .projection(
            &project.id,
            revision,
            "projects.inspect",
            json!({"projection":"summary"}),
            args(&["projects", "inspect", "--projection", "summary"]),
        )
        .await;
    assert_eq!(summary["project_id"], project.id);
    assert_eq!(summary["root_bin_id"], project.bin);
    assert_eq!(summary["name"], format!("Topology {}", journey.tag));
    assert_eq!(summary["entity_count"], 8);
    assert_eq!(summary["sequence_count"], 1);
    assert_eq!(summary["schema_major"], 1);
    assert_eq!(summary["envelope_version"], 1);
    assert_eq!(summary["compatibility"], "supported");
    assert_eq!(summary["history"]["can_undo"], true);
    assert_eq!(summary["history"]["can_redo"], revision == 7);
    let mut entities = BTreeMap::new();
    assert_eq!(project.entities().iter().collect::<BTreeSet<_>>().len(), 8);
    for id in project.entities() {
        let result = journey
            .projection(
                &project.id,
                revision,
                "projects.inspect",
                json!({"projection":"entity","entity_id":id}),
                args(&[
                    "projects",
                    "inspect",
                    "--projection",
                    "entity",
                    "--entity",
                    &id,
                ]),
            )
            .await;
        assert_eq!(result["entity"]["id"], id);
        entities.insert(id, result["entity"].clone());
    }
    if let Some(group) = group {
        assert!(
            !entities.contains_key(group),
            "The opaque group is not a ninth entity"
        );
        assert!(!group.is_empty());
    }
    assert_eq!(entities[&project.bin]["kind"], "bin");
    let sequence = &entities[&project.sequence];
    assert_eq!(sequence["kind"], "sequence");
    assert_eq!(
        sequence["settings"],
        json!({"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"})
    );
    assert_eq!(sequence["track_count"], 2);
    let mut clips = [Value::Null, Value::Null];
    for (index, clip_slot) in clips.iter_mut().enumerate() {
        let track = &entities[&project.tracks[index]];
        assert_eq!(track["kind"], "video");
        assert_eq!(track["sequence_id"], project.sequence);
        assert_eq!(track["grid"], rational(4));
        assert_eq!(track["clip_count"], 1);
        let source = &entities[&project.sources[index]];
        assert_eq!(source["kind"], "source_binding");
        assert_eq!(source["source_kind"], "solid_color");
        assert_eq!(source["duration"], rational(4));
        assert_eq!(
            source["rgba"],
            if index == 0 {
                json!([0.0, 0.0, 0.0, 1.0])
            } else {
                json!([1.0, 0.0, 0.0, 1.0])
            }
        );
        let clip = &entities[&project.clips[index]];
        assert_eq!(clip["kind"], "clip");
        assert_eq!(clip["sequence_id"], project.sequence);
        assert_eq!(clip["track_id"], project.tracks[index]);
        assert_eq!(clip["source_id"], project.sources[index]);
        assert!(!text(clip, "occurrence_id").is_empty());
        assert_eq!(clip["duration"], rational(if index == 0 { 4 } else { 2 }));
        assert_eq!(
            clip["source_range"],
            json!({"start":rational(index as u64),"end":rational(if index == 0 {4} else {3})})
        );
        assert_eq!(
            clip["sequence_start"],
            rational(index as u64 + if revision >= 5 { 2 } else { 0 })
        );
        // Missing key must fail; Value indexing alone would turn it into null.
        assert_eq!(
            clip.get("link_group_id"),
            Some(&json!(group)),
            "Supported clip must explicitly project its persisted group"
        );
        if let Some(group) = group {
            assert_ne!(text(clip, "occurrence_id"), group);
        }
        *clip_slot = clip.clone();
        if let Some(baseline) = baseline {
            assert_eq!(
                clip_facts(clip.clone()),
                clip_facts(baseline.clips[index].clone())
            );
        }
    }
    assert_ne!(
        text(&entities[&project.clips[0]], "occurrence_id"),
        text(&entities[&project.clips[1]], "occurrence_id")
    );
    let tracks = journey
        .projection(
            &project.id,
            revision,
            "sequences.inspect",
            json!({"sequence_id":project.sequence,"projection":"track_page","limit":128}),
            args(&[
                "sequences",
                "inspect",
                "--sequence",
                &project.sequence,
                "--projection",
                "track_page",
                "--limit",
                "128",
            ]),
        )
        .await;
    assert!(tracks["next_cursor"].is_null());
    let rows = tracks["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        sorted(&rows.iter().map(|row| text(row, "id")).collect::<Vec<_>>()),
        sorted(&project.tracks)
    );
    assert!(rows.iter().all(|row| row["clip_count"] == 1));
    let viewport = journey.projection(&project.id, revision, "sequences.inspect",
        json!({"sequence_id":project.sequence,"projection":"viewport","track_ids":project.tracks,"range":{"start":rational(0),"end":rational(8)},"limit":128}),
        args(&["sequences", "inspect", "--sequence", &project.sequence, "--projection", "viewport", "--track", &project.tracks[0], "--track", &project.tracks[1], "--start", "0/1", "--end", "8/1", "--limit", "128"])).await;
    assert!(viewport["next_cursor"].is_null());
    let rows = viewport["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        sorted(&rows.iter().map(|row| text(row, "id")).collect::<Vec<_>>()),
        sorted(&project.clips)
    );
    for (index, clip_id) in project.clips.iter().enumerate() {
        let row = rows
            .iter()
            .find(|row| row["id"].as_str() == Some(clip_id.as_str()))
            .unwrap();
        assert_eq!(row["track_id"], project.tracks[index]);
        assert_eq!(row["source_id"], project.sources[index]);
        assert_eq!(
            row["sequence_start"],
            entities[&project.clips[index]]["sequence_start"]
        );
        assert_eq!(row["duration"], entities[&project.clips[index]]["duration"]);
    }
    for id in &project.clips {
        entities.remove(id);
    }
    if let Some(baseline) = baseline {
        assert_eq!(entities, baseline.nonclips);
    }
    Facts {
        clips,
        nonclips: entities,
    }
}

pub(super) async fn journey(
    adapter: Adapter<'_>,
    tag: &'static str,
    conformance: &mut schema_validation::Batch,
    case_base: u16,
    extra_receipts: &mut BTreeSet<String>,
) -> BTreeSet<String> {
    let scope = adapter.scope(tag).await;
    let mut journey = Journey {
        conformance,
        case_base,
        initial_projections: 0,
        adapter,
        tag,
        scope,
        accepted: Vec::new(),
        receipts: BTreeSet::new(),
        request_ids: BTreeSet::new(),
        snapshot: None,
    };
    let name = format!("Topology {tag}");
    let created = journey
        .write(
            "create",
            "projects.create",
            json!({"name":name}),
            args(&["projects", "create", "--name", &name]),
            None,
        )
        .await;
    let id = text(&created, "project_id");
    let bin = text(&created, "root_bin_id");
    let sequence = journey.write("sequence", "sequences.create",
        json!({"name":"Sequence","settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"A"},{"kind":"video","name":"B"}]}),
        args(&["sequences", "create", "--name", "Sequence", "--width", "64", "--height", "48", "--frame-rate", "4/1", "--sample-rate", "48000", "--audio-layout", "stereo", "--video-track", "A", "--video-track", "B"]), Some((&id, 0))).await;
    let sequence_id = text(&sequence["created"], "sequence_id");
    let rows = sequence["created"]["tracks"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let tracks = [text(&rows[0], "id"), text(&rows[1], "id")];
    assert_eq!(
        sequence["created"],
        json!({"sequence_id":sequence_id,"tracks":[{"id":tracks[0],"kind":"video"},{"id":tracks[1],"kind":"video"}]})
    );
    assert_eq!(
        sequence["changed_ids"],
        sorted(&[
            bin.clone(),
            sequence_id.clone(),
            tracks[0].clone(),
            tracks[1].clone()
        ])
    );
    let mut sources = [String::new(), String::new()];
    let mut clips = [String::new(), String::new()];
    for (index, track) in tracks.iter().enumerate() {
        let rgba = if index == 0 {
            json!([0.0, 0.0, 0.0, 1.0])
        } else {
            json!([1.0, 0.0, 0.0, 1.0])
        };
        let placed = journey.write(if index == 0 {"place-a"} else {"place-b"}, "clips.place",
            json!({"sequence_id":sequence_id,"track_id":track,"source":{"kind":"solid_color","rgba":rgba,"duration":rational(4)},"source_range":{"start":rational(index as u64),"end":rational(if index == 0 {4} else {3})},"sequence_start":rational(index as u64),"collision":"reject"}),
            args(&["clips", "place", "--sequence", &sequence_id, "--track", track, "--rgba", if index == 0 {"0,0,0,1"} else {"1,0,0,1"}, "--source-duration", "4/1", "--source-start", if index == 0 {"0/1"} else {"1/1"}, "--source-end", if index == 0 {"4/1"} else {"3/1"}, "--sequence-start", if index == 0 {"0/1"} else {"1/1"}]), Some((&id, index as u64 + 1))).await;
        sources[index] = text(&placed["created"], "source_id");
        let placed_ids = placed["created"]["clip_ids"].as_array().unwrap();
        assert_eq!(placed_ids.len(), 1);
        clips[index] = placed_ids[0].as_str().unwrap().to_owned();
        assert_eq!(
            placed["created"],
            json!({"source_id":sources[index],"clip_ids":[clips[index]]})
        );
        assert_eq!(
            placed["changed_ids"],
            sorted(&[
                bin.clone(),
                track.clone(),
                sources[index].clone(),
                clips[index].clone()
            ])
        );
    }
    let project = Project {
        id,
        bin,
        sequence: sequence_id,
        tracks,
        sources,
        clips,
    };
    let baseline = checkpoint(&mut journey, &project, 3, None, None).await;
    if tag.starts_with("http")
        && let Adapter::Sdk(client) = &journey.adapter
    {
        let params = json!({
            "kind":"still","target":{"kind":"timeline_frame","project_id":project.id,
                "sequence_id":project.sequence,"revision":"3","at":rational(1)},
            "frame_selection":"exact_sequence_grid","source_policy":"original_required",
            "display_profile":"timeline_monitor_rgba8","fit":"contain","encoding":{"format":"png"},
            "delivery":"inline"
        });
        let still = client
            .call_tool(
                CallToolRequestParams::new("previews.observe")
                    .with_arguments(rmcp::object!({"params":params})),
            )
            .await
            .unwrap();
        let still = serde_json::to_value(still).unwrap();
        assert_eq!(still["structuredContent"]["ok"], true, "{still}");
        let image = &still["content"][0];
        let metadata = &still["structuredContent"]["result"];
        assert_eq!(image["type"], "image");
        assert_eq!(image["mimeType"], "image/png");
        let png = STANDARD.decode(image["data"].as_str().unwrap()).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(metadata["encoded_byte_count"], png.len());
        assert_eq!(metadata["encoded_sha256"], nw_domain::projects::hash(&png));
        assert_eq!(metadata["timeline"]["origin"]["clip_id"], project.clips[1]);
        assert_eq!(metadata["timeline"]["origin"]["kind"], "solid_color");
        assert!(metadata["source_sha256"].is_null());
        assert!(metadata["timeline"]["original_source_pts"].is_null());
    }
    let members = sorted(&project.clips);
    let linked = journey
        .write(
            "link",
            "clips.link",
            json!({"clip_ids":project.clips,"link_policy":"expand"}),
            args(&[
                "clips",
                "link",
                "--clip",
                &project.clips[0],
                "--clip",
                &project.clips[1],
            ]),
            Some((&project.id, 3)),
        )
        .await;
    let group = text(&linked["created"], "link_group_id");
    assert!(!project.entities().contains(&group));
    assert_eq!(
        linked["created"],
        json!({"link_group_id":group,"clip_ids":members})
    );
    assert_eq!(linked["changed_ids"], members);
    checkpoint(&mut journey, &project, 4, Some(&group), Some(&baseline)).await;
    let moved = journey.write("move", "clips.move",
        json!({"clip_ids":[project.clips[0]],"delta":rational(2),"collision":"reject","link_policy":"expand"}),
        args(&["clips", "move", "--clip", &project.clips[0], "--delta", "2/1"]), Some((&project.id, 4))).await;
    assert_eq!(moved["created"], json!({}));
    assert_eq!(moved["changed_ids"], members);
    checkpoint(&mut journey, &project, 5, Some(&group), Some(&baseline)).await;
    let unlinked = journey
        .write(
            "unlink",
            "clips.unlink",
            json!({"clip_ids":[project.clips[0]],"link_policy":"expand"}),
            args(&["clips", "unlink", "--clip", &project.clips[0]]),
            Some((&project.id, 5)),
        )
        .await;
    assert_eq!(unlinked["created"], json!({"clip_ids":members}));
    assert_eq!(unlinked["changed_ids"], members);
    checkpoint(&mut journey, &project, 6, None, Some(&baseline)).await;
    let undone = journey
        .write(
            "undo",
            "history.undo",
            json!({}),
            args(&["history", "undo"]),
            Some((&project.id, 6)),
        )
        .await;
    assert_eq!(undone["created"], json!({}));
    assert_eq!(undone["changed_ids"], members);
    checkpoint(&mut journey, &project, 7, Some(&group), Some(&baseline)).await;
    let redone = journey
        .write(
            "redo",
            "history.redo",
            json!({}),
            args(&["history", "redo"]),
            Some((&project.id, 7)),
        )
        .await;
    assert_eq!(redone["created"], json!({}));
    assert_eq!(redone["changed_ids"], members);
    journey.replay().await;
    checkpoint(&mut journey, &project, 8, None, Some(&baseline)).await;
    journey.retire().await;
    assert_eq!(
        journey.initial_projections, 11,
        "SCHEMA_TRANSPORT_PROJECTION_SET"
    );
    // These two additive writes follow all original nine-receipt/replay/checkpoint oracles.
    let split_key = format!("topology-{tag}-schema-split");
    let context = json!({"request_id":split_key,"replay_scope":journey.scope,"idempotency_key":split_key,"project":{"id":project.id,"expected_revision":"8"}});
    let selected = args(&[
        "--access-profile",
        "topology",
        "clips",
        "split",
        "--project",
        &project.id,
        "--expected-revision",
        "8",
        "--clip",
        &project.clips[0],
        "--at",
        "3/1",
        "--replay-scope",
        &journey.scope,
        "--idempotency-key",
        &split_key,
        "--request-id",
        &split_key,
    ]);
    let split = journey
        .adapter
        .invoke(&Invocation::new(
            "clips.split",
            json!({"clip_id":project.clips[0],"at_sequence":rational(3),"link_policy":"expand"}),
            context,
            selected,
        ))
        .await;
    journey
        .conformance
        .observe(case_base + 41, "clips.split", &split);
    assert!(
        split["result"]["base_revision"] == "8",
        "SCHEMA_EXTRA_REVISION"
    );
    assert!(split["result"]["revision"] == "9", "SCHEMA_EXTRA_REVISION");
    assert_eq!(
        split["result"]["created"]["clip_ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let right = split["result"]["created"]["clip_ids"][0].as_str().unwrap();
    let remove_key = format!("topology-{tag}-schema-remove");
    let context = json!({"request_id":remove_key,"replay_scope":journey.scope,"idempotency_key":remove_key,"project":{"id":project.id,"expected_revision":"9"}});
    let selected = args(&[
        "--access-profile",
        "topology",
        "clips",
        "remove",
        "--project",
        &project.id,
        "--expected-revision",
        "9",
        "--clip",
        right,
        "--replay-scope",
        &journey.scope,
        "--idempotency-key",
        &remove_key,
        "--request-id",
        &remove_key,
    ]);
    let removed = journey
        .adapter
        .invoke(&Invocation::new(
            "clips.remove",
            json!({"clip_ids":[right],"mode":"lift","link_policy":"expand"}),
            context,
            selected,
        ))
        .await;
    journey
        .conformance
        .observe(case_base + 42, "clips.remove", &removed);
    assert!(
        removed["result"]["base_revision"] == "9",
        "SCHEMA_EXTRA_REVISION"
    );
    assert!(
        removed["result"]["revision"] == "10",
        "SCHEMA_EXTRA_REVISION"
    );
    for response in [&split, &removed] {
        let receipt = text(response, "receipt_id");
        assert!(
            !journey.receipts.contains(&receipt),
            "SCHEMA_EXTRA_RECEIPT_DISJOINT"
        );
        assert!(
            extra_receipts.insert(receipt),
            "SCHEMA_EXTRA_RECEIPT_UNIQUE"
        );
    }
    journey
        .conformance
        .reject_copy(case_base + 50, case_base + 1, |v| {
            v["extra"] = json!(true);
        });
    journey.receipts
}
