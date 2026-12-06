//! Exercise the public Commands workspace using only actual pointer and text input.

#[path = "painted_capability_clear.rs"]
pub(super) mod capability_clear;

#[path = "effect_availability.rs"]
mod effect_availability;

#[path = "painted_discovery/words.rs"]
mod words;

use nw_domain::commands::Request;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{future::Future, path::Path, time::Duration};

const LIST: &str = "commands.list";
const SCHEMA: &str = "commands.schema";
const SAMPLE: &str = "projects.inspect";

pub trait Surface {
    fn evidence(&self) -> &Path;
    fn capture(&mut self, path: &Path) -> impl Future<Output = ()>;
    fn click(&mut self, x: u32, y: u32) -> impl Future<Output = ()>;
    fn replace(&mut self, text: &str) -> impl Future<Output = ()>;
    fn before_send(&mut self) -> impl Future<Output = ()>;
    fn before_reviewed_send(&mut self, _command: &str) -> impl Future<Output = ()> {
        self.before_send()
    }
    fn output(&mut self, command: &str, copy: (u32, u32)) -> impl Future<Output = (String, Value)>;
}

async fn target(
    surface: &mut impl Surface,
    file: &str,
    label: &str,
    rows: std::ops::RangeInclusive<u32>,
) -> words::Rect {
    target_with_budget(surface, file, label, rows, Duration::from_secs(20)).await
}

async fn target_with_budget(
    surface: &mut impl Surface,
    file: &str,
    label: &str,
    rows: std::ops::RangeInclusive<u32>,
    budget: Duration,
) -> words::Rect {
    let path = surface.evidence().join(format!("commands-{file}.png"));
    tokio::time::timeout(budget, async {
        loop {
            surface.capture(&path).await;
            if let Some(hit) = words::find(&path, label, &rows).await {
                return hit;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "Missing unique Commands label {label:?} in {}",
            path.display()
        )
    })
}

async fn press(
    surface: &mut impl Surface,
    file: &str,
    label: &str,
    rows: std::ops::RangeInclusive<u32>,
) {
    let (x, y) = target(surface, file, label, rows).await.center();
    surface.click(x, y).await;
}

async fn open_picker(surface: &mut impl Surface, stage: &str) {
    let path = surface
        .evidence()
        .join(format!("commands-{stage}-opening.png"));
    // Allow one bounded filter scan and both toolbar lookups before retrying.
    tokio::time::timeout(Duration::from_secs(45), async {
        loop {
            surface.capture(&path).await;
            if let Some(filter) = words::filter(&path).await {
                let (x, y) = filter.center();
                surface.click(x, y).await;
                return;
            }
            // A visible toolbar button can still be disabled while the owner
            // finishes loading. Once the workspace has switched, let it settle.
            if words::find(&path, "Return to workspace", &(0..=40))
                .await
                .is_none()
                && let Some(commands) = words::find(&path, "Commands", &(0..=40)).await
            {
                let (x, y) = commands.center();
                surface.click(x, y).await;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Commands workspace did not open in {}", path.display()));
}

pub(super) async fn reviewed_query(
    surface: &mut impl Surface,
    stage: &str,
    command: &str,
    label: &str,
    parameters: Option<&Value>,
    result_budget: Duration,
) -> (String, Value) {
    open_picker(surface, stage).await;
    surface.replace(command).await;
    press(surface, &format!("{stage}-picker"), label, 25..=260).await;
    if let Some(parameters) = parameters {
        let caption = target(surface, "schema-field", "Parameters JSON", 50..=540).await;
        // The code editor begins on the next row under this painted caption.
        surface.click(caption.left + 12, caption.bottom + 17).await;
        surface.replace(&parameters.to_string()).await;
    }
    press(
        surface,
        &format!("{stage}-parameters"),
        "Review request",
        90..=750,
    )
    .await;
    let send = target(
        surface,
        &format!("{stage}-reviewed"),
        "Send reviewed request",
        90..=750,
    )
    .await
    .center();
    surface.before_reviewed_send(command).await;
    surface.click(send.0, send.1).await;
    let copy = target_with_budget(
        surface,
        &format!("{stage}-result"),
        "Copy result JSON",
        40..=790,
        result_budget,
    )
    .await
    .center();
    let observation = surface.output(command, copy).await;
    press(
        surface,
        &format!("{stage}-return"),
        "Return to workspace",
        0..=40,
    )
    .await;
    observation
}

fn digest(value: &Value) -> String {
    fn sorted(value: &Value) -> Value {
        match value {
            Value::Object(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(name, value)| (name.clone(), sorted(value)))
                    .collect::<std::collections::BTreeMap<_, _>>()
                    .into_iter()
                    .collect(),
            ),
            Value::Array(values) => Value::Array(values.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    hex::encode(Sha256::digest(serde_json::to_vec(&sorted(value)).unwrap()))
}

fn canonical(command: &str, params: Value) -> Value {
    let response = nw_service::CommandService.dispatch(
        nw_service::Principal::DiscoveryAgent,
        Request::query(command, params),
    );
    assert!(response.ok && response.receipt_id.is_none());
    response
        .result
        .expect("Independent static discovery oracle")
}

pub async fn run(surface: &mut impl Surface, identity: Value, policy_revision: &str) {
    let result_budget = Duration::from_secs(20);
    let (list_id, mut catalog) = reviewed_query(
        surface,
        "catalog",
        LIST,
        "Discover implemented development commands",
        None,
        result_budget,
    )
    .await;
    let (schema_id, schema) = reviewed_query(
        surface,
        "schema",
        SCHEMA,
        "Inspect a command parameter schema",
        Some(&json!({"id":SAMPLE})),
        result_budget,
    )
    .await;
    assert_ne!(list_id, schema_id);
    let authorization = catalog
        .as_object_mut()
        .unwrap()
        .remove("authorization")
        .expect("Runtime command authorization snapshot");
    assert_eq!(authorization["schema_version"], 1);
    assert_eq!(authorization["policy_revision"], policy_revision);
    assert_eq!(authorization["actions"].as_array().unwrap().len(), 13);
    let unavailable_effects = effect_availability::observe(&catalog);
    assert_eq!(catalog, canonical(LIST, json!({})), "Actual GUI catalog");
    assert_eq!(
        schema,
        canonical(SCHEMA, json!({"id":SAMPLE})),
        "Actual GUI schema"
    );
    assert_eq!(schema["id"], SAMPLE);
    let receipt = json!({
        "schema_version":1,"scope":"real_commands_workspace_discovery","identity":identity,
        "run_id":std::env::var("GITHUB_RUN_ID").ok(),"attempt":std::env::var("GITHUB_RUN_ATTEMPT").ok(),
        "registry_fingerprint":catalog["registry_fingerprint"],
        "catalog_command_count":catalog["commands"].as_array().unwrap().len(),
        "documented_unavailable_effects":unavailable_effects,
        "static_catalog_sha256":digest(&catalog),"schema_sample_id":SAMPLE,"schema_sample_sha256":digest(&schema),
        "catalog_request_id":list_id,"schema_request_id":schema_id,
        "authorization":{"policy_revision":policy_revision,"sha256":digest(&authorization)},
        "qualifies_all_operations":false
    });
    let encoded = serde_json::to_vec_pretty(&receipt).unwrap();
    assert!(encoded.len() <= 16 * 1024);
    std::fs::write(surface.evidence().join("commands-discovery.json"), encoded).unwrap();
}
