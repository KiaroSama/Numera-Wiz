//! Read the real Commands workspace result from the isolated X11 clipboard.

#[path = "native_command_observation.rs"]
mod frame_observation;

#[path = "painted_discovery.rs"]
mod painted;

use super::{
    click, desktop_command, first_window, input, query, screenshot, ui_event, window_manager,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[derive(Deserialize, PartialEq, Eq)]
pub(super) struct NativeOwner {
    canonical_root: PathBuf,
    pub(super) root_id: String,
    pub(super) epoch: String,
    pub(super) registry: String,
    pub(super) build: String,
}

impl NativeOwner {
    pub(super) fn read(root: &Path) -> Self {
        let bytes = nw_platform::security::read_private(&root.join("runtime/owner.json"), 16_384)
            .expect("Private native owner record");
        let owner: Self = serde_json::from_slice(&bytes).expect("Native owner identity fields");
        assert!(
            owner.canonical_root == root.canonicalize().unwrap(),
            "Native owner root differs"
        );
        assert!(!owner.root_id.is_empty());
        assert!(uuid::Uuid::parse_str(&owner.epoch).is_ok());
        owner
    }

    pub(super) fn principal(&self) -> String {
        format!("owner-{}", self.root_id)
    }

    pub(super) fn assert_event(&self, event: &Value) {
        assert_eq!(event["target"], "nw_service::runtime");
        assert_eq!(event["root_id"], self.root_id);
        assert_eq!(event["owner_epoch"], self.epoch);
        assert!(event["process_id"].as_u64().is_some_and(|pid| pid > 0));
    }
}

struct Native<'a> {
    root: &'a Path,
    window: &'a str,
    evidence: &'a Path,
    after: usize,
    capability_owner: Option<NativeOwner>,
}

impl Native<'_> {
    fn assert_query_event(&self, command: &str, event: &Value) {
        let owner = self
            .capability_owner
            .as_ref()
            .expect("Bound native capability owner");
        assert!(
            owner == &NativeOwner::read(self.root),
            "Native owner changed before acknowledgement"
        );
        owner.assert_event(event);
        assert_eq!(event["level"], "INFO");
        assert_eq!(event["fields"]["code"], "OK");
        assert_eq!(event["fields"]["receipt_id"], "");
        let request_id = event["fields"]["request_id"].as_str().unwrap();
        let bytes = nw_platform::security::read_private(
            &self.root.join("logs/owner.jsonl"),
            2 * 1024 * 1024,
        )
        .expect("Bounded protected native owner log");
        let log = std::str::from_utf8(&bytes).expect("UTF-8 native owner log");
        let mut admissions = log
            .lines()
            .skip(self.after)
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|entry| {
                entry["fields"]["message"] == "command.received"
                    && entry["fields"]["request_id"] == request_id
            });
        let admission = admissions
            .next()
            .expect("Actual native owner request admission");
        assert!(
            admissions.next().is_none(),
            "Repeated native request admission"
        );
        owner.assert_event(&admission);
        assert_eq!(admission["level"], "DEBUG");
        assert_eq!(admission["process_id"], event["process_id"]);
        assert_eq!(admission["fields"]["command"], command);
        assert_eq!(admission["fields"]["principal"], owner.principal());
    }
}

impl painted::Surface for Native<'_> {
    fn evidence(&self) -> &Path {
        self.evidence
    }
    async fn capture(&mut self, path: &Path) {
        screenshot(self.window, path).await;
    }
    async fn click(&mut self, x: u32, y: u32) {
        click(self.window, &x.to_string(), &y.to_string()).await;
    }
    async fn replace(&mut self, text: &str) {
        input(&["key", "--clearmodifiers", "ctrl+a"]).await;
        input(&["type", "--clearmodifiers", "--delay", "2", text]).await;
    }
    async fn before_send(&mut self) {
        if let Some(owner) = &self.capability_owner {
            assert!(
                owner == &NativeOwner::read(self.root),
                "Native owner changed before request"
            );
        }
        self.after = std::fs::read_to_string(self.root.join("logs/owner.jsonl"))
            .unwrap()
            .lines()
            .count();
    }
    async fn output(&mut self, command: &str, copy: (u32, u32)) -> (String, Value) {
        let event = ui_event(self.root, "command.completed", Some(command), self.after).await;
        assert_eq!(event["fields"]["code"], "OK");
        assert_eq!(event["fields"]["receipt_id"], "");
        if self.capability_owner.is_some() {
            self.assert_query_event(command, &event);
        }
        let request = event["fields"]["request_id"].as_str().unwrap().to_owned();
        let mut clipboard = arboard::Clipboard::new().expect("Private X11 test clipboard");
        let sentinel = format!("Numera Wiz discovery before {command}");
        clipboard.set_text(sentinel.clone()).unwrap();
        click(self.window, &copy.0.to_string(), &copy.1.to_string()).await;
        let started = Instant::now();
        loop {
            if let Ok(text) = clipboard.get_text()
                && text != sentinel
            {
                assert!(text.len() <= 4 * nw_domain::commands::MAX_RESULT_BYTES);
                let envelope: Value =
                    serde_json::from_str(&text).expect("Actual copied Commands result");
                assert_eq!(envelope["receipt_id"], Value::Null);
                assert!(envelope["result"].is_object());
                return (request, envelope["result"].clone());
            }
            assert!(
                started.elapsed() < Duration::from_secs(8),
                "Actual Commands Copy output did not reach X11 clipboard"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl painted::capability_clear::CapabilitySurface for Native<'_> {
    fn owner_root(&self) -> &Path {
        self.root
    }

    async fn complete(
        &mut self,
        command: &str,
        _params: Value,
    ) -> painted::capability_clear::Completion {
        let event = ui_event(self.root, "command.completed", Some(command), self.after).await;
        self.assert_query_event(command, &event);
        let request_id = event["fields"]["request_id"].as_str().unwrap();
        let report = match command {
            "capabilities.inspect" | "capabilities.refresh" => Some(
                query(self.root, "capabilities.inspect")
                    .await
                    .expect("Independent native owner readback"),
            ),
            "capabilities.clear" => None,
            _ => panic!("Unexpected capability completion {command}"),
        };
        assert!(
            self.capability_owner.as_ref() == Some(&NativeOwner::read(self.root)),
            "Native owner changed during capability readback"
        );
        painted::capability_clear::Completion {
            request_id: request_id.to_owned(),
            report,
        }
    }
}

pub(crate) async fn run() {
    tokio::time::timeout(Duration::from_secs(295), exercise())
        .await
        .expect("Native Commands workspace deadline");
}

async fn exercise() {
    let executable = PathBuf::from(std::env::var_os("NW_DESKTOP_EXE").unwrap());
    let evidence = std::env::var_os("NW_NATIVE_EVIDENCE_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/native-evidence"),
        PathBuf::from,
    );
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("discovery");
    let executable_id =
        nw_platform::files::identity(&executable, &CancellationToken::new()).unwrap();
    let portable = std::env::var("NW_DESKTOP_PORTABLE_SHA256").ok();
    if let Some(expected) = portable.as_deref() {
        assert_eq!(executable_id.sha256, expected);
    }
    let components = portable
        .is_none()
        .then(|| PathBuf::from(std::env::var_os("NW_FIXTURE_COMPONENTS").unwrap()));
    let mut wm = window_manager();
    let log = std::fs::File::create(evidence.join("commands-native-stderr.log")).unwrap();
    let mut app = desktop_command(&executable, &root, components.as_deref(), log)
        .env("RUST_LOG", "info,nw_service::runtime=debug")
        .spawn()
        .unwrap();
    let window = first_window(&mut app, Instant::now()).await;
    input(&["windowsize", &window, "1440", "861"]).await;
    input(&["windowactivate", "--sync", &window]).await;
    let mut native = Native {
        root: &root,
        window: &window,
        evidence: &evidence,
        after: 0,
        capability_owner: None,
    };
    painted::run(&mut native, json!({"source":std::env::var("NW_SOURCE_SHA").unwrap(),
        "surface":"native-gui","executable":{"sha256":executable_id.sha256,"bytes":executable_id.bytes},"portable":portable.is_some(),
        "observation":"owned_x11_clipboard_and_owner_ack"}), "0").await;
    let owner = NativeOwner::read(&root);
    assert_eq!(owner.build, executable_id.sha256);
    assert_eq!(owner.registry, nw_domain::commands::registry_fingerprint());
    let authorization = json!({
        "root_id":owner.root_id,"owner_epoch":owner.epoch,"registry":owner.registry,
        "principal":owner.principal(),"profile":null,"policy_revision":"0",
        "canonical_root_verified":true,"wire_parameters_observed":false,
        "wire_response_observed":false
    });
    native.capability_owner = Some(owner);
    let clear_receipt = painted::capability_clear::run(
        &mut native,
        json!({"source":std::env::var("NW_SOURCE_SHA").unwrap(),"surface":"native-gui",
            "executable":{"sha256":executable_id.sha256,"bytes":executable_id.bytes},"portable":portable.is_some(),
            "authorization":authorization,
            "observation":"painted_native_ui_owner_admission_ack_and_independent_readback"}),
    )
    .await;
    let frame_receipt = if portable.is_some() {
        Some(
            tokio::time::timeout(
                Duration::from_secs(85),
                frame_observation::run(&mut native, &executable, &executable_id, &clear_receipt),
            )
            .await
            .expect("Packaged native and CLI source frame observation deadline"),
        )
    } else {
        None
    };
    input(&["windowactivate", "--sync", &window]).await;
    input(&["key", "--clearmodifiers", "alt+F4"]).await;
    assert!(
        tokio::time::timeout(Duration::from_secs(10), app.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    std::fs::write(evidence.join("capability-clear.json"), clear_receipt).unwrap();
    if let Some(receipt) = frame_receipt {
        std::fs::write(evidence.join("native-cli-frame-observation.json"), receipt).unwrap();
    }
    let _ = wm.kill().await;
    let _ = wm.wait().await;
}
