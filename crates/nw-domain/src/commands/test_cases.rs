//! Command schema and project wire contract assertions.
use super::*;
pub(super) fn digest_excludes_correlation_but_not_semantics() {
    let contracts: [(&str, fn()); 4] = [
        ("request_digest", request_digest_contract),
        (
            "finite_input_descriptor_vocabularies",
            finite_input_descriptor_vocabularies,
        ),
        (
            "import_path_descriptor_matches_runtime",
            import_path_descriptor_matches_runtime,
        ),
        (
            "rgb_arithmetic_wire_and_schema_are_closed",
            rgb_arithmetic_wire_and_schema_are_closed,
        ),
    ];
    let failures: Vec<_> = contracts
        .into_iter()
        .filter_map(|(name, check)| std::panic::catch_unwind(check).is_err().then_some(name))
        .collect();
    assert!(
        failures.is_empty(),
        "Failed command contracts: {}",
        failures.join(", ")
    );
}

fn request_digest_contract() {
    let a = Request::query("media.probe", serde_json::json!({"path":"a"}));
    let mut b = a.clone();
    b.request_id = "different".into();
    assert_eq!(a.structural_digest(), b.structural_digest());
    b.params["path"] = Value::String("b".into());
    assert_ne!(a.structural_digest(), b.structural_digest());
}

fn import_path_descriptor_matches_runtime() {
    use crate::projects::import_place::{COMMAND, Input};
    use serde_json::json;

    let descriptor = finite_input_descriptor(COMMAND);
    let media = finite_input_property(&descriptor.params_schema, "media");
    let branches = media["oneOf"].as_array().unwrap();
    let path = &branches[0]["properties"]["path"];
    assert_eq!(branches.len(), 2);
    assert_eq!(path["minLength"], 1);
    assert_eq!(path["maxLength"], 4096);
    assert_eq!(path["not"]["pattern"], r"[\u0000-\u001f\u007f-\u009f]");
    assert!(
        path["description"]
            .as_str()
            .unwrap()
            .contains("UTF-8 bytes")
    );
    assert_eq!(branches[1]["properties"]["path"]["type"], "null");
    assert!(branches[1]["properties"]["upload_id"]["pattern"].is_string());

    let id = "11111111-1111-4111-8111-111111111111";
    let parse_input = |media| {
        parse::<Input>(json!({
            "media":media,"sequence_id":id,"track_id":id,"stream_index":0,
            "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
            "sequence_start":{"num":"0","den":"1"}
        }))
        .unwrap()
        .validate()
    };
    assert!(parse_input(json!({"path":"ویدیو.mkv"})).is_ok());
    assert!(parse_input(json!({"upload_id":id})).is_ok());
    assert!(parse_input(json!({"path":"both","upload_id":id})).is_err());
    for invalid in ["", "middle\u{0085}control", "terminal\n"] {
        assert!(parse_input(json!({"path":invalid})).is_err());
    }
    assert!(parse_input(json!({"path":"آ".repeat(2048)})).is_ok());
    assert!(parse_input(json!({"path":"آ".repeat(2049)})).is_err());
}

fn finite_input_descriptor_vocabularies() {
    for id in ["clips.link", "clips.unlink"] {
        let command = finite_input_descriptor(id);
        finite_input_enum(
            finite_input_property(&command.params_schema, "link_policy"),
            &["expand"],
            "R1_FINITE_TYPED_LINK_POLICY_MISSING",
        );
    }

    let project = finite_input_descriptor("projects.inspect");
    finite_input_enum(
        finite_input_property(&project.params_schema, "projection"),
        &["summary", "entity", "bin_page"],
        "R1_FINITE_INSPECT_PROJECTION_MISSING",
    );

    // Later authored cases remain UNEXECUTED until the boundary above passes.
    finite_input_enum(
        finite_input_property(&project.params_schema, "sort"),
        &["label"],
        "R1_FINITE_INSPECT_SORT_MISSING",
    );
    let sequence = finite_input_descriptor("sequences.inspect");
    finite_input_enum(
        finite_input_property(&sequence.params_schema, "projection"),
        &["entity", "track_page", "marker_page", "viewport"],
        "R1_FINITE_SEQUENCE_PROJECTION_MISSING",
    );
    for (id, field, values) in [
        ("clips.place", "collision", &["reject"][..]),
        ("clips.move", "collision", &["reject"][..]),
        ("clips.move", "link_policy", &["expand"][..]),
        ("clips.split", "link_policy", &["expand"][..]),
        ("clips.remove", "mode", &["lift"][..]),
        ("clips.remove", "link_policy", &["expand"][..]),
    ] {
        let command = finite_input_descriptor(id);
        finite_input_enum(
            finite_input_property(&command.params_schema, field),
            values,
            "R1_FINITE_EDIT_VOCABULARY_MISSING",
        );
    }
    // Both projection fields are required Strings without generated defaults.
    assert!(
        finite_input_property(&project.params_schema, "projection")
            .get("default")
            .is_none(),
        "R1_FINITE_INSPECT_PROJECTION_DEFAULT_ADDED"
    );
    assert!(
        finite_input_property(&sequence.params_schema, "projection")
            .get("default")
            .is_none(),
        "R1_FINITE_SEQUENCE_PROJECTION_DEFAULT_ADDED"
    );
    assert!(
        finite_input_property(&project.params_schema, "sort")
            .get("default")
            .and_then(Value::as_str)
            == Some("label"),
        "R1_FINITE_INSPECT_SORT_DEFAULT_CHANGED"
    );
    inspect_adjacency_schema(&project.params_schema, &sequence.params_schema);
}

fn inspect_adjacency_schema(project: &Value, sequence: &Value) {
    use crate::projects::views::InspectInput;
    use serde_json::json;

    let branches = finite_input_node(project, project)["oneOf"]
        .as_array()
        .unwrap();
    assert_eq!(
        finite_input_property(project, "include_adjacent")["type"],
        "boolean"
    );
    for (projection, restriction) in [
        ("summary", Some(json!({"const":false}))),
        ("entity", None),
        ("bin_page", Some(json!({"const":false}))),
    ] {
        let branch = branches
            .iter()
            .find(|branch| branch["properties"]["projection"]["const"] == projection)
            .unwrap();
        assert_eq!(
            branch["properties"].get("include_adjacent"),
            restriction.as_ref()
        );
        assert!(
            !branch["required"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|field| field == "include_adjacent")
        );
    }
    let sequence = finite_input_node(sequence, sequence);
    assert!(sequence["properties"].get("include_adjacent").is_none());
    assert_eq!(
        sequence["then"]["properties"]["projection"]["const"],
        "marker_page"
    );
    assert_eq!(sequence["then"]["required"], json!(["revision"]));

    let id = "11111111-1111-4111-8111-111111111111";
    for (params, adjacent) in [
        (json!({"projection":"summary"}), false),
        (
            json!({"projection":"bin_page","bin_id":id,"include_adjacent":false}),
            false,
        ),
        (
            json!({"projection":"entity","entity_id":id,"include_adjacent":true}),
            true,
        ),
    ] {
        assert_eq!(
            parse::<InspectInput>(params).unwrap().include_adjacent,
            adjacent
        );
    }
    assert!(
        parse::<InspectInput>(
            json!({"projection":"entity","entity_id":id,"include_adjacent":null})
        )
        .is_err()
    );
}

fn rgb_arithmetic_wire_and_schema_are_closed() {
    use crate::{projects::effects::PictureEffect, time::Rational};
    use serde_json::json;

    let capability = "nw.video.channels.arithmetic";
    let operations = [
        "and",
        "or",
        "xor",
        "add",
        "subtract",
        "difference",
        "min",
        "max",
        "block_above",
        "block_below",
        "slice",
        "multiply",
        "screen",
    ];
    let recipe = json!({
        "capability_id":capability,"signal_domain":"rgb8","operation":"block_below",
        "operands_rgb":[0,127,255],"overflow":"clip","bypass":false,
    });
    let effect: PictureEffect = parse(recipe.clone()).unwrap();
    assert_eq!(effect.capability_id(), capability);
    assert_eq!(serde_json::to_value(&effect).unwrap(), recipe);
    assert!(effect.enable_keys().is_empty());
    effect.validate().unwrap();

    let mut held = recipe.clone();
    held["enable_keys"] = json!([
        {"id":"11111111-1111-4111-8111-111111111111","source_time":{"num":"1","den":"2"},"enabled":false},
        {"id":"22222222-2222-4222-8222-222222222222","source_time":{"num":"1","den":"1"},"enabled":true}
    ]);
    let effect: PictureEffect = parse(held.clone()).unwrap();
    effect.validate().unwrap();
    assert!(effect.enabled_at(Rational::ZERO));
    assert!(!effect.enabled_at(Rational::new(1, 2).unwrap()));
    assert!(effect.enabled_at(Rational::new(1, 1).unwrap()));
    held["bypass"] = json!(true);
    assert!(
        !parse::<PictureEffect>(held.clone())
            .unwrap()
            .enabled_at(Rational::new(1, 1).unwrap())
    );
    held["enable_keys"][1]["source_time"] = json!({"num":"1","den":"2"});
    assert!(parse::<PictureEffect>(held).unwrap().validate().is_err());

    for (key, replacement) in [
        ("operation", json!("wrap_add")),
        ("overflow", json!("wrap")),
        ("signal_domain", json!("hdr")),
        ("operands_rgb", json!([0, 1])),
        ("operands_rgb", json!([0, 1, 2, 3])),
        ("operands_rgb", json!([0, -1, 2])),
        ("operands_rgb", json!([0, 256, 2])),
        ("operands_rgb", json!([0, 0.5, 2])),
        ("alpha_operand", json!(127)),
    ] {
        let mut invalid = recipe.clone();
        invalid[key] = replacement;
        assert!(parse::<PictureEffect>(invalid).is_err(), "Admitted {key}");
    }
    for key in [
        "signal_domain",
        "operation",
        "operands_rgb",
        "overflow",
        "bypass",
    ] {
        let mut incomplete = recipe.clone();
        incomplete.as_object_mut().unwrap().remove(key);
        assert!(parse::<PictureEffect>(incomplete).is_err(), "Omitted {key}");
    }

    let clip = descriptor("projects.inspect")
        .unwrap()
        .result_schema
        .unwrap();
    let saved = &clip["$defs"]["ClipPictureEffect"]["oneOf"];
    let add = finite_input_descriptor("effects.add").params_schema;
    let change = finite_input_descriptor("effects.update").params_schema;
    for (root, variants) in [
        (&add, &finite_input_property(&add, "effect")["oneOf"]),
        (&change, &finite_input_property(&change, "effect")["oneOf"]),
        (&clip, saved),
    ] {
        let variant = variants
            .as_array()
            .unwrap()
            .iter()
            .map(|node| finite_input_node(root, node))
            .find(|node| node["properties"]["capability_id"]["const"] == capability)
            .unwrap();
        assert_eq!(variant["additionalProperties"], false);
        let required = variant["required"].as_array().unwrap();
        assert_eq!(required.len(), 6);
        for name in [
            "capability_id",
            "signal_domain",
            "operation",
            "operands_rgb",
            "overflow",
            "bypass",
        ] {
            assert!(required.iter().any(|value| value == name));
        }
        let props = &variant["properties"];
        finite_input_enum(
            finite_input_node(root, &props["operation"]),
            &operations,
            "Arithmetic operation schema differs",
        );
        for (name, accepted) in [("signal_domain", "rgb8"), ("overflow", "clip")] {
            let node = finite_input_node(root, &props[name]);
            assert!(node["const"] == accepted || node["enum"] == json!([accepted]));
        }
        let rgb = finite_input_node(root, &props["operands_rgb"]);
        assert_eq!(
            rgb,
            &json!({"type":"array","minItems":3,"maxItems":3,
            "items":{"type":"integer","minimum":0,"maximum":255}})
        );
        assert_eq!(
            finite_input_node(root, &props["enable_keys"])["maxItems"],
            16
        );
    }
}

fn finite_input_descriptor(id: &str) -> Descriptor {
    let command = descriptor(id).expect("R1_FINITE_DESCRIPTOR_MISSING");
    assert!(
        !command.id.is_empty() && command.id == id && command.version == 1,
        "R1_FINITE_CANONICAL_COMMAND_CHANGED"
    );
    assert!(
        ACTIVE_COMMANDS.contains(&command.id.as_str()),
        "R1_FINITE_ACTIVE_HANDLER_MISSING"
    );
    command
}

fn finite_input_property<'a>(root: &'a Value, field: &str) -> &'a Value {
    let property = finite_input_node(root, root)
        .get("properties")
        .and_then(|properties| properties.get(field))
        .expect("R1_FINITE_PROPERTY_MISSING");
    finite_input_node(root, property)
}

fn finite_input_node<'a>(root: &'a Value, mut node: &'a Value) -> &'a Value {
    let mut seen = Vec::new();
    for hop in 0..=16 {
        let Some(reference) = node.get("$ref") else {
            return node;
        };
        let reference = reference.as_str().expect("R1_FINITE_REF_NOT_STRING");
        assert!(
            node.as_object().is_some_and(|object| object.len() == 1),
            "R1_FINITE_REF_NOT_WHOLE_NODE"
        );
        assert!(
            reference.starts_with("#/$defs/"),
            "R1_FINITE_REF_NOT_LOCAL_DEFS"
        );
        assert!(
            hop < 16 && !seen.contains(&reference),
            "R1_FINITE_REF_CYCLIC_OR_DEEP"
        );
        seen.push(reference);
        node = root
            .pointer(&reference[1..])
            .expect("R1_FINITE_REF_TARGET_MISSING");
    }
    unreachable!("R1_FINITE_REF_CYCLIC_OR_DEEP")
}

fn finite_input_enum(node: &Value, expected: &[&str], diagnostic: &str) {
    let actual = node
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|values| values.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
        .and_then(|mut values| {
            let count = values.len();
            values.sort_unstable();
            values.dedup();
            (values.len() == count).then_some(values)
        });
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert!(
        actual.as_deref() == Some(expected.as_slice()),
        "{diagnostic}"
    );
}
pub(super) fn duplicate_context_is_rejected() {
    assert!(parse::<PathInput>(serde_json::json!({"path":"a","project_id":"wrong"})).is_err());
    use crate::projects::{Bin, EntityEnvelope, EntityId, Revision};
    for revision in ["", "+1", "01", "-1", "18446744073709551616"] {
        assert!(Revision::parse(revision).is_err());
    }
    assert!(serde_json::from_value::<Revision>(serde_json::json!(1)).is_err());
    assert!(EntityId::parse("not-a-server-uuid").is_err());
    let id = "11111111-1111-4111-8111-111111111111";
    let mut read = Request::query(
        "projects.inspect",
        serde_json::json!({"projection":"summary"}),
    );
    read.project = Some(ProjectRef {
        id: id.into(),
        expected_revision: None,
    });
    read.validate().unwrap();
    assert!(
        serde_json::to_value(&read).unwrap()["project"]
            .get("expected_revision")
            .is_none()
    );
    let mut null_revision = serde_json::to_value(&read).unwrap();
    null_revision["project"]["expected_revision"] = Value::Null;
    assert!(serde_json::from_value::<Request>(null_revision).is_err());
    read.project.as_mut().unwrap().expected_revision = Some("0".into());
    assert!(read.validate().is_err());
    read.command.id = "clips.move".into();
    read.validate().unwrap();
    read.command.id = "jobs.list".into();
    assert!(read.validate().is_err());
    read.command.id = "projects.list".into();
    assert!(read.validate().is_err());
    let catalog = Request::query("projects.list", serde_json::json!({"limit":64}));
    catalog.validate().unwrap();
    let descriptor = descriptor("projects.list").unwrap();
    assert_eq!(descriptor.project_context, ProjectContextRule::Forbidden);
    assert!(matches!(descriptor.state_class, StateClass::Query));
    assert!(ACTIVE_COMMANDS.contains(&"projects.list"));
    assert!(parse::<crate::views::PageInput>(serde_json::json!({"project_id":id})).is_err());
    let mut entity = EntityEnvelope::new(
        &crate::projects::ProjectId::parse(id).unwrap(),
        EntityId::parse(id).unwrap(),
        "bin",
        None,
        "Opaque extension".into(),
        &Bin {
            member_count: 0,
            locked: false,
        },
    )
    .unwrap();
    entity.payload_json = r#"{"member_count":0,"locked":false,"future":{"integer":900719925474099312345678901,"decimal":0.123456789012345678901}}"#.into();
    entity.payload_sha256 = crate::projects::hash(entity.payload_json.as_bytes());
    entity
        .update(&Bin {
            member_count: 1,
            locked: false,
        })
        .unwrap();
    assert!(entity.payload_json.contains("900719925474099312345678901"));
    assert!(entity.payload_json.contains("0.123456789012345678901"));
    assert_eq!(entity.payload::<Bin>("bin").unwrap().member_count, 1);
    let original = entity.bytes().unwrap();
    assert!(
        entity
            .update(
                &serde_json::json!({"oversized": "x".repeat(crate::projects::MAX_PAYLOAD_BYTES)})
            )
            .is_err()
    );
    assert_eq!(
        entity.bytes().unwrap(),
        original,
        "A rejected overlay must retain the exact original envelope"
    );
    // I5: opaque extensions must reject ambiguity before any known-field overlay.
    let mut duplicate_failures = Vec::new();
    for (case, payload) in [
        (
            "duplicate_unknown",
            r#"{"member_count":0,"locked":false,"future":1,"future":2}"#,
        ),
        (
            "nested_object",
            r#"{"member_count":0,"locked":false,"future":{"exact":900719925474099312345678901,"exact":2}}"#,
        ),
        (
            "nested_array",
            r#"{"member_count":0,"locked":false,"future":[{"a":1,"a":2}]}"#,
        ),
        (
            "escaped_duplicate",
            r#"{"member_count":0,"locked":false,"future":{"a":1,"\u0061":2}}"#,
        ),
    ] {
        let mut ambiguous = entity.clone();
        ambiguous.payload_json = payload.into();
        ambiguous.payload_sha256 = crate::projects::hash(payload.as_bytes());
        let original_payload = ambiguous.payload_json.clone();
        let original_hash = ambiguous.payload_sha256.clone();
        let validation = ambiguous.validate();
        let update = ambiguous.update(&Bin {
            member_count: 2,
            locked: false,
        });
        if validation.is_ok()
            || update.is_ok()
            || ambiguous.payload_json != original_payload
            || ambiguous.payload_sha256 != original_hash
        {
            duplicate_failures.push(format!(
                "{case}: validation_rejected={}, update_rejected={}, original_bytes_preserved={}",
                validation.is_err(),
                update.is_err(),
                ambiguous.payload_json == original_payload
                    && ambiguous.payload_sha256 == original_hash
            ));
        }
    }
    assert!(
        duplicate_failures.is_empty(),
        "Opaque duplicate-key preservation failures: {duplicate_failures:#?}"
    );
    // Raw top-level fields must use the JSON reader directly, as payload overlays do.
    use crate::projects::{ProjectHeader, ProjectId};
    use serde_json::value::RawValue;
    use std::collections::BTreeMap;
    let opaque = r#"{ "integer":900719925474099312345678901,"decimal":0.123456789012345678901,"escaped":"\u0061","nested":[{"number":1e+03,"text":"\u0062"}] }"#;
    let empty_envelope = entity.bytes().unwrap();
    let empty_decoded: EntityEnvelope = serde_json::from_str(&empty_envelope).unwrap();
    assert!(empty_decoded.extensions.is_empty());
    assert_eq!(empty_decoded.bytes().unwrap(), empty_envelope);
    let mut raw_entity = entity.clone();
    raw_entity.extensions.insert(
        "future_optional".into(),
        serde_json::from_str(opaque).unwrap(),
    );
    let encoded = raw_entity.bytes().unwrap();
    assert!(encoded.contains(opaque));
    let mut decoded: EntityEnvelope = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.extensions["future_optional"].get(), opaque);
    assert_eq!(decoded.bytes().unwrap(), encoded);
    assert_eq!(decoded.id.as_str(), id);
    assert_eq!(decoded.project_id.as_str(), id);
    assert_eq!(decoded.owner_id, None);
    decoded
        .update(&Bin {
            member_count: 3,
            locked: false,
        })
        .unwrap();
    assert_eq!(decoded.extensions["future_optional"].get(), opaque);
    assert_eq!(decoded.payload::<Bin>("bin").unwrap().member_count, 3);
    let fields: BTreeMap<String, Box<RawValue>> = serde_json::from_str(&encoded).unwrap();
    for required in [
        "envelope_version",
        "id",
        "project_id",
        "kind",
        "kind_version",
        "enabled",
        "references",
        "semantic_scope",
        "label",
        "payload_json",
        "payload_sha256",
    ] {
        let mut missing = fields.clone();
        assert!(missing.remove(required).is_some());
        let raw = serde_json::to_string(&missing).unwrap();
        assert!(
            serde_json::from_str::<EntityEnvelope>(&raw).is_err(),
            "Missing required envelope field {required}"
        );
    }
    for (field, invalid) in [
        ("envelope_version", "\"1\""),
        ("id", "1"),
        ("project_id", "false"),
        ("kind", "0"),
        ("kind_version", "null"),
        ("owner_id", "1"),
        ("enabled", "0"),
        ("references", "{}"),
        ("semantic_scope", "false"),
        ("label", "null"),
        ("payload_json", "0"),
        ("payload_sha256", "false"),
    ] {
        let mut malformed = fields.clone();
        malformed.insert(field.into(), serde_json::from_str(invalid).unwrap());
        let raw = serde_json::to_string(&malformed).unwrap();
        assert!(
            serde_json::from_str::<EntityEnvelope>(&raw).is_err(),
            "Malformed envelope field {field}"
        );
    }
    let mut missing_owner = fields.clone();
    missing_owner.remove("owner_id");
    let missing_owner: EntityEnvelope =
        serde_json::from_str(&serde_json::to_string(&missing_owner).unwrap()).unwrap();
    assert_eq!(missing_owner.owner_id, None);
    assert_eq!(missing_owner.extensions["future_optional"].get(), opaque);
    let mut explicit_owner = fields.clone();
    explicit_owner.insert(
        "owner_id".into(),
        serde_json::from_str(&format!("\"{id}\"")).unwrap(),
    );
    let explicit_owner: EntityEnvelope =
        serde_json::from_str(&serde_json::to_string(&explicit_owner).unwrap()).unwrap();
    assert_eq!(
        explicit_owner.owner_id.as_ref().map(EntityId::as_str),
        Some(id)
    );
    for duplicate in [
        format!("\"id\":\"{id}\""),
        "\"owner_id\":null".into(),
        format!("\"future_optional\":{opaque}"),
    ] {
        let raw = format!("{{{duplicate},{}", &encoded[1..]);
        assert!(serde_json::from_str::<EntityEnvelope>(&raw).is_err());
    }
    let mut future_entity = raw_entity.clone();
    future_entity.envelope_version = 2;
    let future_entity: EntityEnvelope =
        serde_json::from_str(&future_entity.bytes().unwrap()).unwrap();
    assert_eq!(future_entity.envelope_version, 2);
    assert_eq!(future_entity.extensions["future_optional"].get(), opaque);
    assert_eq!(
        future_entity.semantics().unwrap_err().code,
        "PROJECT_READ_ONLY"
    );

    let project = ProjectId::parse(id).unwrap();
    let mut header = ProjectHeader {
        envelope_version: 1,
        schema_major: 1,
        id: project.clone(),
        creator: "codec-owner".into(),
        name: "Raw header fields".into(),
        revision: Revision(0),
        root_bin_id: EntityId::parse(id).unwrap(),
        entity_count: 1,
        sequence_count: 0,
        history_root: format!("project-history/{project}"),
        materialized_revision: Revision(0),
        change_digest: String::new(),
        compatibility: "supported".into(),
        extensions: BTreeMap::new(),
    };
    let empty_header = serde_json::to_string(&header).unwrap();
    let empty_decoded: ProjectHeader = serde_json::from_str(&empty_header).unwrap();
    assert!(empty_decoded.extensions.is_empty());
    assert_eq!(serde_json::to_string(&empty_decoded).unwrap(), empty_header);
    header.extensions.insert(
        "future_optional".into(),
        serde_json::from_str(opaque).unwrap(),
    );
    let encoded = serde_json::to_string(&header).unwrap();
    assert!(encoded.contains(opaque));
    let decoded: ProjectHeader = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.extensions["future_optional"].get(), opaque);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), encoded);
    assert_eq!(decoded.id, project);
    assert_eq!(decoded.creator, "codec-owner");
    assert_eq!(decoded.root_bin_id.as_str(), id);
    assert_eq!(decoded.revision, Revision(0));
    assert_eq!(decoded.materialized_revision, Revision(0));
    assert_eq!(decoded.entity_count, 1);
    assert_eq!(decoded.sequence_count, 0);
    decoded.writable().unwrap();
    let fields: BTreeMap<String, Box<RawValue>> = serde_json::from_str(&encoded).unwrap();
    for required in [
        "envelope_version",
        "schema_major",
        "id",
        "creator",
        "name",
        "revision",
        "root_bin_id",
        "entity_count",
        "sequence_count",
        "history_root",
        "materialized_revision",
        "change_digest",
        "compatibility",
    ] {
        let mut missing = fields.clone();
        assert!(missing.remove(required).is_some());
        let raw = serde_json::to_string(&missing).unwrap();
        assert!(
            serde_json::from_str::<ProjectHeader>(&raw).is_err(),
            "Missing required header field {required}"
        );
    }
    for (field, invalid) in [
        ("envelope_version", "null"),
        ("schema_major", "\"1\""),
        ("id", "1"),
        ("creator", "false"),
        ("name", "0"),
        ("revision", "0"),
        ("root_bin_id", "false"),
        ("entity_count", "-1"),
        ("sequence_count", "\"0\""),
        ("history_root", "null"),
        ("materialized_revision", "0"),
        ("change_digest", "false"),
        ("compatibility", "[]"),
    ] {
        let mut malformed = fields.clone();
        malformed.insert(field.into(), serde_json::from_str(invalid).unwrap());
        let raw = serde_json::to_string(&malformed).unwrap();
        assert!(
            serde_json::from_str::<ProjectHeader>(&raw).is_err(),
            "Malformed header field {field}"
        );
    }
    for duplicate in [
        format!("\"id\":\"{id}\""),
        format!("\"future_optional\":{opaque}"),
    ] {
        let raw = format!("{{{duplicate},{}", &encoded[1..]);
        assert!(serde_json::from_str::<ProjectHeader>(&raw).is_err());
    }
    for raw in ["[]", "null", "true", "1"] {
        assert!(serde_json::from_str::<EntityEnvelope>(raw).is_err());
        assert!(serde_json::from_str::<ProjectHeader>(raw).is_err());
    }
    for (envelope, schema) in [(2, 1), (1, 2)] {
        let mut future = header.clone();
        future.envelope_version = envelope;
        future.schema_major = schema;
        let raw = serde_json::to_string(&future).unwrap();
        let future: ProjectHeader = serde_json::from_str(&raw).unwrap();
        assert_eq!(future.envelope_version, envelope);
        assert_eq!(future.schema_major, schema);
        assert_eq!(future.extensions["future_optional"].get(), opaque);
        assert_eq!(serde_json::to_string(&future).unwrap(), raw);
        assert_eq!(future.writable().unwrap_err().code, "PROJECT_READ_ONLY");
    }
    let mut inconsistent = header.clone();
    inconsistent.materialized_revision = Revision(1);
    let inconsistent: ProjectHeader =
        serde_json::from_str(&serde_json::to_string(&inconsistent).unwrap()).unwrap();
    assert_eq!(inconsistent.writable().unwrap_err().code, "PROJECT_CORRUPT");
}
