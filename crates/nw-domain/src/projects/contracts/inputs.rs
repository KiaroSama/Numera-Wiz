//! Schema refinements preserve the existing serde/parser/digest path exactly.
use serde_json::{Value, json};

const UUID: &str = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$";
const REVISION: &str = "^(0|[1-9][0-9]*)$";
const NAME: &str =
    "Name is 1-128 UTF-8 bytes without controls; the byte bound is checked at runtime.";

fn properties(schema: &mut Value) -> &mut serde_json::Map<String, Value> {
    schema["properties"]
        .as_object_mut()
        .expect("Generated input properties")
}

fn field<'a>(schema: &'a mut Value, name: &str) -> &'a mut Value {
    properties(schema)
        .get_mut(name)
        .expect("Generated input field")
}

fn enumeration(schema: &mut Value, name: &str, values: &[&str]) {
    field(schema, name)["enum"] = json!(values);
}

fn bounded_array(schema: &mut Value, name: &str, minimum: usize, maximum: usize) {
    let array = field(schema, name);
    array["minItems"] = json!(minimum);
    array["maxItems"] = json!(maximum);
}

fn label(schema: &mut Value) {
    schema["minLength"] = json!(1);
    schema["maxLength"] = json!(128);
    schema["pattern"] = json!("^[^\\u0000-\\u001f\\u007f-\\u009f]+$");
    schema["description"] = json!(NAME);
}

fn page(schema: &mut Value, detail: bool) {
    field(schema, "limit")["minimum"] = json!(1);
    field(schema, "limit")["maximum"] = json!(512);
    let cursor = field(schema, "cursor");
    cursor["maxLength"] = json!(if detail { 2048 } else { 256 });
    cursor["description"] =
        json!("Opaque cursor; the advertised maximum also applies to UTF-8 bytes at runtime.");
    let replacement = field(schema, "replace_snapshot");
    if detail {
        replacement["pattern"] = json!(UUID);
    } else {
        replacement["maxLength"] = json!(128);
        replacement["description"] =
            json!("Replacement identity is bounded to 128 UTF-8 bytes at runtime.");
    }
    // An explicit null is equivalent to absence for both existing Option fields.
    schema["allOf"] = json!([{"not":{
        "required":["cursor","replace_snapshot"],
        "properties":{"cursor":{"not":{"type":"null"}},"replace_snapshot":{"not":{"type":"null"}}}
    }}]);
}

fn inspect(schema: &mut Value, sequence: bool) {
    page(schema, true);
    if sequence {
        enumeration(
            schema,
            "projection",
            &["entity", "track_page", "marker_page", "viewport"],
        );
        bounded_array(schema, "track_ids", 0, 64);
        field(schema, "track_ids")["uniqueItems"] = json!(true);
        schema["oneOf"] = json!([
            {"properties":{"projection":{"const":"entity"},"track_ids":{"maxItems":0},"range":{"type":"null"},"cursor":{"type":"null"}}},
            {"properties":{"projection":{"const":"track_page"},"track_ids":{"maxItems":0},"range":{"type":"null"}}},
            {"properties":{"projection":{"const":"marker_page"},"track_ids":{"maxItems":0},"range":{"type":"null"}}},
            {"required":["track_ids","range"],"properties":{"projection":{"const":"viewport"},"track_ids":{"minItems":1},"range":{"not":{"type":"null"}}}}
        ]);
        schema["if"] =
            json!({"required":["marker_snapshot"],"properties":{"marker_snapshot":{"const":true}}});
        schema["then"] = json!({"required":["revision"],"properties":{"projection":{"const":"marker_page"},"revision":{"type":"string"}}});
    } else {
        enumeration(schema, "projection", &["summary", "entity", "bin_page"]);
        enumeration(schema, "sort", &["label"]);
        let query = field(schema, "query");
        label(query);
        query["description"] = json!(
            "A 1–128 UTF-8 byte case-insensitive display-name substring without controls, for bin_page only."
        );
        schema["oneOf"] = json!([
            {"properties":{"projection":{"const":"summary"},"include_adjacent":{"const":false},"entity_id":{"type":"null"},"bin_id":{"type":"null"},"cursor":{"type":"null"},"query":{"type":"null"}}},
            {"required":["entity_id"],"properties":{"projection":{"const":"entity"},"entity_id":{"not":{"type":"null"}},"bin_id":{"type":"null"},"cursor":{"type":"null"},"query":{"type":"null"}}},
            {"required":["bin_id"],"properties":{"projection":{"const":"bin_page"},"include_adjacent":{"const":false},"bin_id":{"not":{"type":"null"}},"entity_id":{"type":"null"}}}
        ]);
    }
}

/// Refine generated schemas only for the implemented project command family.
pub fn refine(command: &str, mut schema: Value) -> Value {
    match command {
        "projects.create"
        | "bins.add"
        | super::super::BIN_UPDATE
        | super::super::clip_rename::COMMAND => label(field(&mut schema, "name")),
        "projects.list" => page(&mut schema, false),
        "projects.inspect" => inspect(&mut schema, false),
        super::super::asset_labels::UPDATE => {
            bounded_array(
                &mut schema,
                "target_ids",
                1,
                super::super::asset_labels::MAX_TARGETS,
            );
            field(&mut schema, "target_ids")["uniqueItems"] = json!(true);
        }
        super::super::asset_query::COMMAND => {
            page(&mut schema, true);
            label(&mut schema["$defs"]["Condition"]["properties"]["text"]);
            schema["if"] = json!({"required":["sort"],"properties":{"sort":{"const":"name_desc"}}});
            schema["then"] =
                json!({"required":["bin_id"],"properties":{"bin_id":{"type":"string"}}});
            schema["allOf"]
                .as_array_mut()
                .expect("Project page conditions")
                .push(json!({
                    "if":{"required":["preset_id"],"properties":{"preset_id":{"type":"string"}}},
                    "then":{"required":["bin_id"],"properties":{"bin_id":{"type":"string"},
                        "filter":{"type":"null"},"sort":{"type":"null"}}}
                }));
        }
        super::super::asset_presets::SAVE => {
            label(field(&mut schema, "name"));
            label(&mut schema["$defs"]["Condition"]["properties"]["text"]);
        }
        super::super::asset_presets::RENAME => label(field(&mut schema, "name")),
        super::super::asset_presets::REMOVE | super::super::package_plan::COMMAND => {}
        crate::viewport::TRACK_HEIGHTS => {
            field(&mut schema, "control_sequence")["pattern"] = json!("^[1-9][0-9]*$");
        }
        "sequences.inspect" => inspect(&mut schema, true),
        "markers.place" | super::super::MARKER_UPDATE => label(field(&mut schema, "name")),
        "markers.remove"
        | "markers.wave_projection"
        | crate::projects::marker_csv::COMMAND
        | crate::projects::marker_navigation::COMMAND
        | crate::projects::gap_navigation::COMMAND
        | crate::projects::through_edits::COMMAND
        | crate::projects::source_timecode::COMMAND
        | crate::projects::source_availability::COMMAND
        | crate::projects::source_timecode::UPDATE
        | crate::projects::captions::EXPORT
        | crate::projects::captions::EXPORT_VTT
        | crate::projects::captions::UPDATE
        | crate::projects::captions::SPLIT
        | crate::projects::captions::RETIME
        | crate::projects::captions::MERGE
        | crate::projects::captions::REMOVE
        | crate::projects::captions::ADD
        | crate::projects::captions::MOVE => {}
        crate::projects::mix_peak::COMMAND => {
            field(&mut schema, "sequence_id")["pattern"] = json!(UUID);
            field(&mut schema, "revision")["pattern"] = json!(REVISION);
        }
        crate::projects::frame_match::COMMAND => {}
        crate::projects::reverse_match::COMMAND => {
            field(&mut schema, "asset_id")["pattern"] = json!(UUID);
        }
        crate::projects::relink::REVIEW | crate::projects::relink::APPLY => {
            field(&mut schema, "candidate_asset_id")["pattern"] = json!(UUID);
            if command == crate::projects::relink::APPLY {
                field(&mut schema, "review_sha256")["pattern"] = json!("^[a-f0-9]{64}$");
            }
        }
        "sequences.create" => {
            label(field(&mut schema, "name"));
            bounded_array(&mut schema, "tracks", 1, 64);
            label(&mut schema["$defs"]["TrackInput"]["properties"]["name"]);
            let settings = &mut schema["$defs"]["SequenceSettings"];
            for (name, minimum, maximum) in [
                ("width", 1, 16384),
                ("height", 1, 16384),
                ("sample_rate", 8000, 384000),
            ] {
                field(settings, name)["minimum"] = json!(minimum);
                field(settings, name)["maximum"] = json!(maximum);
            }
            enumeration(
                settings,
                "audio_layout",
                &["mono", "stereo", "2.1", "3.0", "4.0", "5.1", "7.1"],
            );
            field(settings, "frame_rate")["description"] = json!(
                "Exact positive frame rate <=1000; arithmetic and normalization remain runtime checks."
            );
        }
        "clips.place" => {
            enumeration(&mut schema, "collision", &["reject"]);
            schema["if"] = json!({"required":["source_clock"],"properties":{"source_clock":{"const":"asset_relative"}}});
            schema["then"] =
                json!({"properties":{"source":{"properties":{"kind":{"const":"registered"}}}}});
            let branches = schema["$defs"]["PlaceSource"]["oneOf"]
                .as_array_mut()
                .expect("Generated source variants");
            for branch in branches {
                match branch["properties"]["kind"]["const"].as_str() {
                    Some("solid_color") => {
                        let items = &mut branch["properties"]["rgba"]["items"];
                        items["minimum"] = json!(0);
                        items["maximum"] = json!(1);
                    }
                    Some("registered") => {
                        branch["properties"]["stream_index"]["maximum"] = json!(u32::MAX);
                    }
                    _ => unreachable!("Unknown generated source variant"),
                }
            }
        }
        crate::projects::import_place::COMMAND => {
            schema["$defs"]["RegisterInput"]["oneOf"] = json!([
                {"required":["path"],"properties":{
                    "path":{
                        "type":"string","minLength":1,"maxLength":4096,
                        "not":{"pattern":r"[\u0000-\u001f\u007f-\u009f]"},
                        "description":"Native path without control characters. The runtime limit is 4096 UTF-8 bytes."
                    },
                    "upload_id":{"type":"null"}
                }},
                {"required":["upload_id"],"properties":{
                    "path":{"type":"null"},
                    "upload_id":{"type":"string","pattern":UUID}
                }}
            ]);
            field(&mut schema, "stream_index")["maximum"] = json!(u32::MAX);
        }
        crate::projects::subsequence::COMMAND => {
            field(&mut schema, "source_removal")["const"] = json!(false);
            label(field(&mut schema, "name"));
        }
        "clips.move" => {
            bounded_array(&mut schema, "clip_ids", 1, 128);
            enumeration(&mut schema, "collision", &["reject"]);
            enumeration(&mut schema, "link_policy", &["expand"]);
            schema["if"] = json!({"required":["target_track_id"],"properties":{"target_track_id":{"type":"string"}}});
            schema["then"] = json!({"properties":{"clip_ids":{"maxItems":1}}});
        }
        crate::projects::clip_gain::COMMAND => {
            use crate::projects::clip_gain::{MAX_CLIP_GAIN_CENTIDB, MIN_CLIP_GAIN_CENTIDB};
            schema["if"] = json!({"properties":{"mode":{"const":"set"}}});
            schema["then"] = json!({"properties":{"value_centidb":{
                "minimum":MIN_CLIP_GAIN_CENTIDB,"maximum":MAX_CLIP_GAIN_CENTIDB
            }}});
        }
        crate::projects::clipboard::COPY => {}
        crate::projects::clipboard::APPLY_PICTURE_ATTRIBUTES => {
            field(&mut schema, "source")["properties"] = json!({
                "clip_ids":{"minItems":1,"maxItems":1},
                "clipboard_digest":{"pattern":"^[a-f0-9]{64}$"}
            });
        }
        crate::projects::clipboard::DUPLICATE => {
            enumeration(&mut schema, "collision", &["reject"]);
            field(&mut schema, "clipboard_digest")["pattern"] = json!("^[a-f0-9]{64}$");
        }
        "clips.place_patched" => {
            field(&mut schema, "asset_id")["pattern"] = json!(UUID);
            schema["if"] = json!({"properties":{"collision":{"enum":["reject","overwrite"]}}});
            schema["then"] = json!({"properties":{"sync_track_ids":{"maxItems":0},"shift_marker_ids":{"maxItems":0}}});
        }
        "interchange.edl.import" => {
            schema["properties"]["frames_per_second"]["enum"] = json!([24, 25, 30]);
        }
        super::super::track_remove::COMMAND => {
            field(&mut schema, "sequence_id")["pattern"] = json!(UUID);
            bounded_array(&mut schema, "track_ids", 1, 1);
            field(&mut schema, "track_ids")["items"] = json!({"type":"string","pattern":UUID});
            field(&mut schema, "content_policy")["const"] = json!("require_empty");
            field(&mut schema, "reroute_policy")["const"] = json!("reject_dependents");
        }
        super::super::clip_participation::COMMAND => {
            bounded_array(&mut schema, "clip_ids", 1, 128);
            field(&mut schema, "clip_ids")["items"] = json!({"type":"string","pattern":UUID});
            *field(&mut schema, "enabled") =
                json!({"oneOf":[{"type":"boolean"},{"const":"toggle_each"}]});
        }
        "clips.link"
        | "clips.unlink"
        | "clips.trim"
        | "clips.slip"
        | "clips.roll"
        | "clips.slide"
        | "clips.set_locked"
        | "tracks.set_enabled"
        | "tracks.set_locked"
        | "timeline.remove_gap"
        | "mixer.set_track_gain"
        | "interchange.edl.export"
        | "interchange.fcp7.export"
        | "interchange.fcpxml.export"
        | "interchange.aaf.export"
        | "interchange.omf.export"
        | "interchange.otio.export"
        | "interchange.fcp7.import"
        | "interchange.fcpxml.import"
        | "interchange.aaf.import"
        | "interchange.omf.import"
        | "interchange.otio.import"
        | "clips.join_through_edit"
        | crate::projects::through_edits::JOIN => {} // Typed parameters.
        crate::projects::add_edit::COMMAND => {
            schema["anyOf"] = json!([
                {"properties":{"selected_clip_ids":{"minItems":1}}},
                {"required":["target_track_id"],"properties":{"target_track_id":{"type":"string"}}}
            ]);
        }
        "clips.split" => enumeration(&mut schema, "link_policy", &["expand"]),
        "clips.remove" => {
            bounded_array(&mut schema, "clip_ids", 1, 128);
            enumeration(&mut schema, "mode", &["lift"]);
            enumeration(&mut schema, "link_policy", &["expand"]);
        }
        "history.undo" | "history.redo" => {}
        _ => return schema,
    }
    if let Some(defs) = schema.get_mut("$defs").and_then(Value::as_object_mut) {
        if let Some(id) = defs.get_mut("EntityId") {
            id["pattern"] = json!(UUID);
        }
        if let Some(revision) = defs.get_mut("Revision") {
            revision["pattern"] = json!(REVISION);
            revision["description"] = json!(
                "Canonical unsigned decimal; the u64 bound is checked by the runtime parser."
            );
        }
    }
    schema
}
