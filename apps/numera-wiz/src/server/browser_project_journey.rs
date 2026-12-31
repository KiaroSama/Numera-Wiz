//! Hosted browser Projects inputs and explicitly reviewed owner policy fixture.
#[path = "browser_project_journey/program_hd.rs"]
pub(super) mod program_hd;
#[path = "../../tests/support/project_workbench.rs"]
mod shared;
use super::tests::{Fixture, browser_click, browser_key, driver};
use base64::Engine as _;
use nw_domain::{
    access::{AccessProfile, ObjectAction, ObjectGrant, ObjectKind, ProfileInput},
    commands::{Request, Response},
};
use serde_json::{Value, json};
use sha2::Digest as _;
pub(super) use shared::{REVIEW_CLEANUP_BUTTON, SELECTION_REPORT_BUTTON, project_mutation};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(super) async fn painted_panel_control(
    path: &Path,
    label: &str,
    bounds: [u32; 4],
) -> Option<(u32, u32)> {
    shared::painted_gaps::picture_control(path, &[label], bounds).await
}

pub(super) fn project_command(command: &str) -> bool {
    shared::project_commands().contains(&command)
        || project_mutation(command)
        || matches!(
            command,
            nw_domain::projects::gap_navigation::COMMAND
                | nw_domain::projects::frame_match::COMMAND
                | "media.preview_frame"
                | "interchange.aaf.export"
                | nw_domain::preview::PROGRAM_SEGMENT_COMMAND
        )
}
pub(super) async fn run(
    fixture: &Fixture,
    client: &reqwest::Client,
    base: &str,
    route: &str,
    directory: &Path,
) {
    let profile: AccessProfile = fixture
        .owner
        .service
        .store
        .get("profile/browser")
        .unwrap()
        .unwrap();
    assert!(
        profile.owned_object_access,
        "Fixture starts with the existing owned-source rights"
    );
    {
        let mut observed = fixture.observed_reports.lock().await;
        observed.clear();
        observed.projects = true;
    }
    let mut browser = BrowserProjects {
        fixture,
        client,
        base,
        route,
        directory,
        watermark: 0,
        original: profile,
    };
    shared::run(&mut browser, "Chrome C").await;
    browser.painted().await;
    let mut observed = fixture.observed_reports.lock().await;
    observed.assert_project_evidence_complete();
    observed.projects = false;
    observed.clear();
}
struct BrowserProjects<'a> {
    fixture: &'a Fixture,
    client: &'a reqwest::Client,
    base: &'a str,
    route: &'a str,
    directory: &'a Path,
    watermark: u64,
    original: AccessProfile,
}
impl BrowserProjects<'_> {
    fn profile(&self) -> AccessProfile {
        self.fixture
            .owner
            .service
            .store
            .get("profile/browser")
            .unwrap()
            .unwrap()
    }
    fn stable_profile(&self, current: &AccessProfile) {
        assert_eq!(current.id, self.original.id);
        assert_eq!(current.principal, self.original.principal);
        assert_eq!(current.name, self.original.name);
        assert_eq!(current.enabled, self.original.enabled);
        assert_eq!(current.client_sessions, self.original.client_sessions);
        assert_eq!(current.mode, self.original.mode);
        assert_eq!(current.read_roots, self.original.read_roots);
        assert_eq!(current.write_roots, self.original.write_roots);
    }
    fn committed_edit(&self, project: &str, command: &str, result: &Value) -> Value {
        let revision = result["revision"].as_str().unwrap().parse::<u64>().unwrap();
        let journal: Value = self
            .fixture
            .owner
            .service
            .store
            .get(&format!("project-op/{project}/{revision:020}"))
            .unwrap()
            .expect("The accepted browser edit has a durable operation");
        assert_eq!(journal["actor"], self.original.principal);
        assert_eq!(journal["command"]["id"], command);
        assert_eq!(journal["operation_id"], result["operation_id"]);
        assert_eq!(journal["before_revision"], result["base_revision"]);
        assert_eq!(journal["after_revision"], result["revision"]);
        assert_eq!(journal["changed_ids"], result["changed_ids"]);
        journal
    }
    async fn capture(&self, name: &str) {
        let png = driver(
            self.client,
            self.base,
            reqwest::Method::GET,
            &format!("{}/screenshot", self.route),
            Value::Null,
        )
        .await;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(png.as_str().unwrap())
            .unwrap();
        std::fs::write(shared::Driver::screenshot_path(self, name), bytes).unwrap();
    }
    async fn scroll_viewport(&self, point: (u32, u32), delta: i32) {
        driver(
            self.client,
            self.base,
            reqwest::Method::POST,
            &format!("{}/actions", self.route),
            json!({"actions":[
                {"type":"pointer","id":"mouse","parameters":{"pointerType":"mouse"},"actions":[
                    {"type":"pointerMove","x":point.0,"y":point.1,"duration":100,"origin":"viewport"},
                    {"type":"pause","duration":180}
                ]},
                {"type":"wheel","id":"project-inspector-scroll","actions":[
                    {"type":"pause","duration":100},
                    {"type":"scroll","x":point.0,"y":point.1,"deltaX":0,"deltaY":delta,"duration":180,"origin":"viewport"}
                ]}
            ]}),
        )
        .await;
        self.painted().await;
    }
    async fn wait_for_workspace(&mut self) {
        let element = driver(
            self.client,
            self.base,
            reqwest::Method::POST,
            &format!("{}/element", self.route),
            json!({"using":"css selector","value":"#boot-status"}),
        )
        .await;
        let element = element["element-6066-11e4-a52e-4f735466cecf"]
            .as_str()
            .unwrap();
        let started = Instant::now();
        loop {
            let hidden = driver(
                self.client,
                self.base,
                reqwest::Method::GET,
                &format!("{}/element/{element}/property/hidden", self.route),
                Value::Null,
            )
            .await;
            if hidden == true {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "Same-profile page reopen bootstrap deadline; inspect retained image before any re-pairing change"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(shared::Driver::observed(self, "jobs.list").await.code, "OK");
        let location = driver(
            self.client,
            self.base,
            reqwest::Method::GET,
            &format!("{}/url", self.route),
            Value::Null,
        )
        .await;
        assert!(!location.as_str().unwrap().contains('#'));
    }
    async fn painted(&self) {
        let painted = driver(
            self.client,
            self.base,
            reqwest::Method::POST,
            &format!("{}/execute/async", self.route),
            json!({"script":"const done = arguments[0]; requestAnimationFrame(() => requestAnimationFrame(() => done(true)));","args":[]}),
        )
        .await;
        assert_eq!(
            painted.as_bool(),
            Some(true),
            "Chrome must paint the new frame"
        );
    }
    async fn wait_for_project_load(
        &self,
        reads: usize,
        removed: Option<(&shared::Observation, &str)>,
    ) {
        let started = Instant::now();
        loop {
            {
                let observed = self.fixture.observed_reports.lock().await;
                observed.assert_project_evidence_complete();
                let count = observed.project_reads.checked_sub(self.watermark).unwrap();
                if count >= reads as u64 {
                    assert_eq!(
                        count, reads as u64,
                        "Unexpected extra UI projection request"
                    );
                    let mut projections = observed
                        .iter()
                        .filter(|response| response.is_project_read());
                    if let Some((edit, clip)) = removed {
                        let retained: Vec<_> = projections.clone().collect();
                        let [before, absent, after] = retained.as_slice() else {
                            panic!("Redo must retain two summaries and one missing clip");
                        };
                        let summary = &before.response["result"];
                        assert!(before.succeeded() && after.succeeded());
                        assert_eq!(summary["projection"], "summary");
                        assert_eq!(summary["project_id"].as_str(), edit.project.as_deref());
                        assert_eq!(
                            summary["project_revision"].as_str(),
                            edit.revision.as_deref()
                        );
                        assert!(
                            summary["snapshot_id"]
                                .as_str()
                                .is_some_and(|id| !id.is_empty())
                        );
                        assert_eq!(summary, &after.response["result"]);
                        assert_eq!(absent.command_id, "projects.inspect");
                        assert_eq!(absent.project_id, edit.project);
                        assert_eq!(absent.status, 200);
                        assert_eq!(absent.response["request_id"], absent.request_id);
                        assert_eq!(absent.response["ok"], false);
                        assert_eq!(absent.response["error"]["code"], "OBJECT_NOT_FOUND");
                        assert!(absent.response["receipt_id"].is_null());
                        assert_eq!(
                            absent.projection_request,
                            Some(
                                json!({"projection":"entity","entity_id":clip,"revision":edit.revision})
                            )
                        );
                    } else {
                        for response in projections.clone() {
                            assert!(
                                response.succeeded(),
                                "Captured {} projection {:?} failed with HTTP {} and code {}",
                                response.command_id,
                                response.projection_request,
                                response.status,
                                response.response["error"]["code"]
                            );
                        }
                    }
                    let terminal = projections
                        .find(|response| {
                            response.project_read_ordinal == Some(self.watermark + reads as u64)
                        })
                        .expect("Final browser projection completion was not retained");
                    let result = &terminal.response["result"];
                    if removed.is_some() {
                        assert_eq!(result["projection"], "summary");
                    } else if reads == 8 {
                        assert_eq!(result["entity"]["kind"], "source_binding");
                    } else {
                        assert!(
                            result["projection"] == "summary"
                                || (matches!(
                                    result["projection"].as_str(),
                                    Some("bin_page" | "viewport")
                                ) && result["items"].as_array().is_some_and(Vec::is_empty)),
                            "Unselected browser load ended on an unexpected projection"
                        );
                    }
                    drop(observed);
                    // The browser receives the reply before the canvas applies it.
                    self.painted().await;
                    let mut observed = self.fixture.observed_reports.lock().await;
                    observed.assert_project_evidence_complete();
                    assert_eq!(observed.project_reads, self.watermark + reads as u64);
                    observed.clear();
                    return;
                }
            }
            if started.elapsed() >= Duration::from_secs(10) {
                self.capture("load-timeout").await;
                panic!("Chrome Projects load did not finish {reads} canonical reads");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}
impl shared::Driver for BrowserProjects<'_> {
    fn browser(&self) -> bool {
        true
    }
    fn metadata(&self) -> Value {
        let entry:Vec<_>=crate::web_assets::ASSETS.iter().filter(|asset|asset.path=="index.html"||asset.path.ends_with(".wasm")).map(|asset|json!({"path":asset.path,"bytes":asset.bytes.len(),"sha256":hex::encode(sha2::Sha256::digest(asset.bytes))})).collect();
        assert!(!entry.is_empty(), "Embedded web application entry asset");
        json!({"source":crate::web_assets::UI_SOURCE,"registry":nw_domain::commands::registry_fingerprint(),"root_id":self.fixture.owner.record.root_id,"profile_id":self.original.id,"principal":self.original.principal,"viewport":[1440,861],"observer_capacity":8,"command_deadline_seconds":10,"webdriver_request_deadline_seconds":60,"entry":entry})
    }
    async fn mark(&mut self) {
        let mut observed = self.fixture.observed_reports.lock().await;
        observed.assert_project_evidence_complete();
        observed.clear();
        self.watermark = observed.project_reads;
    }
    async fn click(&mut self, x: u32, y: u32) {
        browser_click(self.client, self.base, self.route, x, y).await;
    }
    async fn drag(&mut self, from: (u32, u32), to: (u32, u32)) {
        self.painted().await;
        driver(self.client, self.base, reqwest::Method::POST, &format!("{}/actions", self.route),
            json!({"actions":[{"type":"pointer","id":"mouse","parameters":{"pointerType":"mouse"},"actions":[
                {"type":"pointerMove","x":from.0,"y":from.1,"duration":140,"origin":"viewport"},
                {"type":"pointerDown","button":0}, {"type":"pause","duration":100},
                {"type":"pointerMove","x":to.0,"y":to.1,"duration":200,"origin":"viewport"},
                {"type":"pause","duration":160}, {"type":"pointerUp","button":0}
            ]}]})).await;
    }
    async fn reveal_sources(&mut self) {
        self.painted().await;
        driver(
            self.client,
            self.base,
            reqwest::Method::POST,
            &format!("{}/actions", self.route),
            json!({"actions":[
                {"type":"pointer","id":"mouse","parameters":{"pointerType":"mouse"},"actions":[
                    {"type":"pointerMove","x":600,"y":300,"duration":100,"origin":"viewport"},
                    {"type":"pause","duration":180}
                ]},
                {"type":"wheel","id":"project-source-scroll","actions":[
                    {"type":"pause","duration":100},
                    {"type":"scroll","x":600,"y":300,"deltaX":0,"deltaY":-600,"duration":180,"origin":"viewport"}
                ]}
            ]}),
        )
        .await;
        self.painted().await;
    }
    async fn scroll_inspector(&mut self, delta: i32) {
        assert!(matches!(delta, -900 | -400 | 400 | 900));
        self.scroll_viewport((1320, 743), delta).await;
    }
    async fn key(&mut self, key: shared::Key) {
        let chord: Option<&[&str]> = match key {
            shared::Key::CtrlEnter => Some(&["\u{E009}", "\u{E007}"]),
            shared::Key::CtrlShiftEnter => Some(&["\u{E009}", "\u{E008}", "\u{E007}"]),
            shared::Key::CtrlZ => Some(&["\u{E009}", "z"]),
            shared::Key::CtrlShiftZ => Some(&["\u{E009}", "\u{E008}", "z"]),
            shared::Key::ShiftSemicolon => Some(&["\u{E008}", ";"]),
            shared::Key::CtrlShiftSemicolon => Some(&["\u{E009}", "\u{E008}", ";"]),
            _ => None,
        };
        if let Some(keys) = chord {
            let actions = keys
                .iter()
                .map(|value| json!({"type":"keyDown","value":value}))
                .chain(
                    keys.iter()
                        .rev()
                        .map(|value| json!({"type":"keyUp","value":value})),
                )
                .collect::<Vec<_>>();
            driver(
                self.client,
                self.base,
                reqwest::Method::POST,
                &format!("{}/actions", self.route),
                json!({"actions":[{"type":"key","id":"keyboard","actions":actions}]}),
            )
            .await;
        } else {
            let value = match key {
                shared::Key::Tab => "\u{E004}",
                shared::Key::Space => " ",
                shared::Key::Escape => "\u{E00C}",
                shared::Key::CtrlEnter
                | shared::Key::CtrlShiftEnter
                | shared::Key::CtrlZ
                | shared::Key::CtrlShiftZ
                | shared::Key::ShiftSemicolon
                | shared::Key::CtrlShiftSemicolon => unreachable!(),
            };
            browser_key(self.client, self.base, self.route, value).await;
        }
    }
    async fn replace(&mut self, text: &str) {
        // Let the canvas process the pointer focus and activate its text agent
        // before sending Control+A, which otherwise selects the browser page.
        self.painted().await;
        let mut actions = vec![
            json!({"type":"keyDown","value":"\u{E009}"}),
            json!({"type":"keyDown","value":"a"}),
            json!({"type":"keyUp","value":"a"}),
            json!({"type":"keyUp","value":"\u{E009}"}),
        ];
        for character in text.chars() {
            let value = if character == '\n' {
                "\u{E007}".into()
            } else {
                character.to_string()
            };
            actions.push(json!({"type":"keyDown","value":value}));
            actions.push(json!({"type":"keyUp","value":value}));
        }
        driver(
            self.client,
            self.base,
            reqwest::Method::POST,
            &format!("{}/actions", self.route),
            json!({"actions":[{"type":"key","id":"keyboard","actions":actions}]}),
        )
        .await;
    }
    async fn screenshot(&mut self, name: &str) {
        self.capture(name).await;
    }
    fn screenshot_path(&self, name: &str) -> std::path::PathBuf {
        self.directory.join(format!("browser-project-{name}.png"))
    }
    async fn observed(&mut self, command: &str) -> shared::Observation {
        let started = Instant::now();
        loop {
            {
                let mut observed = self.fixture.observed_reports.lock().await;
                let mutations: Vec<_> = observed
                    .iter()
                    .filter(|response| shared::project_mutation(&response.command_id))
                    .collect();
                let overflow = observed.project_overflow;
                if overflow
                    || mutations.len() > 1
                    || mutations
                        .iter()
                        .any(|response| response.command_id != command)
                {
                    let completions: Vec<Value> = if overflow {
                        Vec::new()
                    } else {
                        mutations
                            .iter()
                            .map(|response| {
                                let ok = response.response["ok"].as_bool();
                                json!({
                                    "command":response.command_id,
                                    "request_id":response.request_id,
                                    "project":response.response["result"]["project_id"].as_str().or(response.project_id.as_deref()),
                                    "expected_revision":response.expected_revision,
                                    "code":if ok==Some(true) { Some("OK") } else { response.response["error"]["code"].as_str() },
                                    "outcome":match ok { Some(true)=>"accepted",Some(false)=>"rejected",None=>"unknown" },
                                    "accepted_revision":if ok==Some(true) { response.response["result"]["revision"].as_str() } else { None },
                                    "receipt":response.response["receipt_id"].as_str(),
                                })
                            })
                            .collect()
                    };
                    drop(mutations);
                    drop(observed);
                    self.write(
                        "unexpected-project-mutation",
                        &json!({
                            "expected_command":command,"completion_limit":8,
                            "overflow":overflow,"completions":completions,
                        }),
                    );
                    self.capture("unexpected-project-mutation").await;
                    panic!(
                        "Chrome input completed an unexpected project mutation or exceeded eight completions while awaiting {command}; inspect the bounded diagnostic JSON and PNG"
                    );
                }
                if let Some(index) = observed
                    .iter()
                    .position(|response| response.command_id == command)
                {
                    let check_commit = matches!(
                        command,
                        nw_domain::projects::clip_participation::COMMAND
                            | nw_domain::projects::subsequence::COMMAND
                            | "history.undo"
                    );
                    if check_commit {
                        assert_eq!(
                            mutations.len(),
                            1,
                            "One physical edit must have one wire completion"
                        );
                    }
                    let response = observed.remove(index).unwrap();
                    assert_ne!(response.request_id, "local");
                    assert!(!response.request_id.starts_with(shared::OBSERVER_PREFIX));
                    assert_eq!(response.status, 200);
                    assert_eq!(response.response["request_id"], response.request_id);
                    let ok = response.response["ok"] == true;
                    let project = response.response["result"]["project_id"]
                        .as_str()
                        .or(response.project_id.as_deref())
                        .map(str::to_owned);
                    let navigated_gap =
                        if ok && command == nw_domain::projects::gap_navigation::COMMAND {
                            Some(
                                serde_json::from_value(response.response["result"].clone())
                                    .expect("Canonical response to painted gap input"),
                            )
                        } else {
                            None
                        };
                    let committed_edit = (ok && check_commit).then(|| {
                        let result = &response.response["result"];
                        assert_eq!(
                            result["project_id"].as_str(),
                            response.project_id.as_deref()
                        );
                        assert_eq!(
                            result["base_revision"].as_str(),
                            response.expected_revision.as_deref()
                        );
                        let project = project.as_deref().unwrap();
                        let journal = self.committed_edit(project, command, result);
                        if command == nw_domain::projects::subsequence::COMMAND {
                            assert!(response.subsequence_input.is_some());
                            json!({"journal": journal,"input":response.subsequence_input,
                                "response":response.response})
                        } else {
                            json!({"journal":journal,"input":response.contribution_input})
                        }
                    });
                    let observation = shared::Observation {
                        request_id: response.request_id,
                        project,
                        revision: response.response["result"]["revision"]
                            .as_str()
                            .map(str::to_owned),
                        expected_revision: response.expected_revision,
                        code: if ok {
                            "OK".into()
                        } else {
                            response.response["error"]["code"].as_str().unwrap().into()
                        },
                        receipt: response.response["receipt_id"].as_str().map(str::to_owned),
                        navigated_gap,
                        committed_edit,
                        matched_source_result: (ok
                            && matches!(
                                command,
                                nw_domain::projects::frame_match::COMMAND | "media.preview_frame"
                            ))
                        .then(|| response.response["result"].clone()),
                        inspected_asset: if command == "assets.inspect" {
                            response.response["result"]["id"]
                                .as_str()
                                .map(str::to_owned)
                        } else {
                            None
                        },
                    };
                    if !ok {
                        assert!(observation.receipt.is_none());
                    }
                    return observation;
                }
            }
            if started.elapsed() >= Duration::from_secs(10) {
                self.capture("input-timeout").await;
                panic!("Chrome Projects input did not complete {command}");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    async fn loaded(&mut self, reads: usize) {
        self.wait_for_project_load(reads, None).await;
    }
    async fn loaded_after_redo(&mut self, edit: &shared::Observation, clip: &str) {
        self.wait_for_project_load(8, Some((edit, clip))).await;
    }
    async fn no_cleanup_submission(&mut self, barrier: &shared::Observation) {
        let observed = self.fixture.observed_reports.lock().await;
        observed.assert_project_evidence_complete();
        assert!(
            !observed
                .iter()
                .any(|response| response.request_id == barrier.request_id),
            "The proof must consume the later browser wire response before the absence check"
        );
        assert!(
            !observed.iter().any(|response| matches!(
                response.command_id.as_str(),
                "jobs.submit" | "batches.submit"
            )),
            "The shortcut dispatched a hidden Cleanup submission"
        );
    }
    async fn request(&mut self, request: Request, external: bool) -> Response {
        let context = if external {
            self.fixture.owner.service.owner()
        } else {
            self.fixture
                .owner
                .service
                .profile_context("browser")
                .unwrap()
        };
        let id = request.request_id.clone();
        let response = self.fixture.owner.service.dispatch(context, request).await;
        assert_eq!(response.request_id, id);
        response
    }
    async fn policy(&mut self, phase: shared::Policy, project: Option<&str>) -> Value {
        let before = self.profile();
        self.stable_profile(&before);
        let mut intended = before.clone();
        let label = match phase {
            shared::Policy::OlderCommands => {
                for command in shared::project_commands() {
                    if matches!(*command, "clips.link" | "clips.unlink") {
                        intended.allowed_command_ids.remove(*command);
                    } else {
                        assert!(intended.allowed_command_ids.remove(*command));
                    }
                }
                "explicit older-allowlist fixture"
            }
            shared::Policy::UpgradeCommands => {
                intended.allowed_command_ids = self.original.allowed_command_ids.clone();
                // Explicit owner fixture, never production profile self-elevation.
                intended.allowed_command_ids.insert("clips.link".into());
                intended.allowed_command_ids.insert("clips.unlink".into());
                "explicit owner-reviewed command upgrade including Link/Unlink"
            }
            shared::Policy::ReadOnlyProject | shared::Policy::EditProject => {
                intended.owned_object_access = false;
                let project = project.unwrap();
                intended
                    .object_grants
                    .retain(|grant| !(grant.kind == ObjectKind::Project && grant.id == project));
                let mut actions = std::collections::BTreeSet::from([ObjectAction::Read]);
                if matches!(phase, shared::Policy::EditProject) {
                    actions.insert(ObjectAction::Edit);
                }
                intended.object_grants.push(ObjectGrant {
                    kind: ObjectKind::Project,
                    id: project.into(),
                    actions,
                });
                if matches!(phase, shared::Policy::ReadOnlyProject) {
                    "explicit project Read with global implicit-owned access disabled"
                } else {
                    "explicit project Read+Edit; source access still denied"
                }
            }
            shared::Policy::RestoreSources => {
                intended.owned_object_access = true;
                "explicit restoration of owned source access"
            }
        };
        let unaffected = |profile: &AccessProfile| -> Value {
            json!(
                profile
                    .object_grants
                    .iter()
                    .filter(|grant| !(grant.kind == ObjectKind::Project
                        && Some(grant.id.as_str()) == project))
                    .collect::<Vec<_>>()
            )
        };
        assert_eq!(unaffected(&before), unaffected(&intended));
        let scope = self
            .request(
                shared::request("access.replay_scope.create", json!({}), None),
                true,
            )
            .await;
        assert!(scope.ok);
        let mut update = shared::request(
            "access.profiles.update",
            json!(ProfileInput {
                name: intended.name.clone(),
                expected_revision: Some(before.revision),
                enabled: intended.enabled,
                client_sessions: intended.client_sessions,
                mode: intended.mode,
                owned_object_access: intended.owned_object_access,
                allowed_command_ids: intended.allowed_command_ids.clone(),
                object_grants: intended.object_grants.clone(),
                read_roots: intended.read_roots.clone(),
                write_roots: intended.write_roots.clone(),
            }),
            None,
        );
        update.replay_scope = Some(
            scope.result.unwrap()["replay_scope"]
                .as_str()
                .unwrap()
                .into(),
        );
        update.idempotency_key = Some(update.request_id.clone());
        let result = self.request(update, true).await;
        assert!(
            result.ok,
            "Owner-reviewed profile update failed: {:?}",
            result.error
        );
        let after = self.profile();
        self.stable_profile(&after);
        assert_eq!(after.revision, before.revision + 1);
        assert_eq!(after.allowed_command_ids, intended.allowed_command_ids);
        assert_eq!(after.owned_object_access, intended.owned_object_access);
        assert_eq!(json!(after.object_grants), json!(intended.object_grants));
        assert_eq!(unaffected(&before), unaffected(&after));
        json!({"fixture_policy_phase":label,"profile_id":after.id,"principal":after.principal,"profile_revision":after.revision.to_string(),"receipt":result.receipt_id,"owned_object_access":after.owned_object_access,"roots_and_unrelated_explicit_grants_preserved":true,"qualification":"The owned flag is global; no per-asset grant or foreign-creator coverage is claimed"})
    }
    async fn reopen(&mut self) -> Value {
        let before = self.profile();
        self.stable_profile(&before);
        assert!(before.owned_object_access);
        driver(
            self.client,
            self.base,
            reqwest::Method::POST,
            &format!("{}/url", self.route),
            json!({"url":"about:blank"}),
        )
        .await;
        let started = Instant::now();
        while !self.fixture.owner.leases.lock().await.is_empty() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "Projects page close did not release its lease"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.mark().await;
        driver(
            self.client,
            self.base,
            reqwest::Method::POST,
            &format!("{}/url", self.route),
            json!({"url":format!("{}/",self.fixture.endpoint)}),
        )
        .await;
        self.wait_for_workspace().await;
        let after = self.profile();
        self.stable_profile(&after);
        assert_eq!(json!(before), json!(after));
        json!({"reopen":"actual Chrome page in the same tab/session","root_id":self.fixture.owner.record.root_id,"profile_id":after.id,"principal":after.principal,"registry":nw_domain::commands::registry_fingerprint(),"source":crate::web_assets::UI_SOURCE,"re_pairing":false,"unknown_pending_reload_claimed":false})
    }
    fn write(&self, name: &str, value: &Value) {
        std::fs::write(
            self.directory.join(format!("browser-project-{name}.json")),
            serde_json::to_vec_pretty(value).unwrap(),
        )
        .unwrap();
    }
}
