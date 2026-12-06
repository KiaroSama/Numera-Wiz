//! Hosted browser fixture, unchanged canonical wire observer and WebDriver inputs.
use super::super::http_routes::{AdmittedCommand, ObserveCommand};
use super::*;

pub(super) struct ObservedReport {
    pub(super) subsequence_input: Option<Value>,
    pub(super) command_id: String,
    pub(super) request_id: String,
    pub(super) status: u16,
    pub(super) response: Value,
    pub(super) project_id: Option<String>,
    pub(super) expected_revision: Option<String>,
    pub(super) contribution_input: Option<Value>,
    pub(super) projection_request: Option<Value>,
    pub(super) project_read_ordinal: Option<u64>,
    pub(super) program_request: Option<Value>,
    pub(super) capability_params: Option<Value>,
    pub(super) cleanup_params: Option<Value>,
    pub(super) cleanup_submission: Option<nw_domain::commands::Request>,
    pub(super) discovery_target: Option<String>,
}
impl ObservedReport {
    pub(super) fn is_project_read(&self) -> bool {
        is_project_read(&self.command_id)
    }

    pub(super) fn succeeded(&self) -> bool {
        self.status == 200 && self.response["ok"] == true
    }
}

fn is_project_read(command: &str) -> bool {
    matches!(command, "projects.inspect" | "sequences.inspect")
}

#[derive(Default)]
pub(super) struct ObservedState {
    responses: std::collections::VecDeque<ObservedReport>,
    pub(super) projects: bool,
    pub(super) project_reads: u64,
    pub(super) project_overflow: bool,
    pub(super) discovery: bool,
    pub(super) capabilities: bool,
    pub(super) cleanup: bool,
    pub(super) cleanup_reconnect: bool,
    pub(super) cleanup_reconnect_mutation: bool,
}

impl ObservedState {
    pub(super) fn unclaimed_project_mutation(&self) -> Option<&ObservedReport> {
        self.iter()
            .find(|response| project_journey::project_mutation(&response.command_id))
    }

    pub(super) fn assert_project_evidence_complete(&self) {
        assert!(
            !self.project_overflow,
            "Project observer responses exceeded the original eight slots"
        );
        if let Some(response) = self.unclaimed_project_mutation() {
            panic!(
                "The browser fixture did not consume a {} completion",
                response.command_id
            );
        }
    }
}

impl std::ops::Deref for ObservedState {
    type Target = std::collections::VecDeque<ObservedReport>;
    fn deref(&self) -> &Self::Target {
        &self.responses
    }
}
impl std::ops::DerefMut for ObservedState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.responses
    }
}
pub(super) type ObservedReports = Arc<Mutex<ObservedState>>;
async fn observe_reports(
    State(reports): State<ObservedReports>,
    mut request: Request,
    next: Next,
) -> Response {
    if request.method() != axum::http::Method::POST || request.uri().path() != "/api/v1/commands" {
        return next.run(request).await;
    }
    let (projects_enabled, discovery, capabilities, cleanup_enabled, cleanup_reconnect) = {
        let observed = reports.lock().await;
        (
            observed.projects,
            observed.discovery,
            observed.capabilities,
            observed.cleanup,
            observed.cleanup_reconnect,
        )
    };
    request.extensions_mut().insert(ObserveCommand {
        capture_cleanup_submission: cleanup_enabled,
    });
    let mut response = next.run(request).await;
    let report_id = response
        .extensions_mut()
        .remove::<AdmittedCommand>()
        .and_then(|observed| {
            let value = observed.summary;
            let command = value["command"]["id"].as_str()?;
            let capability = capabilities
                && matches!(
                    command,
                    "capabilities.inspect" | "capabilities.refresh" | "capabilities.clear"
                );
            let cleanup = cleanup_enabled && matches!(command, "streams.clean" | "jobs.submit");
            if [
                "streams.clean.report",
                "assets.register_folder",
                "assets.folder_inspect",
                "assets.inspect",
            ]
            .contains(&command)
                || (discovery && matches!(command, "commands.list" | "commands.schema"))
                || capability
                || cleanup
                || (cleanup_reconnect
                    && matches!(
                        command,
                        "jobs.list" | "jobs.submit" | "jobs.cancel" | "artifacts.manifest"
                    ))
                || (projects_enabled
                    && (project_journey::project_command(command)
                        || matches!(
                            command,
                            "assets.list"
                                | "jobs.list"
                                | "streams.clean"
                                | "jobs.submit"
                                | "batches.submit"
                        )))
            {
                value["request_id"].as_str().map(|id| {
                    (
                        (projects_enabled && command == nw_domain::projects::subsequence::COMMAND)
                            .then(|| value["params"].clone()),
                        command.to_owned(),
                        id.to_owned(),
                        value["project"]["id"].as_str().map(str::to_owned),
                        value["project"]["expected_revision"]
                            .as_str()
                            .map(str::to_owned),
                        (projects_enabled
                            && command == nw_domain::projects::clip_participation::COMMAND)
                            .then(|| {
                                json!({
                                    "clip_ids": value["params"]["clip_ids"],
                                    "enabled": value["params"]["enabled"],
                                    "link_policy": value["params"]["link_policy"],
                                })
                            }),
                        (projects_enabled
                            && command == nw_domain::preview::PROGRAM_SEGMENT_COMMAND)
                            .then(|| value["params"].clone()),
                        (projects_enabled && is_project_read(command)).then(|| {
                            json!({
                                "projection":value["params"]["projection"],
                                "entity_id":value["params"]["entity_id"],
                                "revision":value["params"]["revision"],
                            })
                        }),
                        capability.then(|| value["params"].clone()),
                        cleanup.then(|| value["params"].clone()),
                        observed.cleanup_submission,
                        (discovery && command == "commands.schema")
                            .then(|| value["params"]["id"].as_str().map(str::to_owned))
                            .flatten(),
                    )
                })
            } else {
                None
            }
        });
    let Some((
        subsequence_input,
        command_id,
        request_id,
        project_id,
        expected_revision,
        contribution_input,
        program_request,
        projection_request,
        capability_params,
        cleanup_params,
        cleanup_submission,
        discovery_target,
    )) = report_id
    else {
        return response;
    };
    // This test-only wire observer records the actual canonical response,
    // then forwards its original status, headers and exact body bytes.
    // It never invokes a business handler or stores request headers/tokens.
    let status = response.status().as_u16();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, nw_domain::commands::MAX_RESULT_BYTES)
        .await
        .expect("Observed report response exceeds the production bound");
    let result = nw_domain::commands::decode_json(&bytes).expect("Observed report JSON");
    {
        let mut reports = reports.lock().await;
        if cleanup_reconnect && matches!(command_id.as_str(), "jobs.submit" | "jobs.cancel") {
            // Keep this signal even if later snapshots turn over the bounded queue.
            reports.cleanup_reconnect_mutation = true;
        }
        let project_read = projects_enabled && is_project_read(&command_id);
        if project_read {
            reports.project_reads = reports
                .project_reads
                .checked_add(1)
                .expect("Project observer ordinal exhausted");
        }
        let project_read_ordinal = project_read.then_some(reports.project_reads);
        let retain = !project_read
            || status != 200
            || result["ok"] != true
            || result["result"]["projection"] == "summary"
            || result["result"]["entity"]["kind"] == "source_binding"
            || (matches!(
                result["result"]["projection"].as_str(),
                Some("bin_page" | "viewport")
            ) && result["result"]["items"]
                .as_array()
                .is_some_and(Vec::is_empty));
        if retain && reports.len() == 8 && projects_enabled {
            reports.project_overflow = true;
        } else if retain {
            if reports.len() == 8 {
                reports.pop_front();
            }
            reports.push_back(ObservedReport {
                subsequence_input,
                command_id,
                request_id,
                status,
                response: result,
                project_id,
                expected_revision,
                contribution_input,
                projection_request,
                project_read_ordinal,
                program_request,
                capability_params,
                cleanup_params,
                cleanup_submission,
                discovery_target,
            });
        }
    }
    Response::from_parts(parts, axum::body::Body::from(bytes))
}
pub(super) struct Fixture {
    pub(super) observed_reports: ObservedReports,
    pub(super) monitor_clock: super::super::program_preview::TestMonitorClock,
    pub(super) owner: Arc<Owner>,
    pub(super) endpoint: String,
    pub(super) root: tempfile::TempDir,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
pub(super) async fn fixture() -> Fixture {
    fixture_with_components("NW_FIXTURE_COMPONENTS").await
}
pub(super) async fn fixture_with_components(variable: &str) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let components = std::env::var_os(variable).map(|path| {
        let path = std::path::PathBuf::from(path);
        (path.join("ffmpeg"), path.join("ffprobe"))
    });
    let service = Service::open(root.path().to_owned(), components)
        .await
        .unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let public_stop = CancellationToken::new();
    let last_used = Arc::new(SyncMutex::new(Instant::now()));
    let owner = Arc::new(Owner {
        record: OwnerRecord {
            canonical_root: "test".into(),
            root_id: service.store.root_id().into(),
            epoch: service.epoch.clone(),
            build: "test".into(),
            registry: registry_fingerprint(),
            port,
            bearer: "native-test-bootstrap".into(),
        },
        service,
        leases: Mutex::new(HashMap::new()),
        public: Mutex::new(Some(PublicListener {
            id: uuid::Uuid::new_v4(),
            port,
            stop: public_stop.clone(),
            last_used: last_used.clone(),
        })),
        public_active: Arc::new(AtomicUsize::new(0)),
        stop: CancellationToken::new(),
        active: Arc::new(AtomicUsize::new(0)),
        idle_since: SyncMutex::new(Instant::now()),
        slots: Arc::new(Semaphore::new(32)),
        pairing: Mutex::new(HashMap::new()),
    });
    let observed_reports = Arc::new(Mutex::new(ObservedState::default()));
    let monitor_clock = super::super::program_preview::TestMonitorClock::default();
    let routes = super::super::router(owner.clone(), port, public_stop, Some(last_used))
        .layer(axum::Extension(monitor_clock.clone()))
        .layer(axum::middleware::from_fn_with_state(
            observed_reports.clone(),
            observe_reports,
        ));
    let task = tokio::spawn(async move {
        axum::serve(listener, routes).await.unwrap();
    });
    Fixture {
        observed_reports,
        monitor_clock,
        owner,
        endpoint: format!("http://127.0.0.1:{port}"),
        root,
        task,
    }
}
pub(super) async fn pairing(fixture: &Fixture) -> String {
    let response = create_pairing(
        State(fixture.owner.clone()),
        Json(PairingInput {
            profile: "browser".into(),
        }),
    )
    .await;
    assert!(response.status().is_success());
    let bytes = axum::body::to_bytes(response.into_body(), 16384)
        .await
        .unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    value["url"].as_str().unwrap().to_owned()
}

pub(super) async fn driver(
    client: &reqwest::Client,
    base: &str,
    method: reqwest::Method,
    route: &str,
    body: Value,
) -> Value {
    let request = client.request(method, format!("{base}{route}"));
    let request = if body.is_null() {
        request
    } else {
        request.json(&body)
    };
    let response = request.send().await.expect("WebDriver transport failed");
    let status = response.status();
    let result: Value = response.json().await.expect("Invalid WebDriver result");
    assert!(
        status.is_success(),
        "WebDriver request failed with {}",
        result["value"]["error"]
    );
    result["value"].clone()
}
pub(super) async fn browser_click(
    client: &reqwest::Client,
    base: &str,
    route: &str,
    x: u32,
    y: u32,
) {
    driver(client,base,reqwest::Method::POST,&format!("{route}/actions"),
        json!({"actions":[{"type":"pointer","id":"mouse","parameters":{"pointerType":"mouse"},"actions":[
            {"type":"pointerMove","duration":150,"origin":"viewport","x":x,"y":y},
            {"type":"pointerDown","button":0},{"type":"pause","duration":150},{"type":"pointerUp","button":0}]}]})).await;
}
pub(super) async fn browser_key(client: &reqwest::Client, base: &str, route: &str, key: &str) {
    driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/actions"),
        json!({
            "actions":[{"type":"key","id":"keyboard","actions":[
                {"type":"keyDown","value":key},{"type":"pause","duration":100},
                {"type":"keyUp","value":key}]}]
        }),
    )
    .await;
}
