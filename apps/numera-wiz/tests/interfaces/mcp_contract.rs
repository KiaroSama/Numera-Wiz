//! Validate MCP schema pages against the actual stdio JSON-RPC wire.

pub(super) fn project_mcp_output_contract(pages: &[rmcp::model::ListToolsResult]) {
    use serde_json::Value;
    use std::collections::BTreeSet;
    assert!(
        pages.len() > 1,
        "MCP_TOOL_PAGINATION_REGRESSION_NOT_EXERCISED"
    );
    for (index, page) in pages.iter().enumerate() {
        assert!(!page.tools.is_empty());
        assert_eq!(page.next_cursor.is_some(), index + 1 < pages.len());
        assert!(
            serde_json::to_vec(page).unwrap().len() <= nw_domain::commands::MAX_RESULT_BYTES,
            "MCP_TOOL_PAGE_BYTE_BOUND"
        );
    }
    let tools: Vec<_> = pages.iter().flat_map(|page| &page.tools).collect();
    let actual: BTreeSet<_> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    let expected: BTreeSet<_> = nw_service::ACTIVE_COMMANDS.iter().copied().collect();
    assert!(
        tools.len() == actual.len() && actual == expected,
        "MCP_COMPLETE_ACTIVE_ID_SET"
    );
    let family = [
        "projects.create",
        "assets.labels.update",
        "assets.availability.scan",
        "assets.timecode.inspect",
        "assets.timecode.update",
        "projects.list",
        "projects.inspect",
        "sequences.create",
        nw_domain::projects::subsequence::COMMAND,
        "sequences.inspect",
        nw_domain::projects::mix_peak::COMMAND,
        "clips.place",
        "clips.move",
        "clips.link",
        "clips.unlink",
        "clips.split",
        nw_domain::projects::add_edit::COMMAND,
        "clips.join_through_edit",
        nw_domain::projects::through_edits::JOIN,
        nw_domain::projects::clipboard::APPLY_PICTURE_ATTRIBUTES,
        "timeline.through_edits.list",
        "timeline.navigate_gap",
        "markers.export",
        "timeline.reverse_match_frame",
        nw_domain::projects::frame_match::COMMAND,
        "clips.trim",
        "clips.slip",
        "clips.slide",
        "clips.set_locked",
        nw_domain::projects::clip_participation::COMMAND,
        "tracks.set_enabled",
        "tracks.set_locked",
        nw_domain::projects::track_remove::COMMAND,
        "mixer.set_track_gain",
        nw_domain::projects::clip_gain::COMMAND,
        "timeline.remove_gap",
        "captions.update_srt",
        "captions.export_srt",
        "captions.export_vtt",
        "captions.split",
        "captions.update",
        "captions.merge",
        "captions.remove",
        "captions.add",
        "captions.move",
        "clips.remove",
        "history.undo",
        "history.redo",
    ];
    for id in family {
        let tool = tools.iter().find(|tool| tool.name == id).unwrap();
        let schema = tool
            .output_schema
            .as_ref()
            .expect("MCP_CANONICAL_OUTPUT_SCHEMA_MISSING");
        let root = Value::Object(schema.as_ref().clone());
        assert_eq!(root["type"], "object");
        assert_eq!(root["additionalProperties"], false);
        let required: BTreeSet<_> = root["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field.as_str().unwrap())
            .collect();
        assert_eq!(required, BTreeSet::from(["request_id", "ok"]));
        assert_eq!(root["properties"]["result"]["$ref"], "#/$defs/Result");
        assert_eq!(root["properties"]["error"]["$ref"], "#/$defs/Error");
        let branches = root["oneOf"].as_array().unwrap();
        assert_eq!(branches.len(), 2);
        for (ok, payload, forbidden) in [(true, "result", "error"), (false, "error", "result")] {
            assert!(
                branches.contains(&serde_json::json!({
                    "required":[payload], "properties":{"ok":{"const":ok}},
                    "not":{"required":[forbidden]}
                })),
                "MCP_OUTPUT_PAYLOAD_BRANCH {id} {payload}"
            );
        }
        assert!(root["$defs"]["Result"].is_object() && root["$defs"]["Error"].is_object());
        project_mcp_local_references(&root).expect("MCP_OUTPUT_REFERENCE_CONTRACT");
        let serialized = serde_json::to_value(tool).unwrap();
        let requirement = &serialized["_meta"]["numera-wiz/authorization_requirements"];
        assert_eq!(requirement["schema_version"], 1);
        assert_eq!(requirement["command_id"], id);
        if id == nw_domain::projects::clip_participation::COMMAND {
            let input = Value::Object(tool.input_schema.as_ref().clone());
            let params = &input["properties"]["params"];
            assert_eq!(params["additionalProperties"], false);
            assert_eq!(
                params["properties"]["enabled"]["oneOf"],
                serde_json::json!([{"type":"boolean"},{"const":"toggle_each"}])
            );
            assert_eq!(params["properties"]["clip_ids"]["minItems"], 1);
            assert_eq!(params["properties"]["clip_ids"]["maxItems"], 128);
            assert_eq!(requirement["project_action"], "edit");
            assert_eq!(
                input["properties"]["context"]["properties"]["project"]["required"],
                serde_json::json!(["id", "expected_revision"])
            );
        }
        if id == nw_domain::projects::track_remove::COMMAND {
            assert_eq!(requirement["project_action"], "edit");
            assert_eq!(
                requirement["request_gates"],
                serde_json::json!([
                    "current_policy",
                    "project_context",
                    "project_rights",
                    "request_parameters",
                    "expected_revision",
                    "writer_lease",
                    "affected_scope"
                ])
            );
            let input = Value::Object(tool.input_schema.as_ref().clone());
            let params = &input["properties"]["params"];
            assert_eq!(params["additionalProperties"], false);
            let required: BTreeSet<_> = params["required"]
                .as_array()
                .unwrap()
                .iter()
                .map(|field| field.as_str().unwrap())
                .collect();
            assert_eq!(
                required,
                BTreeSet::from([
                    "sequence_id",
                    "track_ids",
                    "content_policy",
                    "reroute_policy"
                ])
            );
            assert_eq!(params["properties"]["track_ids"]["minItems"], 1);
            assert_eq!(params["properties"]["track_ids"]["maxItems"], 1);
            assert_eq!(
                params["properties"]["content_policy"]["const"],
                "require_empty"
            );
            assert_eq!(
                params["properties"]["reroute_policy"]["const"],
                "reject_dependents"
            );
            assert_eq!(
                input["properties"]["context"]["properties"]["project"]["required"],
                serde_json::json!(["id", "expected_revision"])
            );
        }
        assert!(
            requirement.get("policy_revision").is_none()
                && serialized["_meta"].get("authorization").is_none()
        );
    }
    eprintln!(
        "MCP_SCHEMA_SIZE kind=standard_list_tools_result pages={} project_outputs={}",
        pages.len(),
        family.len()
    );
    let literal_data = serde_json::json!({
        "$defs":{"value":{"type":"string"}},
        "properties":{"$ref":{"type":"string"},"real":{"$ref":"#/$defs/value"}},
        "const":{"$ref":"literal text"},
        "enum":[{"$dynamicRef":"literal text"}],
        "default":{"$ref":"#/data-is-not-a-schema"},
        "examples":[{"$ref":"literal text"}],
        "anyOf":[true,{"not":false}]
    });
    assert!(project_mcp_local_references(&literal_data).is_ok());
    for invalid in [
        serde_json::json!({"properties":{"value":{"$ref":"https://example.invalid/schema"}}}),
        serde_json::json!({"items":{"$ref":"#/$defs/missing"}}),
        serde_json::json!({"allOf":[{"$dynamicRef":"#/$defs/missing"}]}),
        serde_json::json!({"title":"literal text","items":{"$ref":"#/title"}}),
    ] {
        assert!(project_mcp_local_references(&invalid).is_err());
    }
}

fn project_mcp_local_references(root: &serde_json::Value) -> Result<(), &'static str> {
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if node.is_boolean() {
            continue;
        }
        let object = node.as_object().ok_or("MCP_INVALID_OUTPUT_SCHEMA")?;
        for (keyword, value) in object {
            match keyword.as_str() {
                "$ref" | "$dynamicRef" => {
                    let pointer = value
                        .as_str()
                        .and_then(|text| text.strip_prefix('#'))
                        .ok_or("MCP_NONLOCAL_OUTPUT_REF")?;
                    let target = root.pointer(pointer).ok_or("MCP_DANGLING_OUTPUT_REF")?;
                    if !target.is_object() && !target.is_boolean() {
                        return Err("MCP_OUTPUT_REF_IS_NOT_SCHEMA");
                    }
                }
                "$defs" | "definitions" | "properties" | "patternProperties"
                | "dependentSchemas" => {
                    pending.extend(
                        value
                            .as_object()
                            .ok_or("MCP_INVALID_OUTPUT_SCHEMA_MAP")?
                            .values(),
                    );
                }
                "allOf" | "anyOf" | "oneOf" | "prefixItems" => {
                    pending.extend(value.as_array().ok_or("MCP_INVALID_OUTPUT_SCHEMA_ARRAY")?);
                }
                "items"
                | "additionalProperties"
                | "unevaluatedProperties"
                | "propertyNames"
                | "contains"
                | "not"
                | "if"
                | "then"
                | "else"
                | "unevaluatedItems"
                | "contentSchema" => {
                    pending.push(value);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

pub(super) async fn project_mcp_wire_pages(
    root: &std::path::Path,
    expected: &[rmcp::model::ListToolsResult],
) -> Vec<u8> {
    use tokio::io::AsyncWriteExt;
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_numera-wiz"))
            .arg("--data-dir").arg(root).arg("bridge")
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null()).kill_on_drop(true).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = tokio::io::BufReader::new(child.stdout.take().unwrap());
        input.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"r4-initialize\",\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\",\"capabilities\":{},\"clientInfo\":{\"name\":\"numera-wiz-wire-contract\",\"version\":\"1\"}}}\n").await.unwrap();
        input.flush().await.unwrap();
        let initialized = project_mcp_wire_line(&mut output).await;
        let initialized: serde_json::Value = serde_json::from_slice(&initialized).unwrap();
        assert_eq!(initialized["id"], "r4-initialize");
        assert!(initialized.get("error").is_none());
        assert_eq!(initialized["result"]["protocolVersion"], "2025-11-25");
        input.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n").await.unwrap();
        let mut first_page = None;
        let mut cursor = None::<String>;
        for (index, page) in expected.iter().enumerate() {
            let page_id = format!("r4-tools-{index}");
            let mut request = serde_json::json!({"jsonrpc":"2.0","id":&page_id,"method":"tools/list"});
            if let Some(cursor) = cursor.as_deref() {
                request["params"] = serde_json::json!({"cursor": cursor});
            }
            let mut payload = serde_json::to_vec(&request).unwrap();
            payload.push(b'\n');
            input.write_all(&payload).await.unwrap();
            input.flush().await.unwrap();
            let frame = project_mcp_wire_line(&mut output).await;
            let value: serde_json::Value = serde_json::from_slice(&frame).unwrap();
            assert_eq!(value["jsonrpc"], "2.0");
            assert_eq!(value["id"], page_id);
            assert!(value.get("error").is_none());
            assert!(value["result"] == serde_json::to_value(page).unwrap(), "MCP_ACTUAL_WIRE_STATIC_PAGE_DIFFERS");
            cursor = value["result"]["nextCursor"].as_str().map(str::to_owned);
            eprintln!("MCP_SCHEMA_SIZE kind=actual_stdio_jsonrpc_line bytes={}", frame.len());
            if index == 0 {
                first_page = Some(frame);
            }
        }
        assert!(cursor.is_none());
        input.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"bad-cursor\",\"method\":\"tools/list\",\"params\":{\"cursor\":\"invalid\"}}\n").await.unwrap();
        input.flush().await.unwrap();
        let frame = project_mcp_wire_line(&mut output).await;
        let value: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        assert_eq!(value["id"], "bad-cursor");
        assert_eq!(value["error"]["code"], -32602);
        drop(input);
        assert!(child.wait().await.unwrap().success(), "MCP_WIRE_BRIDGE_DID_NOT_EXIT");
        first_page.expect("MCP_FIRST_WIRE_PAGE_MISSING")
    }).await.expect("MCP_ACTUAL_WIRE_DEADLINE")
}

async fn project_mcp_wire_line<T: tokio::io::AsyncBufRead + Unpin>(reader: &mut T) -> Vec<u8> {
    use tokio::io::AsyncBufReadExt;
    let mut frame = Vec::new();
    loop {
        let available = reader.fill_buf().await.unwrap();
        assert!(!available.is_empty(), "MCP_WIRE_UNEXPECTED_EOF");
        let newline = available.iter().position(|byte| *byte == b'\n');
        let take = newline.map_or(available.len(), |index| index + 1);
        assert!(
            frame.len() + take <= nw_domain::commands::MAX_RESULT_BYTES,
            "MCP_ACTUAL_JSONRPC_BYTE_BOUND"
        );
        frame.extend_from_slice(&available[..take]);
        reader.consume(take);
        if newline.is_some() {
            return frame;
        }
    }
}
