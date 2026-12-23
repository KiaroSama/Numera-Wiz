//! Historical storage and new retained-companion review checks.
use super::{Plan, SourcePurpose, decode, digest};
use crate::ingest::{FOLDER_COMPANION_FORMAT, FolderCompanionSource};
use serde_json::{Value, json};

// These digests use the field order of the three historical typed producers.
const ORIGINAL: &str = "888ded354fe4e03fbe03e0fd276114bafb3c0eff1b0bce3f06a561d27c3b67bf";
const DISPLAY_NAME: &str = "e2279bf5a5277270a02c63cc4dd826a7dfe4a85a3875c9a3679c4f19ca76f204";
const STREAM_DETAILS: &str = "375c463c7bad28d74a190a4f2843da477a532fdb906ada77cb48fa4b7ae9387f";

pub(super) fn exercise_legacy_layouts() {
    let stream = json!({"index":0, "kind":"video", "codec":"ffv1", "tags":{}, "dispositions":[]});
    let mut raw = json!({
        "id":"historic-plan", "creator":"fixture-owner", "hash":ORIGINAL,
        "source":{
            "id":"historic-source", "creator":"fixture-owner",
            "identity":{"path":"/media/source.mkv", "bytes":"17", "sha256":"ab".repeat(32)},
            "probe":{"streams":[stream.clone()], "format":"matroska", "global_tags":{},
                "chapters":[], "verification_scope":"bounded probe"}
        },
        "output":"/media/output.mkv",
        "ffmpeg":{"path":"/tools/ffmpeg", "bytes":"19", "sha256":"bc".repeat(32)},
        "ffprobe":{"path":"/tools/ffprobe", "bytes":"21", "sha256":"cd".repeat(32)},
        "resolution":{
            "action":"copy_unchanged", "streams":[stream],
            "outcomes":[{"source_index":0, "output_index":0, "reason":"retained"}],
            "reasons":[], "warnings":[], "preservation":crate::mux::Preservation::default()
        },
        "argv_template":[], "created_at":"100", "expires_at":"1900",
        "verification_scope":"full byte identity"
    });
    verify_legacy_roundtrip(&raw, ORIGINAL);

    let mut versioned = raw.clone();
    versioned["schema_version"] = json!(1);
    verify_legacy_roundtrip(&versioned, ORIGINAL);

    let mut dropped = raw.clone();
    dropped["unknown"] = json!(null);
    assert_eq!(decode(dropped).unwrap_err().code, "INVALID_PLAN");
    let mut dropped = raw.clone();
    dropped["source"]["unknown"] = json!({});
    assert_eq!(decode(dropped).unwrap_err().code, "INVALID_PLAN");
    let mut dropped = raw.clone();
    dropped["source"]["probe"]["unknown"] = json!(false);
    assert_eq!(decode(dropped).unwrap_err().code, "INVALID_PLAN");
    let mut dropped = raw.clone();
    dropped["source"]["probe"]["streams"][0]["unknown"] = json!(true);
    assert_eq!(decode(dropped).unwrap_err().code, "INVALID_PLAN");
    let mut changed = raw.clone();
    changed["source"]["probe"]["stream_details"] = json!({"0":{"changed":true}});
    assert_eq!(decode(changed).unwrap_err().code, "INVALID_PLAN");

    raw["source"]["display_name"] = json!("source.mkv");
    raw["hash"] = json!(DISPLAY_NAME);
    verify_legacy_roundtrip(&raw, DISPLAY_NAME);
    raw["source"]["probe"]["stream_details"] = json!({});
    raw["hash"] = json!(STREAM_DETAILS);
    verify_legacy_roundtrip(&raw, STREAM_DETAILS);
}

fn verify_legacy_roundtrip(raw: &Value, expected: &str) {
    let decoded = decode(raw.clone()).unwrap();
    assert_eq!(decoded.hash, expected);
    assert_eq!(digest(&decoded).unwrap(), expected);
    let rewritten = serde_json::to_value(decoded).unwrap();
    assert_eq!(decode(rewritten).unwrap().hash, expected);
}

pub(super) fn exercise_companion_creator(mut plan: Plan) {
    const UNBOUND_COMPANION: &str =
        "2b45f2db01c441b6a286a8966998bd098664a87de5f84c815926a0b9404f712e";
    plan.source.probe.format = FOLDER_COMPANION_FORMAT.into();
    plan.source.creator = "snapshot-owner".into();
    let original = FolderCompanionSource {
        snapshot_id: "archived-folder".into(),
        index: 0,
        snapshot_creator: None,
    };
    plan.required_rights.as_mut().unwrap().source_read.purpose =
        SourcePurpose::RetainedFolderCompanion {
            source: original.clone(),
        };
    plan.hash = UNBOUND_COMPANION.into();
    assert_eq!(digest(&plan).unwrap(), UNBOUND_COMPANION);
    let raw = serde_json::to_value(&plan).unwrap();
    let purpose = &raw["required_rights"]["source_read"]["purpose"];
    assert!(purpose["source"].get("snapshot_creator").is_none());
    assert_eq!(decode(raw).unwrap().hash, plan.hash);

    let source = FolderCompanionSource {
        snapshot_creator: Some(plan.source.creator.clone()),
        ..original
    };
    plan.required_rights.as_mut().unwrap().source_read.purpose =
        SourcePurpose::RetainedFolderCompanion { source };
    let bound = digest(&plan).unwrap();
    assert_ne!(bound, plan.hash);
    plan.hash = bound;
    let raw = serde_json::to_value(&plan).unwrap();
    assert_eq!(decode(raw.clone()).unwrap().hash, plan.hash);

    let mut changed = raw;
    changed["source"]["creator"] = json!("different-snapshot-owner");
    assert_eq!(decode(changed).unwrap_err().code, "INVALID_PLAN");
}
