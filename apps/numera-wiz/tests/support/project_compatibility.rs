//! Actual prior/current packaged executables, exercised only by required hosted checks.
//! Synthetic cleanup plans are storage/digest fixtures and are never submitted as jobs.
use anyhow::{Context, Result, ensure};
use nw_domain::commands::{self, Descriptor};
use nw_platform::{files::RootLock, security};
use nw_store::{
    generations::{GenerationLocation, RootLease},
    versions::GenerationFacts,
};
use redb::{ReadableDatabase, ReadableTable};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
};

#[path = "project_compatibility/frozen_plans.rs"]
mod frozen_plans;
#[path = "project_compatibility/linked.rs"]
mod linked;
#[path = "project_compatibility/media_lifecycle.rs"]
mod media_lifecycle;
#[path = "project_compatibility/owner_process.rs"]
mod owner_process;
#[path = "project_compatibility/packages.rs"]
mod packages;
#[path = "project_compatibility/preservation.rs"]
mod preservation;
#[path = "project_compatibility/project_fixture.rs"]
mod project_fixture;
#[path = "project_compatibility/startup_frame.rs"]
mod startup_frame;
#[path = "project_compatibility/stderr_capture.rs"]
mod stderr_capture;
#[path = "project_compatibility/storage_snapshot.rs"]
mod storage_snapshot;

use owner_process::{Owner, OwnerRecord, cli, drain, durable, query, same_receipt};
use packages::{Binary, Configuration, configuration, environment_path};
use preservation::scenario;
use project_fixture::{
    Project, create_project, legacy_reads, migration_cli, project_write, replay_project,
    retain_request, retain_response, semantic_project,
};
use startup_frame::owner_startup_decoder_cases;
use stderr_capture::owner_stderr_diagnostic_cases;
use storage_snapshot::{
    Snapshot, closed, guard, legacy_key, preserved, projects_identical, raw_locked,
    record_snapshot, rollback, same_rollback,
};

const RECORDS: redb::TableDefinition<&str, &[u8]> = redb::TableDefinition::new("versioned_records");
const MAX_BODY: usize = 2 * 1024 * 1024;
const POPULATED_PROJECT_NAMESPACES: &[&str] = &[
    "project",
    "project-entity",
    "project-bin",
    "project-track",
    "project-clip",
    "project-op",
    "project-patch",
    "project-history",
    "project-history-summary",
    "project-reference",
];

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn file_identity(path: &Path) -> Result<Value> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Identity input must be an ordinary file"
    );
    let mut input = File::open(path)?;
    let mut hash = Sha256::new();
    let mut length = 0u64;
    let mut buffer = [0u8; 65536];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        length = length
            .checked_add(count as u64)
            .context("File byte count")?;
    }
    Ok(json!({"bytes":length,"sha256":hex::encode(hash.finalize())}))
}
fn read_json(path: &Path, limit: u64) -> Result<Value> {
    ensure!(
        fs::metadata(path)?.len() <= limit,
        "JSON file exceeds fixture bound"
    );
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn text(value: &Value, field: &str) -> Result<String> {
    Ok(value[field]
        .as_str()
        .context("Required string field missing")?
        .to_owned())
}
fn ordered(value: Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, value)| (key, ordered(value)))
                .collect::<BTreeMap<_, _>>()
                .into_iter()
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.into_iter().map(ordered).collect()),
        scalar => scalar,
    }
}
struct Evidence {
    path: PathBuf,
    events: Mutex<Vec<Value>>,
    started: Instant,
    byte_limit: Option<usize>,
}
impl Evidence {
    fn record(&self, mut event: Value) -> Result<()> {
        let mut events = self
            .events
            .lock()
            .map_err(|_| anyhow::anyhow!("Evidence lock failed"))?;
        let elapsed_ms = u64::try_from(self.started.elapsed().as_millis())
            .context("Compatibility elapsed milliseconds exceed the evidence integer range")?;
        event
            .as_object_mut()
            .context("Compatibility evidence event must be an object")?
            .insert("elapsed_ms".into(), json!(elapsed_ms));
        events.push(event);
        let bytes = serde_json::to_vec_pretty(
            &json!({"schema_version":1,"scope":"actual prior/current package storage, replay and retained-copy boundaries; no media or release qualification","events":*events}),
        )?;
        ensure!(
            self.byte_limit.is_none_or(|limit| bytes.len() <= limit),
            "Origin evidence exceeds its retained byte budget"
        );
        fs::write(&self.path, bytes)?;
        Ok(())
    }
}

pub async fn run() {
    if std::env::var("NW_COMPAT_REQUIRED").as_deref() != Ok("1") {
        return;
    }
    owner_startup_decoder_cases();
    owner_stderr_diagnostic_cases();
    // This fixed fallback preserves a failure record even if preparation/configuration
    // failed before it could create files. Required=1 is set by the workflow itself.
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/project-compatibility/evidence");
    fs::create_dir_all(&directory).expect("Create sanitized compatibility evidence directory");
    let evidence = Evidence {
        path: directory.join("preservation.json"),
        events: Mutex::new(Vec::new()),
        started: Instant::now(),
        byte_limit: None,
    };
    let fresh = Evidence {
        path: directory.join("media-fresh.json"),
        events: Mutex::new(Vec::new()),
        started: Instant::now(),
        byte_limit: Some(8 * 1024 * 1024),
    };
    let migrated = Evidence {
        path: directory.join("media-migrated-r0.json"),
        events: Mutex::new(Vec::new()),
        started: Instant::now(),
        byte_limit: Some(8 * 1024 * 1024),
    };
    let mixed = Evidence {
        path: directory.join("media-v1-to-mixed.json"),
        events: Mutex::new(Vec::new()),
        started: Instant::now(),
        byte_limit: Some(8 * 1024 * 1024),
    };
    evidence
        .record(json!({"phase":"started","status":"running","deadline_seconds":600}))
        .expect("Write compatibility start evidence");
    // Inline structured futures retain their own roots/owners. An error drops
    // siblings (and their kill-on-drop children); no detached journey can reopen
    // a root after cancellation. All journeys share the original aggregate deadline.
    let outcome = tokio::time::timeout(Duration::from_secs(600), async {
        let (_, fresh_result, migrated_result, mixed_result) = tokio::try_join!(
            scenario(&evidence),
            media_lifecycle::origin(true, &fresh),
            media_lifecycle::origin(false, &migrated),
            media_lifecycle::mixed_origin::run(&mixed),
        )?;
        {
            let events = evidence.events.lock().map_err(|_| anyhow::anyhow!("Evidence lock failed"))?;
            let original_root = events.iter().find(|event| event["phase"] == "complete")
                .context("Original seven-epoch completion")?["root_id"].clone();
            let mut all_epochs = events.iter().filter(|event| event["phase"] == "owner-ready")
                .map(|event| text(event, "epoch")).collect::<Result<BTreeSet<_>>>()?;
            ensure!(fresh_result["root_id"] != migrated_result["root_id"]
                && fresh_result["root_id"] != original_root && migrated_result["root_id"] != original_root
                && mixed_result["root_id"] != original_root && mixed_result["root_id"] != fresh_result["root_id"]
                && mixed_result["root_id"] != migrated_result["root_id"],
                "Package journeys must have distinct genuinely produced root identities");
            for result in [&fresh_result, &migrated_result, &mixed_result] {
                for epoch in result["epochs"].as_array().context("Origin completion epochs")? {
                    ensure!(all_epochs.insert(epoch.as_str().context("Origin epoch string")?.to_owned()),
                        "Package journey owner epochs must remain distinct across roots");
                }
            }
        }
        evidence.record(json!({"phase":"media-origins-complete","status":"passed",
            "same_600_second_aggregate":true,"fresh":fresh_result,"migrated_r0":migrated_result,"media_v1_to_mixed":mixed_result,
            "resource_and_rss_qualification":"unqualified",
            "scope":"Actual adopted-r1, fresh and migrated-r0 package lifecycle only; cut points, RSS, general media, named clients, owner hardware, full D12 and full v1 remain unqualified"}))
    }).await;
    match outcome {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            evidence.record(json!({"phase":"failed","status":"failed","reason":"Actual required package preservation assertion failed; last sanitized event identifies boundary"})).expect("Write compatibility failure evidence");
            panic!("Actual prior/current package compatibility failed: {error:#}");
        }
        Err(_) => {
            evidence.record(json!({"phase":"failed","status":"failed","reason":"600-second preservation deadline; retained owned children are terminated only for cleanup; no dirty reopen is attempted"})).expect("Write compatibility deadline evidence");
            panic!("Actual prior/current package preservation deadline");
        }
    }
}
