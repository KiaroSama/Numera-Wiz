//! Observe real paired Chrome input and the unchanged canonical owner response.

#[path = "../../../tests/support/painted_discovery.rs"]
mod painted;

use super::test_harness::{Fixture, ObservedReport, browser_click, driver};
use base64::Engine as _;
use nw_domain::access::AccessProfile;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};

struct Chrome<'a> {
    fixture: &'a Fixture,
    client: &'a reqwest::Client,
    base: &'a str,
    route: &'a str,
    evidence: &'a Path,
    discovery_requests: BTreeSet<String>,
}

impl Chrome<'_> {
    fn accept_discovery(&mut self, expected: &str, observed: ObservedReport) -> (String, Value) {
        assert_eq!(
            observed.command_id, expected,
            "Unexpected Chrome discovery completion"
        );
        assert!(observed.succeeded());
        assert_eq!(observed.response["request_id"], observed.request_id);
        assert!(observed.response["receipt_id"].is_null());
        assert!(observed.project_id.is_none() && observed.expected_revision.is_none());
        assert!(self.discovery_requests.insert(observed.request_id.clone()));
        (observed.request_id, observed.response["result"].clone())
    }

    async fn copied_result(&self, copy: (u32, u32)) -> Value {
        let text = copied_text(self.client, self.base, self.route, copy).await;
        serde_json::from_str(&text).expect("Actual Chrome Copy result JSON")
    }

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
        let reports = self.fixture.observed_reports.lock().await;
        assert!(reports.capabilities && reports.is_empty());
    }
    async fn before_reviewed_send(&mut self, selected: &str) {
        let (catalogue, schema) = {
            let mut reports = self.fixture.observed_reports.lock().await;
            assert_eq!(
                reports.len(),
                2,
                "Expected the automatic Commands catalogue and selected schema"
            );
            (reports.pop_front().unwrap(), reports.pop_front().unwrap())
        };
        let (_, catalogue) = self.accept_discovery("commands.list", catalogue);
        assert_eq!(
            catalogue["registry_fingerprint"],
            nw_domain::commands::registry_fingerprint()
        );
        assert_eq!(schema.discovery_target.as_deref(), Some(selected));
        let (_, schema) = self.accept_discovery("commands.schema", schema);
        assert_eq!(schema["id"], selected);
    }
    async fn output(&mut self, expected: &str, copy: (u32, u32)) -> (String, Value) {
        let started = Instant::now();
        let observed = loop {
            let candidate = self.fixture.observed_reports.lock().await.pop_front();
            if let Some(observed) = candidate {
                break observed;
            }
            assert!(
                started.elapsed() < Duration::from_secs(8),
                "No observed Chrome Commands response"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let (request, result) = self.accept_discovery(expected, observed);
        let copied = self.copied_result(copy).await;
        assert_eq!(copied, json!({"result":result,"receipt_id":null}));
        assert!(
            self.fixture.observed_reports.lock().await.is_empty(),
            "Unclaimed Chrome discovery completion"
        );
        (request, result)
    }
}

impl painted::capability_clear::CapabilitySurface for Chrome<'_> {
    fn owner_root(&self) -> &Path {
        self.fixture.root.path()
    }

    async fn complete(
        &mut self,
        command: &str,
        params: Value,
    ) -> painted::capability_clear::Completion {
        let started = Instant::now();
        loop {
            if let Some(observed) = self.fixture.observed_reports.lock().await.pop_front() {
                assert_eq!(observed.command_id, command);
                assert_eq!(observed.capability_params.as_ref(), Some(&params));
                assert!(observed.succeeded(), "Paired capability command refused");
                assert_eq!(observed.response["request_id"], observed.request_id);
                assert!(observed.response["receipt_id"].is_null());
                assert!(observed.project_id.is_none() && observed.expected_revision.is_none());
                let report = observed.response["result"].clone();
                if command == "capabilities.clear" {
                    assert_eq!(report, json!({"cleared":true}));
                }
                return painted::capability_clear::Completion {
                    request_id: observed.request_id,
                    report: Some(report),
                };
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "Missing paired Chrome completion for {command}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

pub(super) async fn copied_text(
    client: &reqwest::Client,
    base: &str,
    route: &str,
    copy: (u32, u32),
) -> String {
    // Observe the app's actual copy payload in this owned page without clipboard grants.
    const START: &str = r#"
        const clipboard = navigator.clipboard;
        if (!clipboard || typeof clipboard.writeText !== 'function' || window.__nwObservedCopy !== undefined) return false;
        const original = clipboard.writeText;
        const descriptor = Object.getOwnPropertyDescriptor(clipboard, 'writeText');
        window.__nwObservedCopy = {text: null};
        Object.defineProperty(clipboard, 'writeText', {configurable: true, value(text) {
            if (descriptor) Object.defineProperty(clipboard, 'writeText', descriptor);
            else delete clipboard.writeText;
            window.__nwObservedCopy.text = typeof text === 'string' && text.length <= 1048576 ? text : false;
            return original.call(clipboard, text);
        }});
        return true;
    "#;
    const TAKE: &str = r#"
        const text = window.__nwObservedCopy.text;
        if (text !== null) delete window.__nwObservedCopy;
        return text;
    "#;
    let endpoint = format!("{route}/execute/sync");
    let execute = |script| {
        driver(
            client,
            base,
            reqwest::Method::POST,
            &endpoint,
            json!({"script":script,"args":[]}),
        )
    };
    assert_eq!(execute(START).await, true);
    browser_click(client, base, route, copy.0, copy.1).await;
    let started = Instant::now();
    loop {
        let copied = execute(TAKE).await;
        if !copied.is_null() {
            return copied
                .as_str()
                .expect("Bounded Chrome Copy payload")
                .to_owned();
        }
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "Chrome did not copy the visible control's value"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

pub(super) async fn paired_authority(fixture: &Fixture, profile: &AccessProfile) -> Value {
    let owner = &fixture.owner;
    assert_eq!(owner.record.root_id, owner.service.store.root_id());
    assert_eq!(owner.record.epoch, owner.service.epoch);
    assert_eq!(
        owner.record.registry,
        nw_domain::commands::registry_fingerprint()
    );
    assert_eq!(profile.id, "browser");
    let leases = owner.leases.lock().await;
    assert_eq!(
        leases.len(),
        1,
        "Browser evidence needs the sole paired Chrome lease"
    );
    let (id, lease) = leases.iter().next().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok());
    assert!(lease.public && lease.expires > Instant::now());
    assert!(lease.listener_id.is_none() && lease.launcher_phase.is_none());
    assert_eq!(lease.profile.as_deref(), Some(profile.id.as_str()));
    assert_eq!(lease.principal, profile.principal);
    json!({
        "root_id":owner.record.root_id,"owner_epoch":owner.record.epoch,"registry":owner.record.registry,
        "principal":lease.principal,"profile":profile.id,"policy_revision":profile.revision.to_string(),
        "public_lease_id":id,"wire_parameters_observed":true,"wire_response_observed":true
    })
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
        discovery_requests: BTreeSet::new(),
    };
    tokio::time::timeout(
        Duration::from_secs(140),
        painted::run(
            &mut chrome,
            json!({
                "source":crate::web_assets::UI_SOURCE,"surface":"browser-gui","profile":"browser",
                "wasm":{"bytes":wasm.bytes.len(),"sha256":hex::encode(Sha256::digest(wasm.bytes))},
                "observation":"paired_chrome_wire_and_ui_copy_payload"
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
    {
        let mut observed = fixture.observed_reports.lock().await;
        assert!(
            observed.is_empty(),
            "Unclaimed Chrome discovery completion at exit"
        );
        assert_eq!(chrome.discovery_requests.len(), 6);
        observed.discovery = false;
        observed.capabilities = true;
    }
    let authorization = paired_authority(fixture, &profile()).await;
    let clear_receipt = painted::capability_clear::run(
        &mut chrome,
        json!({
            "source":crate::web_assets::UI_SOURCE,"surface":"browser-gui","profile":"browser",
            "wasm":{"bytes":wasm.bytes.len(),"sha256":hex::encode(Sha256::digest(wasm.bytes))},
            "authorization":authorization,
            "observation":"painted_paired_chrome_and_canonical_request_response"
        }),
    )
    .await;
    let profile_after = profile();
    assert_eq!(serde_json::to_value(&profile_after).unwrap(), before);
    assert_eq!(
        paired_authority(fixture, &profile_after).await,
        authorization
    );
    let mut observed = fixture.observed_reports.lock().await;
    observed.capabilities = false;
    assert!(observed.is_empty());
    drop(observed);
    std::fs::write(evidence.join("capability-clear.json"), clear_receipt).unwrap();
}
