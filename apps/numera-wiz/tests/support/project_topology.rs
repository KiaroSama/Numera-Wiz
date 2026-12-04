//! Finite public topology qualification inside the existing hosted transport test.
//! Only supported solid clips are used: no source registration, jobs or raw store reads.
use super::owner::Cli;
#[path = "project_topology/add_edit.rs"]
mod add_edit;
#[path = "project_topology/editing.rs"]
mod editing;
#[path = "project_topology/output_contracts.rs"]
mod output_contracts;
#[path = "../../../../test-support/schema_validation.rs"]
pub(super) mod schema_validation;
#[path = "project_topology/track_lane_case.rs"]
mod track_lane_case;
use editing::journey;
use nw_domain::commands::{MAX_RESULT_BYTES, ProjectRef, Request};
use rmcp::{
    ClientLifecycleMode, ClientServiceExt, RoleClient, ServiceExt,
    model::{CallToolRequestParams, ProtocolVersion},
    service::RunningService,
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};

// A saved invocation owns every byte needed for its one retained-receipt retry.
struct Invocation {
    command: &'static str,
    params: Value,
    context: Value,
    cli_args: Vec<String>,
}
impl Invocation {
    fn new(command: &'static str, params: Value, context: Value, args: Vec<String>) -> Self {
        // Count the serialized SDK wrapper and equivalent canonical envelope too.
        bounded(&json!({"params":params,"context":context}));
        bounded(&args);
        let mut request = Request::query(command, params.clone());
        if let Some(project) = context.get("project") {
            request.project = Some(serde_json::from_value::<ProjectRef>(project.clone()).unwrap());
        }
        for (name, target) in [
            ("replay_scope", &mut request.replay_scope),
            ("idempotency_key", &mut request.idempotency_key),
        ] {
            *target = context
                .get(name)
                .map(|value| value.as_str().unwrap().to_owned());
        }
        if let Some(id) = context.get("request_id") {
            request.request_id = id.as_str().unwrap().to_owned();
        }
        bounded(&request);
        Self {
            command,
            params,
            context,
            cli_args: args,
        }
    }

    fn scoped_write(
        command: &'static str,
        params: Value,
        mut cli_args: Vec<String>,
        scope: &str,
        identity: &str,
        project: Option<(&str, u64)>,
    ) -> Self {
        let mut context =
            json!({"request_id":identity,"replay_scope":scope,"idempotency_key":identity});
        let mut selected = args(&["--access-profile", "topology"]);
        selected.append(&mut cli_args);
        if let Some((id, base)) = project {
            context["project"] = json!({"id":id,"expected_revision":base.to_string()});
            flag(&mut selected, "--project", id);
            flag(&mut selected, "--expected-revision", &base.to_string());
        }
        flag(&mut selected, "--replay-scope", scope);
        flag(&mut selected, "--idempotency-key", identity);
        flag(&mut selected, "--request-id", identity);
        Self::new(command, params, context, selected)
    }

    fn project_projection(
        command: &'static str,
        mut params: Value,
        mut cli_args: Vec<String>,
        project: &str,
        revision: u64,
        previous_snapshot: Option<String>,
    ) -> Self {
        // Match the typed CLI query defaults in the SDK input.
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
        if let Some(snapshot) = previous_snapshot {
            params["replace_snapshot"] = json!(snapshot);
            flag(&mut cli_args, "--replace-snapshot", &snapshot);
        }

        let mut selected = args(&["--access-profile", "topology"]);
        selected.append(&mut cli_args);
        let context = json!({"project":{"id":project}});
        assert!(context["project"].get("expected_revision").is_none());
        Self::new(command, params, context, selected)
    }
}
fn bounded(value: &impl serde::Serialize) {
    assert!(
        serde_json::to_vec(value).unwrap().len() <= MAX_RESULT_BYTES,
        "Topology request/captured response exceeds MAX_RESULT_BYTES"
    );
}
fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| panic!("Topology response lacks string field {key}"))
        .to_owned()
}
fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}
fn flag(values: &mut Vec<String>, key: &str, value: &str) {
    values.extend([key.to_owned(), value.to_owned()]);
}
enum Adapter<'a> {
    Cli(&'a Cli),
    Sdk(&'a RunningService<RoleClient, ()>),
}
impl Adapter<'_> {
    async fn invoke(&self, saved: &Invocation) -> Value {
        let response = match self {
            Self::Cli(cli) => {
                let refs = saved
                    .cli_args
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                // Cli::human parses the whole stdout as exactly one JSON value.
                let (response, exit) = cli.human(&refs).await;
                assert_eq!(exit, 0, "Topology typed CLI exit for {}", saved.command);
                response
            }
            Self::Sdk(client) => {
                let wrapper = json!({"params":saved.params,"context":saved.context});
                let result = client
                    .call_tool(
                        CallToolRequestParams::new(saved.command)
                            .with_arguments(wrapper.as_object().unwrap().clone()),
                    )
                    .await
                    .unwrap_or_else(|_| panic!("Topology SDK call failed for {}", saved.command));
                let result = serde_json::to_value(result).unwrap();
                assert!(
                    result
                        .get("isError")
                        .is_none_or(|value| value == &json!(false)),
                    "Topology SDK reported tool error for {}",
                    saved.command
                );
                result
                    .get("structuredContent")
                    .expect("SDK canonical structuredContent")
                    .clone()
            }
        };
        // These are after-capture bounds, not a streaming-memory qualification.
        bounded(&response);
        let error = response
            .get("error")
            .and_then(|v| v.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("absent");
        assert_eq!(
            response.get("ok"),
            Some(&json!(true)),
            "Topology command {} rejected (code {error}); context withheld",
            saved.command
        );
        assert!(
            response.get("error").is_none_or(Value::is_null),
            "Topology success must have no canonical error"
        );
        assert!(
            response.get("result").is_some(),
            "Topology canonical result missing"
        );
        assert!(!text(&response, "request_id").is_empty());
        if let Some(id) = saved.context.get("request_id") {
            assert_eq!(&response["request_id"], id);
        }
        response
    }
    async fn schema_documents(&self) -> Vec<Value> {
        let listing = self
            .invoke(&Invocation::new(
                "commands.list",
                json!({}),
                json!({}),
                args(&["--access-profile", "topology", "commands", "list"]),
            ))
            .await;
        let rows = listing["result"]["commands"]
            .as_array()
            .expect("SCHEMA_TRANSPORT_DISCOVERY_ROWS");
        let mut schemas = Vec::new();
        for id in schema_validation::COMMANDS {
            let response = self
                .invoke(&Invocation::new(
                    "commands.schema",
                    json!({"id":id}),
                    json!({}),
                    args(&["--access-profile", "topology", "commands", "schema", id]),
                ))
                .await;
            let row = rows
                .iter()
                .find(|row| row["id"] == id)
                .expect("SCHEMA_TRANSPORT_DISCOVERY_ID");
            let mut metadata = response["result"].as_object().expect("descriptor").clone();
            assert!(metadata.remove("params_schema").is_some());
            assert!(metadata.remove("result_schema").is_some());
            assert_eq!(
                &Value::Object(metadata),
                row,
                "SCHEMA_TRANSPORT_DISCOVERY_EQUAL"
            );
            schemas.push(
                response["result"]
                    .get("result_schema")
                    .expect("SCHEMA_TRANSPORT_DOCUMENT")
                    .clone(),
            );
        }
        schemas
    }
    async fn scope(&self, tag: &str) -> String {
        let cli_args = args(&[
            "--access-profile",
            "topology",
            "access",
            "replay-scope",
            "create",
            "--json",
        ]);
        // The scope bootstrap is a public query under this selected profile.
        let saved = Invocation::new(
            "access.replay_scope.create",
            json!({}),
            json!({"request_id":format!("topology-{tag}-scope")}),
            cli_args,
        );
        // This typed bootstrap has no request-id option; SDK context still supplies it.
        let saved = if matches!(self, Self::Cli(_)) {
            Invocation::new(saved.command, saved.params, json!({}), saved.cli_args)
        } else {
            saved
        };
        let response = self.invoke(&saved).await;
        text(&response["result"], "replay_scope")
    }
}

fn retain_receipts(all: &mut BTreeSet<String>, fresh: BTreeSet<String>) {
    assert_eq!(fresh.len(), 9);
    for receipt in fresh {
        assert!(
            all.insert(receipt),
            "Fresh topology receipt reused across adapters"
        );
    }
}

pub(super) async fn official_stdio(cli: &Cli, profile: &str) -> RunningService<RoleClient, ()> {
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", profile]);
    ().serve(TokioChildProcess::new(command).unwrap())
        .await
        .unwrap_or_else(|_| panic!("Topology official stdio startup failed"))
}

pub(super) async fn official_http(
    port: u16,
    token: &str,
    lifecycle: ClientLifecycleMode,
) -> RunningService<RoleClient, ()> {
    let transport = StreamableHttpClientTransport::with_client(
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
            .auth_header(token),
    );
    ().serve_with_lifecycle(transport, lifecycle)
        .await
        .unwrap_or_else(|_| panic!("Topology official HTTP startup failed"))
}

/// The caller bounds this entire phase to 120s inside its existing 20-minute job.
/// Return the new private bearer solely for the caller's protected-log secret checks.
pub async fn run(cli: &Cli, owner_scope: &str, port: u16, token_file: &Path) -> String {
    let profile = json!({"name":"topology","expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,"allowed_command_ids":["commands.list","commands.schema","access.replay_scope.create","projects.create","projects.list","projects.inspect","sequences.create","sequences.inspect","clips.place","clips.link","clips.move","clips.unlink","clips.split","timeline.add_edit","clips.remove",nw_domain::projects::clip_participation::COMMAND,nw_domain::projects::track_remove::COMMAND,"history.undo","history.redo","previews.observe"],"object_grants":[],"read_roots":[],"write_roots":[]});
    let mut profile_request = Request::query("access.profiles.put", profile);
    profile_request.request_id = "topology-profile-put".to_owned();
    profile_request.replay_scope = Some(owner_scope.to_owned());
    profile_request.idempotency_key = Some("create-topology-profile".to_owned());
    bounded(&profile_request);
    let response = cli.raw(&profile_request).await;
    bounded(&response);
    assert_eq!(
        response["ok"], true,
        "Public topology profile setup failed; response withheld"
    );
    assert_eq!(response["request_id"], profile_request.request_id);
    let profile_receipt = text(&response, "receipt_id");
    let replay = cli.raw(&profile_request).await;
    bounded(&replay);
    assert!(
        replay == response,
        "Topology profile retained response differs; response withheld"
    );
    let mut receipts = BTreeSet::new();
    let mut extra_receipts = BTreeSet::new();
    let case_ids = |bases: &[u16]| {
        let mut ids = vec![1000, 1001, 1002, 1003, 1004, 1005, 1006];
        for base in bases {
            ids.extend(
                (1..=9)
                    .chain(20..=30)
                    .chain([40, 41, 42, 50])
                    .map(|id| base + id),
            );
        }
        ids
    };
    let cli_adapter = Adapter::Cli(cli);
    let mut cli_batch =
        schema_validation::Batch::new(11, &case_ids(&[0]), cli_adapter.schema_documents().await);
    cli_batch.engine_controls();
    retain_receipts(
        &mut receipts,
        journey(cli_adapter, "cli", &mut cli_batch, 0, &mut extra_receipts).await,
    );
    let cli_responses = output_contracts::capture(&cli_batch);
    cli_batch.finish().await;
    let stdio = official_stdio(cli, "topology").await;
    let stdio_adapter = Adapter::Sdk(&stdio);
    let mut stdio_batch =
        schema_validation::Batch::new(12, &case_ids(&[0]), stdio_adapter.schema_documents().await);
    stdio_batch.engine_controls();
    retain_receipts(
        &mut receipts,
        journey(
            stdio_adapter,
            "stdio",
            &mut stdio_batch,
            0,
            &mut extra_receipts,
        )
        .await,
    );
    let stdio_responses = output_contracts::capture(&stdio_batch);
    stdio_batch.finish().await;
    stdio.cancel().await.unwrap();
    let port_string = port.to_string();
    let issue_args = [
        "access",
        "tokens",
        "issue",
        "--for-access-profile",
        "topology",
        "--port",
        &port_string,
        "--out",
        token_file.to_str().unwrap(),
        "--json",
    ];
    bounded(&issue_args);
    let (issued, exit) = cli.human(&issue_args).await;
    assert_eq!(
        exit, 0,
        "Topology private token issuance failed; response withheld"
    );
    bounded(&issued);
    let token =
        String::from_utf8(nw_platform::security::read_private(token_file, 256).unwrap()).unwrap();
    assert!(!token.is_empty());
    assert!(
        !issued.to_string().contains(&token),
        "Topology token issuance disclosed bearer"
    );
    let mut http_batch = None;
    let mut http_schemas = None;
    for (tag, lifecycle) in [
        ("http-initialize", ClientLifecycleMode::Initialize),
        (
            "http-discover",
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        ),
    ] {
        let http = official_http(port, &token, lifecycle).await;
        let adapter = Adapter::Sdk(&http);
        let schemas = adapter.schema_documents().await;
        let base = if tag == "http-initialize" { 0 } else { 100 };
        if let Some(expected) = &http_schemas {
            assert!(&schemas == expected, "SCHEMA_HTTP_DISCOVERY_EQUAL");
        } else {
            http_schemas = Some(schemas.clone());
            let mut batch = schema_validation::Batch::new(13, &case_ids(&[0, 100]), schemas);
            batch.engine_controls();
            http_batch = Some(batch);
        }
        retain_receipts(
            &mut receipts,
            journey(
                adapter,
                tag,
                http_batch.as_mut().expect("SCHEMA_HTTP_BATCH"),
                base,
                &mut extra_receipts,
            )
            .await,
        );
        http.cancel().await.unwrap();
    }
    let http_batch = http_batch.expect("SCHEMA_HTTP_BATCH");
    let http_responses = output_contracts::capture(&http_batch);
    http_batch.finish().await;
    assert_eq!(receipts.len(), 36);
    assert!(
        !receipts.contains(&profile_receipt),
        "Topology project receipt reused profile setup receipt"
    );
    assert_eq!(extra_receipts.len(), 8, "SCHEMA_EXTRA_EIGHT_RECEIPTS");
    assert!(
        extra_receipts.is_disjoint(&receipts) && !extra_receipts.contains(&profile_receipt),
        "SCHEMA_EXTRA_RECEIPT_GLOBAL_DISJOINT"
    );
    // 36 original plus eight additive project writes; profile setup is separate.
    assert_eq!(receipts.len() + extra_receipts.len(), 44);
    output_contracts::run(
        cli,
        port,
        &token,
        cli_responses,
        stdio_responses,
        http_responses,
    )
    .await;
    token
}

pub(super) async fn verify_track_lanes(cli: &Cli, port: u16, token: &str) {
    let cli_observation = track_lane_case::run(Adapter::Cli(cli), "cli").await;

    let stdio = official_stdio(cli, "topology").await;
    let stdio_observation = track_lane_case::run(Adapter::Sdk(&stdio), "stdio-mcp").await;
    stdio.cancel().await.unwrap();

    let http = official_http(port, token, ClientLifecycleMode::Initialize).await;
    let http_observation = track_lane_case::run(Adapter::Sdk(&http), "http-mcp").await;
    http.cancel().await.unwrap();
    track_lane_case::retain([cli_observation, stdio_observation, http_observation]);
}
