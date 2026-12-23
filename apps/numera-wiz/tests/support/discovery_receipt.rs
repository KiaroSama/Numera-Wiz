//! Exact hosted observation of discovery contracts over the real CLI and MCP transports.
#[path = "effect_availability.rs"]
mod effect_availability;

use rmcp::{
    RoleClient,
    model::{CallToolRequestParams, ListToolsResult, PaginatedRequestParams},
    service::RunningService,
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const SAMPLE: &str = "projects.inspect";
const MAX_COMPLETE_TOOL_BYTES: usize = 8 * 1024 * 1024;

pub(super) async fn tool_pages(client: &RunningService<RoleClient, ()>) -> Vec<ListToolsResult> {
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut next = None;
        let mut pages = Vec::new();
        let mut cursors = BTreeSet::new();
        let mut total = 0;
        for _ in nw_service::ACTIVE_COMMANDS {
            let page = client.list_tools(next.take()).await.unwrap();
            assert!(!page.tools.is_empty());
            let bytes = serde_json::to_vec(&page).unwrap().len();
            assert!(bytes < nw_domain::commands::MAX_RESULT_BYTES);
            total += bytes;
            assert!(total <= MAX_COMPLETE_TOOL_BYTES);
            let cursor = page.next_cursor.clone();
            pages.push(page);
            let Some(cursor) = cursor else { return pages };
            assert!(cursors.insert(cursor.clone()), "MCP_REPEATED_CURSOR");
            next = Some(PaginatedRequestParams::default().with_cursor(Some(cursor)));
        }
        panic!("MCP tools/list did not settle within the active registry size");
    })
    .await
    .expect("MCP discovery page deadline expired")
}

fn result(response: Value) -> Value {
    assert_eq!(response["ok"], true);
    assert!(response["receipt_id"].is_null());
    let result = response["result"].clone();
    assert!(result.is_object());
    result
}

async fn mcp_result(
    peer: &RunningService<RoleClient, ()>,
    name: &'static str,
    params: Value,
) -> Value {
    let request = CallToolRequestParams::new(name).with_arguments(rmcp::object!({"params":params}));
    let response = tokio::time::timeout(Duration::from_secs(15), peer.call_tool(request))
        .await
        .unwrap()
        .unwrap();
    result(serde_json::to_value(response).unwrap()["structuredContent"].clone())
}

async fn cli_result(root: &Path, args: &[&str]) -> Value {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_numera-wiz"));
    command
        .arg("--data-dir")
        .arg(root)
        .args(["--access-profile", "agent", "commands"])
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let response = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .unwrap()
        .unwrap();
    assert!(response.status.success());
    assert!(response.stdout.len() <= nw_domain::commands::MAX_RESULT_BYTES);
    result(serde_json::from_slice(&response.stdout).unwrap())
}

pub(super) struct Observation {
    catalog: Value,
    descriptor: Value,
    tools: BTreeMap<String, Value>,
    page_bytes: Vec<usize>,
}

impl Observation {
    pub(super) async fn capture(
        peer: &RunningService<RoleClient, ()>,
        catalog: Value,
        pages: &[ListToolsResult],
    ) -> Self {
        let mut tools = BTreeMap::new();
        for tool in pages.iter().flat_map(|page| &page.tools) {
            assert!(
                tools
                    .insert(tool.name.to_string(), serde_json::to_value(tool).unwrap())
                    .is_none(),
                "Repeated MCP tool"
            );
        }
        let descriptor = mcp_result(peer, "commands.schema", json!({"id":SAMPLE})).await;
        let page_bytes = pages
            .iter()
            .map(|page| serde_json::to_vec(page).unwrap().len())
            .collect();
        Self {
            catalog,
            descriptor,
            tools,
            page_bytes,
        }
    }

    pub(super) async fn from_http(peer: &RunningService<RoleClient, ()>) -> Self {
        let pages = tool_pages(peer).await;
        let catalog = mcp_result(peer, "commands.list", json!({})).await;
        Self::capture(peer, catalog, &pages).await
    }

    fn digest_facts(&self) -> Value {
        json!({
            "catalog_sha256":normalized_sha256(&self.catalog),
            "schema_sample_sha256":normalized_sha256(&self.descriptor),
            "all_tool_contracts_sha256":normalized_sha256(&self.tools),
            "page_bytes":self.page_bytes
        })
    }
}

fn normalized_sha256(value: &impl Serialize) -> String {
    fn sorted(value: Value) -> Value {
        match value {
            Value::Object(object) => Value::Object(
                object
                    .into_iter()
                    .collect::<BTreeMap<_, _>>()
                    .into_iter()
                    .map(|(key, value)| (key, sorted(value)))
                    .collect(),
            ),
            Value::Array(values) => Value::Array(values.into_iter().map(sorted).collect()),
            other => other,
        }
    }
    let bytes = serde_json::to_vec(&sorted(serde_json::to_value(value).unwrap())).unwrap();
    hex::encode(Sha256::digest(bytes))
}

fn file_sha256(path: &Path) -> String {
    nw_platform::files::identity(path, &CancellationToken::new())
        .unwrap()
        .sha256
}

fn compare_tool_inputs(catalog: &[Value], tools: &BTreeMap<String, Value>) -> String {
    let mut checked = BTreeMap::new();
    for row in catalog {
        let id = row["id"].as_str().expect("Catalog command ID");
        let tool = &tools[id];
        let descriptor = result(
            serde_json::to_value(nw_service::CommandService.dispatch(
                nw_service::Principal::DiscoveryAgent,
                nw_domain::commands::Request::query("commands.schema", json!({"id":id})),
            ))
            .expect("Canonical command schema response"),
        );
        assert_eq!(descriptor["id"], id);
        assert_eq!(tool["description"], row["label"], "{id} label");
        assert_eq!(
            tool["_meta"]["numera-wiz/authorization_requirements"],
            descriptor["authorization_requirements"],
            "{id} authorization requirements"
        );

        let wire = &tool["inputSchema"];
        let fields = wire["properties"].as_object().expect("MCP input fields");
        let mut params = fields["params"].clone();
        if let Some(definitions) = wire.get("$defs") {
            params["$defs"] = definitions.clone();
        }
        assert_eq!(params, descriptor["params_schema"], "{id} params");
        assert_eq!(wire["additionalProperties"], false, "{id} input boundary");
        let context = &fields["context"];
        assert_eq!(context["type"], "object", "{id} context type");
        assert_eq!(
            context["additionalProperties"], false,
            "{id} context boundary"
        );
        let project = context["properties"].get("project");
        let mut required = vec!["params"];
        match descriptor["project_context"].as_str() {
            None => {
                assert!(project.is_none(), "{id} unexpected project");
                assert!(context.get("required").is_none(), "{id} context required");
            }
            Some(rule @ ("required_read" | "required_write")) => {
                required.push("context");
                let mut project_fields = vec!["id"];
                let project = project.expect("MCP project context");
                assert_eq!(project["type"], "object", "{id} project type");
                assert_eq!(project["properties"]["id"]["format"], "uuid", "{id} ID");
                assert_eq!(
                    project["additionalProperties"], false,
                    "{id} project boundary"
                );
                if rule == "required_write" {
                    project_fields.push("expected_revision");
                    assert_eq!(
                        project["properties"]["expected_revision"]["pattern"], "^(0|[1-9][0-9]*)$",
                        "{id} expected revision"
                    );
                } else {
                    assert!(
                        project["properties"].get("expected_revision").is_none(),
                        "{id} unexpected revision input"
                    );
                }
                let project_properties = project["properties"]
                    .as_object()
                    .expect("MCP project properties")
                    .keys()
                    .map(String::as_str)
                    .collect::<BTreeSet<_>>();
                assert_eq!(
                    project_properties,
                    project_fields.iter().copied().collect::<BTreeSet<_>>(),
                    "{id} declared project fields"
                );
                assert_eq!(
                    project["required"],
                    json!(project_fields),
                    "{id} project fields"
                );
                assert_eq!(
                    context["required"],
                    json!(["project"]),
                    "{id} project context"
                );
            }
            Some(other) => panic!("{id} has unhandled project context: {other}"),
        }
        let credential_delivery = matches!(id, "access.tokens.issue" | "access.credentials.issue");
        if credential_delivery {
            required.push("credential_file");
            assert_eq!(
                fields["credential_file"]["type"], "string",
                "{id} output file"
            );
        }
        assert_eq!(
            fields.len(),
            2 + usize::from(credential_delivery),
            "{id} envelope"
        );
        assert_eq!(wire["required"], json!(required), "{id} required fields");
        assert!(checked.insert(id, params).is_none(), "{id} repeated schema");
    }
    normalized_sha256(&checked)
}

pub(super) async fn compare_and_retain(
    root: &Path,
    stdio: Observation,
    http: Observation,
    wire_page: &[u8],
) {
    let cli = cli_result(root, &["list"]).await;
    let cli_descriptor = cli_result(root, &["schema", SAMPLE]).await;
    assert_eq!(cli, stdio.catalog);
    assert_eq!(cli, http.catalog);
    let unavailable_effects = effect_availability::observe(&cli);
    assert_eq!(
        unavailable_effects,
        effect_availability::observe(&stdio.catalog)
    );
    assert_eq!(
        unavailable_effects,
        effect_availability::observe(&http.catalog)
    );
    for unavailable in unavailable_effects
        .as_array()
        .expect("Unavailable effect records")
    {
        let id = unavailable["capability_id"]
            .as_str()
            .expect("Effect capability ID");
        assert!(
            !stdio.tools.contains_key(id),
            "{id} appeared in stdio tools/list"
        );
        assert!(
            !http.tools.contains_key(id),
            "{id} appeared in HTTP tools/list"
        );
    }
    assert!(
        stdio.tools == http.tools,
        "MCP transport tool contracts differ"
    );
    assert_eq!(cli_descriptor, stdio.descriptor);
    assert_eq!(cli_descriptor, http.descriptor);
    assert_eq!(cli_descriptor["id"], SAMPLE);
    assert_eq!(
        cli["registry_fingerprint"],
        nw_domain::commands::registry_fingerprint()
    );
    let catalog = cli["commands"].as_array().unwrap();
    let ids = catalog
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    let mcp_ids = stdio
        .tools
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    assert_eq!(catalog.len(), ids.len());
    assert_eq!(ids, mcp_ids);
    assert_eq!(ids, nw_service::ACTIVE_COMMANDS.iter().copied().collect());
    let tool_inputs_sha256 = compare_tool_inputs(catalog, &stdio.tools);
    let wire_schema = &stdio.tools[SAMPLE]["inputSchema"];
    let mut canonical_params = wire_schema["properties"]["params"].clone();
    if let Some(definitions) = wire_schema.get("$defs") {
        canonical_params["$defs"] = definitions.clone();
    }
    assert_eq!(canonical_params, cli_descriptor["params_schema"]);

    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return;
    }
    let env = |name| std::env::var(name).unwrap();
    let source = env("NW_SOURCE_SHA");
    assert_eq!(Some(source.as_str()), option_env!("NW_SOURCE_SHA"));
    assert_eq!(source.len(), 40);
    assert!(
        source
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    );
    let positive_number = |name| {
        let value = env(name).parse::<u64>().unwrap();
        assert!(value > 0);
        value
    };
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
        _ => panic!("Unexpected hosted discovery platform"),
    };
    assert_eq!(env("NW_SCHEMA_VALIDATOR_TARGET"), target);
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/interface-evidence");
    assert!(!wire_page.is_empty() && wire_page.len() <= nw_domain::commands::MAX_RESULT_BYTES);
    std::fs::create_dir_all(&evidence).unwrap();
    let mut static_catalog = cli.clone();
    let authorization = static_catalog
        .as_object_mut()
        .unwrap()
        .remove("authorization")
        .unwrap();
    let receipt = json!({
        "schema_version":1,
        "scope":"scoped_cli_and_mcp_discovery",
        "source_obligations":["R08","R12","R19","D6-J04"],
        "repository":env("GITHUB_REPOSITORY"),
        "event":env("GITHUB_EVENT_NAME"),
        "source_sha":source,
        "run_id":positive_number("GITHUB_RUN_ID"),
        "attempt":positive_number("GITHUB_RUN_ATTEMPT"),
        "job":env("GITHUB_JOB"),
        "target":target,
        "application_sha256":file_sha256(Path::new(env!("CARGO_BIN_EXE_numera-wiz"))),
        "harness_sha256":file_sha256(&std::env::current_exe().unwrap()),
        "normalization":"recursively_sort_object_keys_preserve_array_order",
        "profile":"agent",
        "registry_fingerprint":cli["registry_fingerprint"],
        "catalog_command_count":ids.len(),
        "documented_unavailable_effects":unavailable_effects,
        "static_catalog_sha256":normalized_sha256(&static_catalog),
        "authorization_sha256":normalized_sha256(&authorization),
        "schema_sample_id":SAMPLE,
        "sample_mcp_input_params_sha256":normalized_sha256(&canonical_params),
        "canonical_tool_inputs":{"command_count":ids.len(),"schema_sha256":tool_inputs_sha256},
        "cli":{
            "catalog_sha256":normalized_sha256(&cli),
            "schema_sample_sha256":normalized_sha256(&cli_descriptor)
        },
        "stdio":stdio.digest_facts(),
        "streamable_http":http.digest_facts(),
        "first_stdio_wire_page":{"bytes":wire_page.len(),"sha256":hex::encode(Sha256::digest(wire_page))},
        "qualifies_tool_execution":false
    });
    let encoded = serde_json::to_vec_pretty(&receipt).unwrap();
    assert!(encoded.len() <= 16 * 1024);
    std::fs::write(evidence.join("mcp-discovery-receipt.json"), encoded).unwrap();
}
