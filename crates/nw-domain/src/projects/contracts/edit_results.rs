//! Canonical reply shapes for recorded project edits.
use super::{
    array, boolean, definitions, document, enumeration, exact_time, extend, history, object,
    reference,
};
use crate::projects::MAX_CHANGES;
use serde_json::{Value, json};

/// Shapes of the actual edit-created sections; group identifiers are opaque, not entities.
#[derive(Clone, Copy)]
pub enum EditResult {
    Bin,
    BinUpdate,
    Sequence,
    Marker,
    MarkerUpdate,
    ClipRename,
    Effect,
    EffectUpdate,
    PictureAttributes,
    Transition,
    Place,
    PlacePatched,
    Duplicate,
    Relink,
    ImportPlace,
    ImportCuts,
    Move,
    Link,
    Unlink,
    Split,
    JoinThroughEdits,
    Scenes,
    Remove,
    History,
}
pub fn edit(kind: EditResult) -> Value {
    let mut defs = definitions();
    defs.insert("History".into(), history());
    let ids = || array(reference("Id"), MAX_CHANGES);
    let created = match kind {
        EditResult::Sequence => object([
            ("sequence_id", reference("Id")),
            (
                "tracks",
                json!({"type":"array","minItems":1,"maxItems":64,"items":object([
                    ("id",reference("Id")),("kind",enumeration(&["video","audio"])),
                ])}),
            ),
        ]),
        EditResult::Bin | EditResult::BinUpdate => object([("bin_id", reference("Id"))]),
        EditResult::ClipRename => object([("clip_id", reference("Id"))]),
        EditResult::Marker | EditResult::MarkerUpdate => object([("marker_id", reference("Id"))]),
        EditResult::Effect | EditResult::EffectUpdate => object([("effect_id", reference("Id"))]),
        EditResult::PictureAttributes => object([(
            "effect_ids",
            json!({"type":"array","items":reference("Id"),"minItems":1,"maxItems":4,"uniqueItems":true}),
        )]),
        EditResult::Transition => object([("transition_id", reference("Id"))]),
        EditResult::Place => object([
            ("source_id", reference("Id")),
            (
                "clip_ids",
                json!({"type":"array","items":reference("Id"),"minItems":1,"maxItems":1}),
            ),
        ]),
        EditResult::ImportPlace => object([
            ("asset_id", reference("Id")),
            ("source_id", reference("Id")),
            (
                "clip_ids",
                json!({"type":"array","items":reference("Id"),"minItems":1,"maxItems":1}),
            ),
        ]),
        EditResult::PlacePatched => {
            let patches = json!({"type":"array","items":reference("Id"),"minItems":1,"maxItems":8,"uniqueItems":true});
            object([
                ("source_ids", patches.clone()),
                ("clip_ids", patches),
                (
                    "link_group_id",
                    json!({"anyOf":[reference("Id"),{"type":"null"}]}),
                ),
            ])
        }
        EditResult::Duplicate => object([
            (
                "clip_ids",
                json!({"type":"array","items":reference("Id"),"minItems":1,"maxItems":64,"uniqueItems":true}),
            ),
            ("primary_track_id", reference("Id")),
        ]),
        EditResult::Relink => object([
            ("source_id", reference("Id")),
            ("asset_id", reference("Id")),
            (
                "affected_clip_ids",
                json!({"type":"array","items":reference("Id"),"maxItems":128,"uniqueItems":true}),
            ),
        ]),
        EditResult::ImportCuts => object([
            (
                "document_sha256",
                json!({"type":"string","pattern":"^[0-9a-f]{64}$"}),
            ),
            (
                "source_ids",
                json!({"type":"array","items":reference("Id"),"minItems":1,"maxItems":(MAX_CHANGES - 2) / 2,"uniqueItems":true}),
            ),
            (
                "clip_ids",
                json!({"type":"array","items":reference("Id"),"minItems":1,"maxItems":(MAX_CHANGES - 2) / 2,"uniqueItems":true}),
            ),
        ]),
        EditResult::Link => {
            defs.insert("OpaqueGroup".into(), json!({"type":"string","pattern":"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$","description":"Opaque link-group token; not an entity identifier."}));
            let mut clips = ids();
            clips["minItems"] = json!(2);
            clips["uniqueItems"] = json!(true);
            clips["description"] =
                json!("Complete resolved clip closure in ascending canonical ID order.");
            object([
                ("link_group_id", reference("OpaqueGroup")),
                ("clip_ids", clips),
            ])
        }
        EditResult::Unlink => {
            let mut clips = ids();
            clips["minItems"] = json!(1);
            clips["uniqueItems"] = json!(true);
            clips["description"] =
                json!("Complete resolved clip closure in ascending canonical ID order.");
            object([("clip_ids", clips)])
        }
        EditResult::Split => object([("clip_ids", ids()), ("no_change", boolean())]),
        EditResult::JoinThroughEdits => object([(
            "joined_count",
            json!({"type":"integer","minimum":1,"maximum":128}),
        )]),
        EditResult::Scenes => object([
            ("clip_ids", ids()),
            ("marker_ids", ids()),
            ("subclip_ids", ids()),
            (
                "positions",
                array(exact_time(), crate::scene_analysis::MAX_CANDIDATES),
            ),
        ]),
        EditResult::Move | EditResult::Remove | EditResult::History => object([]),
    };
    defs.insert("Created".into(), created);
    let common = object([
        ("project_id", reference("Id")),
        ("base_revision", reference("Revision")),
        ("revision", reference("Revision")),
        ("operation_id", reference("Id")),
        ("created", reference("Created")),
        ("changed_ids", ids()),
        ("history", reference("History")),
    ]);
    let can_noop = matches!(
        kind,
        EditResult::Move
            | EditResult::Link
            | EditResult::Unlink
            | EditResult::Split
            | EditResult::BinUpdate
            | EditResult::MarkerUpdate
            | EditResult::ClipRename
            | EditResult::EffectUpdate
    );
    let mut changed = common.clone();
    changed["properties"]["changed_ids"]["minItems"] = json!(1);
    if matches!(kind, EditResult::Split) {
        changed["properties"]["created"] = object([
            ("clip_ids", {
                let mut clips = ids();
                clips["minItems"] = json!(1);
                clips
            }),
            ("no_change", json!({"const":false})),
        ]);
    }
    let root = if can_noop {
        let mut noop = extend(common, [("no_change", json!({"const":true}))]);
        noop["properties"]["changed_ids"]["maxItems"] = json!(0);
        if matches!(kind, EditResult::Split) {
            noop["properties"]["created"] = object([
                (
                    "clip_ids",
                    json!({"type":"array","items":reference("Id"),"maxItems":0}),
                ),
                ("no_change", json!({"const":true})),
            ]);
        }
        json!({"oneOf":[changed,noop]})
    } else {
        changed
    };
    document(root, defs)
}
