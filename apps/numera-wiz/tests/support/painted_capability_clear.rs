//! Observe a component cache clear through real GUI controls and unrelated files.

use super::{Surface, press, target, target_with_budget};
use nw_platform::{
    files::source_object,
    security::{private_directory, read_private, write_private},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, future::Future, ops::RangeInclusive, path::Path, time::Duration};

const PANEL: &str = "Engine capabilities";
const INSPECT: &str = "capabilities.inspect";
const REFRESH: &str = "capabilities.refresh";
const CLEAR: &str = "capabilities.clear";
const OWNER_BYTES: &[u8] = b"unrelated owner setting\n";
const EXTERNAL_BYTES: &[u8] = b"unrelated external cache\n";

pub(in super::super) struct Completion {
    pub(in super::super) request_id: String,
    pub(in super::super) report: Option<Value>,
}

pub(in super::super) trait CapabilitySurface: Surface {
    fn owner_root(&self) -> &Path;
    fn complete(&mut self, command: &str, params: Value) -> impl Future<Output = Completion>;
}

fn read_sentinel(path: &Path, expected: &[u8]) -> Value {
    assert!(fs::symlink_metadata(path).unwrap().file_type().is_file());
    let bytes = read_private(path, expected.len() as u64).expect("Protected capability sentinel");
    assert_eq!(bytes, expected);
    json!({"bytes": bytes.len(), "sha256": hex::encode(Sha256::digest(&bytes))})
}

fn assert_report(report: &Value, cpu: &str) {
    let fingerprint = report["fingerprint"].as_str().unwrap();
    assert_eq!(fingerprint.len(), 64);
    assert!(
        fingerprint
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    assert_eq!(report["cpu_round_trip"], cpu);
    assert_eq!(report["hardware"], "unknown");
    assert!(report["nvenc"].is_null());
    if cpu == "unknown" {
        assert!(report["advertised"].is_null());
    } else {
        assert!(report["advertised"].is_object());
    }
}

async fn inspect(
    surface: &mut impl CapabilitySurface,
    stage: &str,
    button_rows: RangeInclusive<u32>,
) -> Completion {
    surface.before_send().await;
    press(surface, stage, "Inspect", button_rows).await;
    surface.complete(INSPECT, json!({})).await
}

async fn exercise(surface: &mut impl CapabilitySurface, identity: Value) -> Vec<u8> {
    let external = tempfile::tempdir().unwrap();
    let inside = private_directory(&surface.owner_root().join("capability-clear-test")).unwrap();
    let outside = private_directory(&external.path().join("sentinels")).unwrap();
    let paths = [
        inside.join("independent-owner-setting.json"),
        outside.join("independent-capability-cache.json"),
    ];
    let sentinels = paths
        .iter()
        .zip([OWNER_BYTES, EXTERNAL_BYTES])
        .map(|(path, expected)| {
            write_private(path, expected, false).expect("New private capability sentinel");
            (source_object(path).unwrap(), read_sentinel(path, expected))
        })
        .collect::<Vec<_>>();
    assert_ne!(sentinels[0].0, sentinels[1].0);

    let panel = target(surface, "capability-panel", PANEL, 100..=630).await;
    let (x, y) = panel.center();
    surface.click(x, y).await;
    // The two adjacent buttons are in the first row directly under this header.
    let buttons = panel.bottom..=(panel.bottom + 40);
    let before = inspect(surface, "capability-before", buttons.clone()).await;
    let initial = before.report.as_ref().expect("Initial component cache");
    assert_report(initial, "unknown");

    surface.before_send().await;
    press(surface, "capability-refresh", "Refresh", buttons.clone()).await;
    // The owner refresh itself can take up to 15 seconds before the button is painted.
    let (x, y) = target_with_budget(
        surface,
        "capability-refreshed",
        "Clear cache",
        140..=690,
        Duration::from_secs(35),
    )
    .await
    .center();
    let refreshed = surface.complete(REFRESH, json!({"force":true})).await;
    let report = refreshed
        .report
        .as_ref()
        .expect("Exercised component cache");
    assert_report(report, "exercised");
    for field in ["fingerprint", "ffmpeg", "ffprobe"] {
        assert_eq!(initial[field], report[field]);
    }

    surface.before_send().await;
    surface.click(x, y).await;
    target(
        surface,
        "capability-cleared",
        "Capability cache cleared",
        90..=620,
    )
    .await;
    let cleared = surface
        .complete(
            CLEAR,
            json!({"namespace":"components","fingerprint":report["fingerprint"]}),
        )
        .await;

    let after = inspect(surface, "capability-after", buttons).await;
    assert_eq!(after.report.as_ref(), Some(initial));
    let requests = [
        &before.request_id,
        &refreshed.request_id,
        &cleared.request_id,
        &after.request_id,
    ];
    assert_eq!(
        requests
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
    for ((path, expected), (object, bytes)) in paths
        .iter()
        .zip([OWNER_BYTES, EXTERNAL_BYTES])
        .zip(&sentinels)
    {
        assert_eq!(&source_object(path).unwrap(), object);
        assert_eq!(&read_sentinel(path, expected), bytes);
    }
    press(surface, "capability-return", PANEL, 100..=630).await;

    let row = json!({
        "schema_version":1,"scope":"component_capability_cache_clear","source_case":"A:F14-C",
        "identity":identity,
        "run_id":std::env::var("GITHUB_RUN_ID").ok(),"attempt":std::env::var("GITHUB_RUN_ATTEMPT").ok(),
        "namespace":"components","fingerprint":report["fingerprint"],
        "ffmpeg":report["ffmpeg"],"ffprobe":report["ffprobe"],
        "request_ids":{"initial_inspect":before.request_id,"refresh":refreshed.request_id,
            "clear":cleared.request_id,"final_inspect":after.request_id},
        "cpu_round_trip":{"initial":"unknown","refreshed":"exercised","final":"unknown"},
        "cleared":true,"sentinels":{"owner_setting":sentinels[0].1,"unrelated_external_cache":sentinels[1].1},
        "release_qualified":false
    });
    let bytes = serde_json::to_vec_pretty(&row).unwrap();
    assert!(bytes.len() <= 4096);
    bytes
}

pub(in super::super) async fn run(
    surface: &mut impl CapabilitySurface,
    identity: Value,
) -> Vec<u8> {
    tokio::time::timeout(Duration::from_secs(100), exercise(surface, identity))
        .await
        .expect("Painted component capability cache clear deadline")
}
