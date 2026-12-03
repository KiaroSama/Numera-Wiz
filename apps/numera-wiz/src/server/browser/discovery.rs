//! Observe real paired Chrome input and the unchanged canonical owner response.

#[path = "../../../tests/support/painted_discovery.rs"]
mod painted;

use super::test_harness::{Fixture, browser_click, driver};
use base64::Engine as _;
use nw_domain::access::AccessProfile;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    time::{Duration, Instant},
};

struct Chrome<'a> {
    fixture: &'a Fixture,
    client: &'a reqwest::Client,
    base: &'a str,
    route: &'a str,
    evidence: &'a Path,
}

impl Chrome<'_> {
    async fn command(&self, endpoint: &str, method: reqwest::Method, body: Value) -> Value {
        driver(
            self.client,
            self.base,
            method,
            &format!("{}{endpoint}", self.route),
            body,
        )
        .await
    }
}

impl painted::Surface for Chrome<'_> {
    fn evidence(&self) -> &Path {
        self.evidence
    }
    async fn capture(&mut self, path: &Path) {
        let frame = self
            .command("/screenshot", reqwest::Method::GET, Value::Null)
            .await;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(frame.as_str().unwrap())
            .unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    async fn click(&mut self, x: u32, y: u32) {
        browser_click(self.client, self.base, self.route, x, y).await;
    }
    async fn replace(&mut self, text: &str) {
        assert_eq!(self.command("/execute/async", reqwest::Method::POST,
            json!({"script":"const done = arguments[0]; requestAnimationFrame(() => requestAnimationFrame(() => done(true)));","args":[]})).await, true);
        let mut actions = vec![
            json!({"type":"keyDown","value":"\u{E009}"}),
            json!({"type":"keyDown","value":"a"}),
            json!({"type":"keyUp","value":"a"}),
            json!({"type":"keyUp","value":"\u{E009}"}),
        ];
        for character in text.chars() {
            let value = character.to_string();
            actions.push(json!({"type":"keyDown","value":value}));
            actions.push(json!({"type":"keyUp","value":value}));
        }
        self.command(
            "/actions",
            reqwest::Method::POST,
            json!({"actions":[{"type":"key","id":"keyboard","actions":actions}]}),
        )
        .await;
    }
    async fn before_send(&mut self) {
        self.fixture.observed_reports.lock().await.clear();
    }
    async fn output(&mut self, expected: &str, _copy: (u32, u32)) -> (String, Value) {
        let started = Instant::now();
        loop {
            if let Some(observed) = self.fixture.observed_reports.lock().await.pop_front() {
                assert_eq!(
                    observed.command_id, expected,
                    "The reviewed query must reach the owner once"
                );
                assert_eq!(observed.status, 200);
                assert_eq!(observed.response["ok"], true);
                assert_eq!(observed.response["request_id"], observed.request_id);
                assert!(observed.response["receipt_id"].is_null());
                assert!(observed.project_id.is_none() && observed.expected_revision.is_none());
                return (observed.request_id, observed.response["result"].clone());
            }
            assert!(
                started.elapsed() < Duration::from_secs(8),
                "No observed Chrome Commands response"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

pub(super) async fn run(
    fixture: &Fixture,
    client: &reqwest::Client,
    base: &str,
    route: &str,
    evidence: &Path,
) {
    let profile = || {
        fixture
            .owner
            .service
            .store
            .get::<AccessProfile>("profile/browser")
            .unwrap()
            .unwrap()
    };
    let before = serde_json::to_value(profile()).unwrap();
    let revision = profile().revision.to_string();
    let mut assets = crate::web_assets::ASSETS
        .iter()
        .filter(|asset| asset.path.ends_with(".wasm"));
    let wasm = assets.next().expect("Exact embedded WASM application");
    assert!(assets.next().is_none());
    {
        let mut observed = fixture.observed_reports.lock().await;
        observed.clear();
        observed.discovery = true;
    }
    let mut chrome = Chrome {
        fixture,
        client,
        base,
        route,
        evidence,
    };
    tokio::time::timeout(
        Duration::from_secs(140),
        painted::run(
            &mut chrome,
            json!({
                "source":crate::web_assets::UI_SOURCE,"surface":"browser-gui","profile":"browser",
                "wasm":{"bytes":wasm.bytes.len(),"sha256":hex::encode(Sha256::digest(wasm.bytes))},
                "observation":"paired_chrome_wire_and_painted_result"
            }),
            &revision,
        ),
    )
    .await
    .expect("Paired Chrome Commands workspace deadline");
    assert_eq!(
        serde_json::to_value(profile()).unwrap(),
        before,
        "Discovery must not change the paired profile"
    );
    let mut observed = fixture.observed_reports.lock().await;
    observed.discovery = false;
    observed.clear();
}
