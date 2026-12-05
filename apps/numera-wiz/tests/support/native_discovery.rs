//! Read the real Commands workspace result from the isolated X11 clipboard.

#[path = "painted_discovery.rs"]
mod painted;

use super::{click, desktop_command, first_window, input, screenshot, ui_event, window_manager};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

struct Native<'a> {
    root: &'a Path,
    window: &'a str,
    evidence: &'a Path,
    after: usize,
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
        self.after = std::fs::read_to_string(self.root.join("logs/owner.jsonl"))
            .unwrap()
            .lines()
            .count();
    }
    async fn output(&mut self, command: &str, copy: (u32, u32)) -> (String, Value) {
        let event = ui_event(self.root, "command.completed", Some(command), self.after).await;
        assert_eq!(event["fields"]["code"], "OK");
        assert_eq!(event["fields"]["receipt_id"], "");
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

pub(crate) async fn run() {
    tokio::time::timeout(Duration::from_secs(150), exercise())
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
    };
    painted::run(&mut native, json!({"source":std::env::var("NW_SOURCE_SHA").unwrap(),
        "surface":"native-gui","executable":{"sha256":executable_id.sha256,"bytes":executable_id.bytes},"portable":portable.is_some(),
        "observation":"owned_x11_clipboard_and_owner_ack"}), "0").await;
    input(&["windowactivate", "--sync", &window]).await;
    input(&["key", "--clearmodifiers", "alt+F4"]).await;
    assert!(
        tokio::time::timeout(Duration::from_secs(10), app.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    let _ = wm.kill().await;
    let _ = wm.wait().await;
}
