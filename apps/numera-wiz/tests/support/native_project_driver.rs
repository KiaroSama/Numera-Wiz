//! Actual X11 project input and independent owner observations.
use super::{
    native_window::{click, desktop_command, input, screenshot, xdo},
    project_workbench,
};
use nw_domain::commands::Request;
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(super) struct NativeProjects<'a> {
    pub(super) root: &'a Path,
    pub(super) evidence: &'a Path,
    pub(super) window: &'a mut String,
    pub(super) app: &'a mut tokio::process::Child,
    pub(super) executable: &'a Path,
    pub(super) components: Option<&'a Path>,
    pub(super) identity: Value,
    pub(super) watermark: u64,
    pub(super) consumed_mutation: Option<String>,
}
impl NativeProjects<'_> {
    fn owner(&self) -> Value {
        serde_json::from_slice(
            &nw_platform::security::read_private(&self.root.join("runtime/owner.json"), 16384)
                .unwrap(),
        )
        .unwrap()
    }
    fn events(&self) -> Vec<Value> {
        self.audit_suffix().0
    }

    fn audit_suffix(&self) -> (Vec<Value>, u64) {
        use std::io::{Read as _, Seek as _};
        let mut file = std::fs::File::open(self.root.join("logs/owner.jsonl")).unwrap();
        assert!(
            file.metadata().unwrap().len() >= self.watermark,
            "Owner log changed during the input action"
        );
        file.seek(std::io::SeekFrom::Start(self.watermark)).unwrap();
        let mut bytes = Vec::new();
        file.take(256 * 1024 + 1).read_to_end(&mut bytes).unwrap();
        assert!(
            bytes.len() <= 256 * 1024,
            "One project input exceeded the bounded audit suffix"
        );
        let complete = complete_bytes(&bytes);
        let events = std::str::from_utf8(&bytes[..complete])
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|event| {
                event["fields"]["request_id"].as_str().is_some_and(|id| {
                    id != "local" && !id.starts_with(project_workbench::OBSERVER_PREFIX)
                })
            })
            .collect();
        (events, self.watermark + complete as u64)
    }
    async fn projection_completions(&self, reads: usize, absent: Option<usize>) -> Vec<Value> {
        let started = Instant::now();
        loop {
            let completed: Vec<_> = self
                .events()
                .into_iter()
                .map(|event| event["fields"].clone())
                .filter(|fields| {
                    fields["message"] == "command.completed"
                        && matches!(
                            fields["command"].as_str(),
                            Some("projects.inspect" | "sequences.inspect")
                        )
                })
                .collect();
            for (index, fields) in completed.iter().enumerate() {
                let missing = absent == Some(index);
                assert_eq!(fields["ok"], !missing, "Native projection {index} status");
                assert_eq!(
                    fields["code"],
                    if missing { "OBJECT_NOT_FOUND" } else { "OK" }
                );
                assert_eq!(fields["receipt_id"], "");
            }
            if completed.len() >= reads {
                assert_eq!(
                    completed.len(),
                    reads,
                    "Unexpected extra UI projection request"
                );
                let unique: std::collections::BTreeSet<_> = completed
                    .iter()
                    .map(|fields| fields["request_id"].as_str().unwrap())
                    .collect();
                assert_eq!(unique.len(), reads, "Repeated UI projection completion");
                return completed;
            }
            if started.elapsed() >= Duration::from_secs(10) {
                self.timeout_image().await;
                panic!(
                    "Native project load completed {} of {reads} canonical reads",
                    completed.len()
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn timeout_image(&self) {
        screenshot(
            self.window,
            &self.evidence.join("native-project-input-timeout.png"),
        )
        .await;
    }
}
fn complete_bytes(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |index| index + 1)
}

fn project_completion(event: &Value) -> bool {
    let fields = &event["fields"];
    fields["message"] == "command.completed"
        && fields["command"]
            .as_str()
            .is_some_and(project_workbench::project_mutation)
}

impl project_workbench::Driver for NativeProjects<'_> {
    fn browser(&self) -> bool {
        false
    }
    fn metadata(&self) -> Value {
        let owner = self.owner();
        json!({"source":std::env::var("NW_SOURCE_SHA").or_else(|_|std::env::var("GITHUB_SHA")).ok(),"executable":self.identity,"root_id":owner["root_id"],"registry":owner["registry"],"viewport":[1440,861],"combined_journey_deadline_seconds":240,"input_deadline_seconds":5,"command_deadline_seconds":10,"scenario_commands":project_workbench::project_commands()})
    }
    async fn mark(&mut self) {
        if self.watermark == 0 {
            use std::io::{Read as _, Seek as _};
            let mut file = std::fs::File::open(self.root.join("logs/owner.jsonl")).unwrap();
            let end = file.metadata().unwrap().len();
            let start = end.saturating_sub(256 * 1024);
            file.seek(std::io::SeekFrom::Start(start)).unwrap();
            let mut bytes = Vec::new();
            file.take(end - start).read_to_end(&mut bytes).unwrap();
            let complete = complete_bytes(&bytes);
            assert!(
                start == 0 || complete != 0,
                "Native owner log record exceeded the audit window"
            );
            self.watermark = start + complete as u64;
            return;
        }
        let (events, end) = self.audit_suffix();
        let completions: Vec<_> = events
            .iter()
            .filter(|event| project_completion(event))
            .map(|event| event["fields"]["request_id"].as_str().unwrap())
            .collect();
        assert!(
            completions
                .iter()
                .copied()
                .eq(self.consumed_mutation.as_deref()),
            "Retiring the native input would skip an unclaimed or repeated mutation"
        );
        self.consumed_mutation = None;
        self.watermark = end;
    }
    async fn click(&mut self, x: u32, y: u32) {
        click(self.window, &x.to_string(), &y.to_string()).await;
    }
    async fn reveal_sources(&mut self) {
        input(&["mousemove", "--window", self.window, "600", "300"]).await;
        input(&["click", "--repeat", "12", "--delay", "20", "4"]).await;
    }
    async fn scroll_inspector(&mut self, delta: i32) {
        assert!(matches!(delta, -900 | -400 | 400 | 900));
        let clicks = if delta.unsigned_abs() == 900 {
            "16"
        } else {
            "7"
        };
        let direction = if delta < 0 { "4" } else { "5" };
        input(&["mousemove", "--window", self.window, "1320", "742"]).await;
        input(&["click", "--repeat", clicks, "--delay", "22", direction]).await;
        tokio::time::sleep(Duration::from_millis(180)).await;
    }
    async fn drag(&mut self, from: (u32, u32), to: (u32, u32)) {
        input(&[
            "mousemove",
            "--window",
            self.window,
            &from.0.to_string(),
            &from.1.to_string(),
        ])
        .await;
        tokio::time::sleep(Duration::from_millis(80)).await;
        input(&["mousedown", "1"]).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        input(&[
            "mousemove",
            "--window",
            self.window,
            &to.0.to_string(),
            &to.1.to_string(),
        ])
        .await;
        tokio::time::sleep(Duration::from_millis(160)).await;
        input(&["mouseup", "1"]).await;
    }
    async fn key(&mut self, key: project_workbench::Key) {
        let key = match key {
            project_workbench::Key::Tab => "Tab",
            project_workbench::Key::Space => "space",
            project_workbench::Key::Escape => "Escape",
            project_workbench::Key::CtrlEnter => "ctrl+Return",
            project_workbench::Key::CtrlShiftEnter => "ctrl+shift+Return",
            project_workbench::Key::CtrlZ => "ctrl+z",
            project_workbench::Key::CtrlShiftZ => "ctrl+shift+z",
            project_workbench::Key::ShiftSemicolon => "shift+semicolon",
            project_workbench::Key::CtrlShiftSemicolon => "ctrl+shift+semicolon",
        };
        input(&["key", "--clearmodifiers", key]).await;
    }
    async fn replace(&mut self, text: &str) {
        input(&["key", "--clearmodifiers", "ctrl+a"]).await;
        for (index, segment) in text.split('\n').enumerate() {
            if index != 0 {
                input(&["key", "--clearmodifiers", "Return"]).await;
            }
            input(&["type", "--clearmodifiers", "--delay", "2", segment]).await;
        }
    }
    async fn screenshot(&mut self, name: &str) {
        screenshot(self.window, &self.screenshot_path(name)).await;
    }
    fn screenshot_path(&self, name: &str) -> std::path::PathBuf {
        self.evidence.join(format!("native-project-{name}.png"))
    }
    async fn observed(&mut self, command: &str) -> project_workbench::Observation {
        let started = Instant::now();
        loop {
            let events = self.events();
            let mutations: Vec<_> = events
                .iter()
                .filter(|event| project_completion(event))
                .take(9)
                .collect();
            let overflow = mutations.len() > 8;
            if overflow
                || mutations.len() > 1
                || mutations
                    .iter()
                    .any(|event| event["fields"]["command"] != command)
            {
                let completions: Vec<Value> = if overflow {
                    Vec::new()
                } else {
                    mutations
                        .iter()
                        .map(|event| {
                            let fields = &event["fields"];
                            let audit = events.iter().find(|audit| {
                                audit["fields"]["request_id"] == fields["request_id"]
                                    && matches!(
                                        audit["fields"]["event"].as_str(),
                                        Some("project.created" | "project.edit.accepted")
                                    )
                            });
                            let code = fields["code"].as_str();
                            json!({
                                "command":fields["command"].as_str(),
                                "request_id":fields["request_id"].as_str(),
                                "project":audit.and_then(|audit|audit["fields"]["project_id"].as_str()),
                                "expected_revision":audit.and_then(|audit|audit["fields"]["base_revision"].as_str()),
                                "code":code,
                                "outcome":match code { Some("OK")=>"accepted",Some(_)=>"rejected",None=>"unknown" },
                                "accepted_revision":if code==Some("OK") { audit.and_then(|audit|audit["fields"]["revision"].as_str()) } else { None },
                                "receipt":fields["receipt_id"].as_str().filter(|id|!id.is_empty()),
                            })
                        })
                        .collect()
                };
                self.write(
                    "unexpected-project-mutation",
                    &json!({
                        "expected_command":command,"completion_limit":8,
                        "overflow":overflow,"completions":completions,
                    }),
                );
                self.screenshot("unexpected-project-mutation").await;
                panic!(
                    "Native input completed an unexpected or repeated project mutation while awaiting {command}; inspect the bounded diagnostic JSON and PNG"
                );
            }
            if let Some(completed) = events.iter().find(|event| {
                event["fields"]["message"] == "command.completed"
                    && event["fields"]["command"] == command
            }) {
                let fields = &completed["fields"];
                let request_id = fields["request_id"].as_str().unwrap().to_owned();
                if project_workbench::project_mutation(command) {
                    assert!(self.consumed_mutation.replace(request_id.clone()).is_none());
                }
                let audit = events.iter().find(|event| {
                    event["fields"]["request_id"] == request_id
                        && matches!(
                            event["fields"]["event"].as_str(),
                            Some("project.created" | "project.edit.accepted")
                        )
                });
                let code = fields["code"].as_str().unwrap().to_owned();
                if code == "OK"
                    && matches!(
                        command,
                        "projects.create"
                            | "sequences.create"
                            | "clips.place"
                            | "clips.move"
                            | "clips.split"
                            | "clips.remove"
                            | "clips.link"
                            | "clips.unlink"
                            | "history.undo"
                            | "history.redo"
                            | nw_domain::projects::track_remove::COMMAND
                            | nw_domain::projects::subsequence::COMMAND
                    )
                {
                    assert!(
                        audit.is_some(),
                        "UI mutation has no correlated committed project audit event"
                    );
                }
                if code != "OK" {
                    assert!(
                        audit.is_none(),
                        "Rejected UI request must not have an accepted edit"
                    );
                }
                let committed_edit = (code == "OK"
                    && command == nw_domain::projects::subsequence::COMMAND)
                    .then(|| {
                        let audit = &audit.expect("Accepted subsequence audit")["fields"];
                        let digest = audit["canonical_subsequence_sha256"].as_str().unwrap();
                        assert_eq!(digest.len(), 64);
                        assert!(digest.bytes().all(|byte| {
                            byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()
                        }));
                        assert_eq!(audit["command"], command);
                        let receipt = fields["receipt_id"].as_str().unwrap();
                        assert_eq!(uuid::Uuid::parse_str(receipt).unwrap().to_string(), receipt);
                        assert_eq!(audit["receipt_id"], format!("{:?}", Some(receipt)));
                        let operation = audit["operation_id"].as_str().unwrap();
                        assert_eq!(uuid::Uuid::parse_str(operation).unwrap().to_string(), operation);
                        let owner = self.owner();
                        assert_eq!(owner["build"], self.identity["sha256"]);
                        json!({
                            "committed_audit":{
                                "request_id":audit["request_id"],"project":audit["project_id"],
                                "before_revision":audit["base_revision"],"after_revision":audit["revision"],
                                "operation_id":operation,"receipt_id":receipt,
                                "canonical_request_sha256":digest
                            },
                            "owner":{"root_id":owner["root_id"],"epoch":owner["epoch"],"build":owner["build"]}
                        })
                    });
                return project_workbench::Observation {
                    request_id,
                    project: audit
                        .and_then(|event| event["fields"]["project_id"].as_str())
                        .map(str::to_owned),
                    revision: audit
                        .and_then(|event| event["fields"]["revision"].as_str())
                        .map(str::to_owned),
                    expected_revision: audit
                        .and_then(|event| event["fields"]["base_revision"].as_str())
                        .map(str::to_owned),
                    code,
                    receipt: fields["receipt_id"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned),
                    inspected_asset: None,
                    navigated_gap: None,
                    matched_source_result: None,
                    committed_edit,
                };
            }
            if started.elapsed() >= Duration::from_secs(10) {
                self.timeout_image().await;
                panic!("Native project input did not complete {command}");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    async fn loaded(&mut self, reads: usize) {
        self.projection_completions(reads, None).await;
    }
    async fn loaded_after_redo(&mut self, edit: &project_workbench::Observation, clip: &str) {
        // This single-track view loads summary, bin, sequence, tracks, selected track,
        // viewport and then the selected clip. Only the clip may be missing, followed
        // by the successful summary reread. The audit digest binds the failed entity.
        let commands = [
            "projects.inspect",
            "projects.inspect",
            "sequences.inspect",
            "sequences.inspect",
            "projects.inspect",
            "sequences.inspect",
            "projects.inspect",
            "projects.inspect",
        ];
        assert_eq!(edit.code, "OK");
        assert!(edit.receipt.is_some());
        let (session, sequence) = edit.request_id.rsplit_once('-').unwrap();
        let mut previous: u64 = sequence.parse().unwrap();
        let projections = self.projection_completions(commands.len(), Some(6)).await;
        for (fields, command) in projections.iter().zip(commands) {
            assert_eq!(fields["command"], command);
            let (actual_session, number) = fields["request_id"]
                .as_str()
                .unwrap()
                .rsplit_once('-')
                .unwrap();
            assert_eq!(actual_session, session);
            let number: u64 = number.parse().unwrap();
            assert!(number > previous);
            previous = number;
        }
        let absent_request = &projections[6]["request_id"];
        let events = self.events();
        let claimed: Vec<_> = events
            .iter()
            .filter(|event| {
                let fields = &event["fields"];
                fields["message"] == "project.selection.missing"
                    && &fields["request_id"] == absent_request
            })
            .collect();
        let [audit] = claimed.as_slice() else {
            panic!("Native Redo must report one typed identity for its missing selection");
        };
        assert_eq!(
            audit["fields"]["entity_sha256"],
            nw_domain::projects::hash(clip.as_bytes()),
        );
        let missing = project_workbench::request(
            "projects.inspect",
            json!({"projection":"entity","entity_id":clip,"revision":edit.revision.as_deref().unwrap(),
                "include_adjacent":true,"limit":128}),
            Some(edit.project.as_deref().unwrap()),
        );
        let expected_id = missing.request_id.clone();
        let response = self.request(missing, false).await;
        assert_eq!(response.request_id, expected_id);
        assert!(!response.ok && response.receipt_id.is_none() && response.result.is_none());
        assert_eq!(response.error.unwrap().code, "OBJECT_NOT_FOUND");
    }
    async fn no_cleanup_submission(&mut self, barrier: &project_workbench::Observation) {
        let events = self.events();
        assert!(
            events.iter().any(|event| {
                let fields = &event["fields"];
                fields["message"] == "command.completed"
                    && fields["request_id"] == barrier.request_id
                    && fields["code"] == "OK"
            }),
            "The later UI response must be in the same native owner audit suffix"
        );
        assert!(
            !events.iter().any(|event| {
                let fields = &event["fields"];
                fields["message"] == "command.completed"
                    && matches!(
                        fields["command"].as_str(),
                        Some("jobs.submit" | "batches.submit")
                    )
            }),
            "The shortcut dispatched a hidden Cleanup submission"
        );
    }
    async fn request(
        &mut self,
        request: Request,
        _external: bool,
    ) -> nw_domain::commands::Response {
        let owner = self.owner();
        let response = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap()
            .post(format!(
                "http://127.0.0.1:{}/api/v1/commands",
                owner["port"].as_u64().unwrap()
            ))
            .bearer_auth(owner["bearer"].as_str().unwrap())
            .json(&request)
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        let response: nw_domain::commands::Response = response.json().await.unwrap();
        assert_eq!(response.request_id, request.request_id);
        response
    }
    async fn policy(&mut self, _phase: project_workbench::Policy, _project: Option<&str>) -> Value {
        panic!("Native owner journey must not use browser policy fixtures")
    }
    async fn reopen(&mut self) -> Value {
        let before = self.owner();
        let stderr_path = self.evidence.join("native-project-reopen-stderr.log");
        let stderr_path = if stderr_path.exists() {
            self.evidence.join("native-project-group-reopen-stderr.log")
        } else {
            stderr_path
        };
        input(&["windowactivate", "--sync", self.window]).await;
        input(&["key", "--clearmodifiers", "alt+F4"]).await;
        assert!(
            tokio::time::timeout(Duration::from_secs(10), self.app.wait())
                .await
                .expect("Project frontend close deadline")
                .unwrap()
                .success()
        );
        self.watermark = std::fs::metadata(self.root.join("logs/owner.jsonl"))
            .unwrap()
            .len();
        *self.app = desktop_command(
            self.executable,
            self.root,
            self.components,
            std::fs::File::create(stderr_path).unwrap(),
        )
        .spawn()
        .unwrap();
        let started = Instant::now();
        loop {
            let output = xdo(&["search", "--onlyvisible", "--name", "^Numera Wiz$"]).await;
            if output.status.success()
                && let Some(window) = String::from_utf8(output.stdout)
                    .unwrap()
                    .lines()
                    .find(|line| !line.is_empty() && line.bytes().all(|c| c.is_ascii_digit()))
            {
                *self.window = window.into();
                break;
            }
            assert!(
                self.app.try_wait().unwrap().is_none(),
                "Reopened frontend exited before its window"
            );
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "Reopened native window deadline"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        input(&["windowsize", self.window, "1440", "861"]).await;
        input(&["windowactivate", "--sync", self.window]).await;
        assert_eq!(self.observed("jobs.list").await.code, "OK");
        let after = self.owner();
        assert_eq!(after["root_id"], before["root_id"]);
        assert_eq!(after["canonical_root"], before["canonical_root"]);
        assert_eq!(after["build"], self.identity["sha256"]);
        json!({"reopen":"actual native frontend process","root_id":after["root_id"],"build":after["build"],"elapsed_ms":started.elapsed().as_millis().to_string(),"owner_restart_claimed":false})
    }
    fn write(&self, name: &str, value: &Value) {
        std::fs::write(
            self.evidence.join(format!("native-project-{name}.json")),
            serde_json::to_vec_pretty(value).unwrap(),
        )
        .unwrap();
    }
}
