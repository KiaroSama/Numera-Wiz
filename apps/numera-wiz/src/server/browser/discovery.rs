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
        let mut reports = self.fixture.observed_reports.lock().await;
        if reports.capabilities {
            assert!(reports.is_empty(), "Unclaimed capability completion");
        } else {
            reports.clear();
        }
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

async fn paired_authority(fixture: &Fixture, profile: &AccessProfile) -> Value {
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
        "Capability evidence needs the sole paired Chrome lease"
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
    {
        let mut observed = fixture.observed_reports.lock().await;
        observed.discovery = false;
        observed.clear();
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
