//! CLI and actual official-SDK stdio parity and authorization regressions.
use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};
use std::process::Command;
// These cases launch independent unoptimized owners. Isolate those workloads so
// hosted VM contention does not consume the unchanged 20-second bootstrap budget.
// The dedicated same-root case below still starts three frontends concurrently.
static OWNER_CASE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[path = "support/project_compatibility.rs"]
mod project_compatibility;

#[path = "support/discovery_receipt.rs"]
mod discovery_receipt;
#[path = "support/evidence.rs"]
mod evidence;
#[path = "../src/install_root.rs"]
mod install_root;
#[path = "interfaces/mcp_contract.rs"]
mod mcp_contract;
#[path = "interfaces/migration_transport.rs"]
mod migration_transport;
#[path = "interfaces/owner_credentials.rs"]
mod owner_credentials;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "interfaces/public_launcher.rs"]
mod public_launcher;

use mcp_contract::{project_mcp_output_contract, project_mcp_wire_pages};
use migration_transport::{migration_cli, migration_owner_http};
use owner_credentials::{
    native_owner_credential_files, native_owner_mcp_query, reject_ambiguous_owner_bridge,
};

fn retain_owner_logs(data: &std::path::Path, label: &str) -> evidence::RetainLogs {
    evidence::RetainLogs {
        source: data.join("logs"),
        destination: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/interface-evidence")
            .join(format!("{label}-{}", uuid::Uuid::new_v4())),
    }
}
#[test]
fn cli_stdout_is_canonical_json_and_index_zero_survives() {
    let _case = OWNER_CASE.blocking_lock();
    let request_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clean-resolve.json");
    let data = tempfile::tempdir().unwrap();
    let packaged = data.path().join("Numera Wiz.app/Contents/MacOS/Numera-Wiz");
    let home = data.path().join("User فضای آزمایش");
    assert_eq!(
        install_root::default_data_directory(&packaged, true, || Some(home.clone())).unwrap(),
        home.join("Library/Application Support/Numera Wiz")
    );
    assert_eq!(
        install_root::default_data_directory(&packaged, true, || None)
            .unwrap_err()
            .code,
        "DATA_ROOT_UNAVAILABLE"
    );
    let standalone = data.path().join("Numera-Wiz");
    assert_eq!(
        install_root::default_data_directory(&standalone, true, || {
            panic!("Standalone root needs no home lookup")
        })
        .unwrap(),
        data.path()
    );
    assert_eq!(
        install_root::default_data_directory(&packaged, false, || {
            panic!("A non-macOS installation needs no home lookup")
        })
        .unwrap(),
        packaged.parent().unwrap()
    );
    let setup_root = data.path().join("Agent state مسیر");
    let setup_components = data.path().join("Media components پوشه");
    let configure = |client: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_Numera-Wiz"));
        command
            .arg("--data-dir")
            .arg(&setup_root)
            .arg("--components-dir")
            .arg(&setup_components)
            .args(["agents", "setup", "--client", client]);
        command
    };
    let actual = configure("cursor").output().unwrap();
    assert!(
        actual.status.success(),
        "{}",
        String::from_utf8_lossy(&actual.stderr)
    );
    let config: serde_json::Value = serde_json::from_slice(&actual.stdout).unwrap();
    let server = &config["mcpServers"]["numera-wiz"];
    let executable = std::path::Path::new(server["command"].as_str().unwrap());
    assert!(executable.is_absolute() && executable.is_file());
    assert_eq!(server["type"], "stdio");
    let root = std::path::absolute(&setup_root).unwrap();
    let components = std::path::absolute(&setup_components).unwrap();
    assert_eq!(
        server["args"],
        serde_json::json!([
            "--data-dir",
            root,
            "--components-dir",
            components,
            "--access-profile",
            "agent",
            "bridge",
            "--transport",
            "stdio"
        ])
    );
    assert!(!setup_root.exists() && !setup_components.exists());

    let path = data.path().join("agent-config").join("codex-mcp.toml");
    let saved = configure("codex")
        .arg("--output")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    assert!(saved.stdout.is_empty());
    let existing = std::fs::read_to_string(&path).unwrap();
    let lines = existing.lines().collect::<Vec<_>>();
    assert_eq!(lines[0], "[mcp_servers.numera-wiz]");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(lines[1].strip_prefix("command = ").unwrap())
            .unwrap(),
        server["command"],
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(lines[2].strip_prefix("args = ").unwrap())
            .unwrap(),
        server["args"],
    );
    let collision = configure("claude")
        .arg("--output")
        .arg(&path)
        .output()
        .unwrap();
    assert!(!collision.status.success());
    assert_eq!(std::fs::read_to_string(path).unwrap(), existing);
    assert!(!setup_root.exists());
    let _logs = retain_owner_logs(data.path(), "cli");
    let output = Command::new(env!("CARGO_BIN_EXE_Numera-Wiz"))
        .env("NW_NO_SYSTEM_FFMPEG", "1")
        .arg("--data-dir")
        .arg(data.path())
        .args(["request", "--file"])
        .arg(request_path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "CLI owner failure: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["ok"], true);
    assert_eq!(
        response["result"]["streams"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["index"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![0, 1, 3]
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("[INFO]"));
    let doctor = Command::new(env!("CARGO_BIN_EXE_Numera-Wiz"))
        .env("NW_NO_SYSTEM_FFMPEG", "1")
        .arg("--data-dir")
        .arg(data.path())
        .arg("doctor")
        .output()
        .unwrap();
    assert!(doctor.status.success());
    let doctor: serde_json::Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert_eq!(doctor["media_components"]["status"], "unavailable");
    assert_eq!(
        doctor["media_components"]["error"]["code"],
        "COMPONENT_UNAVAILABLE"
    );
    assert_eq!(doctor["media_gpu_initialized"], false);
}
#[tokio::test]
async fn official_stdio_discovery_is_clean_and_does_not_inherit_owner() {
    let _case = OWNER_CASE.lock().await;
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_Numera-Wiz"));
    let data = tempfile::tempdir().unwrap();
    let _logs = retain_owner_logs(data.path(), "discovery");
    command.arg("--data-dir").arg(data.path()).arg("bridge");
    let client = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    // Capture every wire page before list_all_tools flattens the same discovery.
    let pages = discovery_receipt::tool_pages(&client).await;
    let tools = client.list_all_tools().await.unwrap();
    let paged: Vec<_> = pages.iter().flat_map(|page| &page.tools).collect();
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_ref())
            .collect::<Vec<_>>(),
        paged
            .iter()
            .map(|tool| tool.name.as_ref())
            .collect::<Vec<_>>()
    );
    assert!(tools.iter().any(|tool| tool.name == "jobs.submit"));
    assert!(!tools.iter().any(|tool| tool.name == "shell.execute"));
    let listed = client
        .call_tool(
            CallToolRequestParams::new("commands.list")
                .with_arguments(rmcp::object!({"params":{}})),
        )
        .await
        .unwrap();
    let value = serde_json::to_value(listed).unwrap();
    assert_eq!(
        value["structuredContent"]["ok"], true,
        "Owner command error: {}",
        value["structuredContent"]["error"]
    );
    let stdio_discovery = discovery_receipt::Observation::capture(
        &client,
        value["structuredContent"]["result"].clone(),
        &pages,
    )
    .await;
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/clean-resolve.json")).unwrap();
    let denied = client
        .call_tool(
            CallToolRequestParams::new("streams.clean.resolve")
                .with_arguments(rmcp::object!({"params":fixture["params"].clone()})),
        )
        .await
        .unwrap();
    let value = serde_json::to_value(denied).unwrap();
    assert_eq!(
        value["structuredContent"]["error"]["code"],
        "PERMISSION_DENIED"
    );
    project_mcp_output_contract(&pages);
    let wire_page = project_mcp_wire_pages(data.path(), &pages).await;
    let owner_profiles =
        native_owner_mcp_query(data.path(), "access.profiles.list", serde_json::json!({})).await;
    assert_eq!(owner_profiles["ok"], true);
    assert!(owner_profiles["result"].as_array().unwrap().len() >= 2);
    let still_scoped = client
        .call_tool(
            CallToolRequestParams::new("access.profiles.list")
                .with_arguments(rmcp::object!({"params":{}})),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(still_scoped).unwrap()["structuredContent"]["error"]["code"],
        "PERMISSION_DENIED",
        "Explicit owner access on another bridge must not change the original scoped session"
    );
    let forbidden = data.path().join("must-not-create-credentials/token");
    let refused = client
        .call_tool(
            CallToolRequestParams::new("access.credentials.issue").with_arguments(rmcp::object!({
                "params":{"profile":"agent"},"credential_file":forbidden.to_str().unwrap(),
            })),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(refused).unwrap()["structuredContent"]["error"]["code"],
        "PERMISSION_DENIED"
    );
    assert!(!forbidden.parent().unwrap().exists());
    let http_discovery = native_owner_credential_files(data.path()).await;
    reject_ambiguous_owner_bridge().await;
    client.cancel().await.unwrap();
    discovery_receipt::compare_and_retain(data.path(), stdio_discovery, http_discovery, &wire_page)
        .await;
}

async fn wait_for_idle_owner_unlock(root: &std::path::Path) {
    let start = std::time::Instant::now();
    loop {
        match nw_platform::files::RootLock::acquire(&root.join("state/generations/1")) {
            Ok(lock) => {
                drop(lock);
                return;
            }
            Err(error) => assert_eq!(error.code, "OWNER_BUSY"),
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(35),
            "Idle owner did not drain while its stdio bridge remained alive"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}
fn initialize_legacy_owner_fixture(root: &std::path::Path) {
    let lease = nw_store::generations::RootLease::acquire(root).unwrap();
    drop(nw_store::Store::open_selected(&lease).unwrap());
}
#[tokio::test]
async fn official_stdio_reconnects_after_idle_without_changing_its_principal() {
    let _case = OWNER_CASE.lock().await;
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
        use serde_json::Value;
        let data = tempfile::tempdir().unwrap();
        initialize_legacy_owner_fixture(data.path());
        let _logs = retain_owner_logs(data.path(), "reattach");
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_Numera-Wiz"));
        command.arg("--data-dir").arg(data.path()).arg("bridge");
        let client = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
        macro_rules! scope {
            ($client:expr) => {{
                let response = $client.call_tool(CallToolRequestParams::new("access.replay_scope.create")
                    .with_arguments(rmcp::object!({"params":{}}))).await.unwrap();
                let response = serde_json::to_value(response).unwrap();
                assert_eq!(response["structuredContent"]["ok"], true, "Owner scope error: {}",response["structuredContent"]["error"]);
                let scope = response["structuredContent"]["result"]["replay_scope"].as_str().unwrap();
                let payload = URL_SAFE_NO_PAD.decode(scope.split_once('.').unwrap().0).unwrap();
                serde_json::from_slice::<Value>(&payload).unwrap()
            }};
        }
        let first = scope!(client);
        let runtime_path = data.path().join("runtime/owner.json");
        let original: Value = serde_json::from_slice(&nw_platform::security::read_private(&runtime_path,16384).unwrap()).unwrap();
        wait_for_idle_owner_unlock(data.path()).await;
        let log_lease = nw_platform::files::RootLock::acquire(&data.path().join("logs"))
            .expect("Drained owner must release its log lease before its generation fence");
        drop(log_lease);
        let next = scope!(client);
        let restarted: Value = serde_json::from_slice(&nw_platform::security::read_private(&runtime_path,16384).unwrap()).unwrap();
        assert_eq!(first["principal"], next["principal"]);
        assert_eq!(first["root"], next["root"]);
        assert_eq!(original["root_id"], restarted["root_id"]);
        assert_ne!(original["epoch"], restarted["epoch"]);
        assert_ne!(original["bearer"], restarted["bearer"]);
        wait_for_idle_owner_unlock(data.path()).await;
        let replacement_principal = uuid::Uuid::new_v4().to_string();
        {
            // Simulate a replacement profile while no owner/database writer is alive.
            let store = nw_store::Store::open(&data.path().join("state/generations/1")).unwrap();
            let mut profile: nw_domain::access::AccessProfile = store.get("profile/agent").unwrap().unwrap();
            assert_eq!(profile.principal, first["principal"].as_str().unwrap());
            profile.principal = replacement_principal.clone();
            profile.revision += 1;
            store.put("profile/agent", &profile).unwrap();
        }
        let denied = client.call_tool(CallToolRequestParams::new("access.replay_scope.create")
            .with_arguments(rmcp::object!({"params":{},"context":{"request_id":"original-bridge-principal-guard"}}))).await.unwrap();
        let denied = serde_json::to_value(denied).unwrap();
        assert_eq!(denied["structuredContent"]["ok"], false);
        assert_eq!(denied["structuredContent"]["request_id"], "original-bridge-principal-guard");
        assert_eq!(denied["structuredContent"]["error"]["code"], "PRINCIPAL_CHANGED");
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_Numera-Wiz"));
        command.arg("--data-dir").arg(data.path()).arg("bridge");
        let fresh = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
        let selected = scope!(fresh);
        assert_eq!(selected["principal"], replacement_principal);
        assert_ne!(selected["principal"], first["principal"]);
        fresh.cancel().await.unwrap();
        client.cancel().await.unwrap();
        wait_for_idle_owner_unlock(data.path()).await;
    }).await.expect("Actual stdio restart/principal boundary deadline");
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    public_launcher::exercise().await;
}

#[tokio::test]
async fn concurrent_native_frontends_boot_one_owner_for_the_same_root() {
    let _case = OWNER_CASE.lock().await;
    tokio::time::timeout(std::time::Duration::from_secs(75), async {
        let data = tempfile::tempdir().unwrap();
        let _logs = retain_owner_logs(data.path(), "concurrent-start");
        let mut children = tokio::task::JoinSet::new();
        for _ in 0..3 {
            let root = data.path().to_owned();
            children.spawn(async move {
                tokio::time::timeout(
                    std::time::Duration::from_secs(45),
                    tokio::process::Command::new(env!("CARGO_BIN_EXE_Numera-Wiz"))
                        .arg("--data-dir")
                        .arg(root)
                        .arg("commands")
                        .stdin(std::process::Stdio::null())
                        .kill_on_drop(true)
                        .output(),
                )
                .await
                .unwrap()
                .unwrap()
            });
        }
        let mut spawned = 0;
        while let Some(output) = children.join_next().await {
            let output = output.unwrap();
            spawned += String::from_utf8_lossy(&output.stderr)
                .lines()
                .filter(|line| line.contains("Protected owner child spawned"))
                .count();
            assert!(
                output.status.success(),
                "Concurrent owner attachment failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(response["ok"], true);
        }
        assert_eq!(
            spawned, 1,
            "Concurrent frontends launched redundant owner children"
        );
        wait_for_idle_owner_unlock(data.path()).await;
        let lines = nw_platform::security::read_private(
            &data.path().join("logs/owner.jsonl"),
            2 * 1024 * 1024 + 1024,
        )
        .unwrap();
        let owners = lines
            .split(|b| *b == b'\n')
            .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
            .filter(|row| {
                row["fields"]["message"] == "Protected structured owner logging activated"
            })
            .filter_map(|row| row["process_id"].as_u64())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            owners.len(),
            1,
            "Concurrent startup initialized redundant owner processes"
        );
    })
    .await
    .expect("Concurrent native attachment deadline");
}

#[tokio::test]
async fn actual_typed_migration_cli_replays_before_and_after_real_owner_restart() {
    let _case = OWNER_CASE.lock().await;
    tokio::time::timeout(std::time::Duration::from_secs(180), async {
        use nw_domain::commands::Request;
        use serde_json::json;
        let data = tempfile::tempdir().unwrap();
        // This journey migrates a genuine legacy factory store. True absent
        // application roots now use the separately exercised MediaV1 genesis path.
        initialize_legacy_owner_fixture(data.path());
        let _logs = retain_owner_logs(data.path(), "migration-cli");
        let input =
            nw_platform::security::private_directory(&data.path().join("requests")).unwrap();
        let issued = migration_cli(data.path(), &["access", "replay-scope", "create"]).await;
        let scope = issued["result"]["replay_scope"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut original = Request::query(
            "access.profiles.create",
            json!({"name":"before-migration","read_roots":[],"write_roots":[]}),
        );
        original.request_id = "original-profile".into();
        original.replay_scope = Some(scope.clone());
        original.idempotency_key = Some("original-profile-key".into());
        let before = migration_owner_http(data.path(), &original).await;
        let reviewed = migration_cli(data.path(), &["maintenance", "plan"]).await;
        let plan = input.join("review-λ.json");
        nw_platform::security::write_private(
            &plan,
            &serde_json::to_vec(&reviewed["result"]).unwrap(),
            false,
        )
        .unwrap();
        let submit = [
            "maintenance",
            "migrate",
            "--plan-file",
            plan.to_str().unwrap(),
            "--replay-scope",
            &scope,
            "--idempotency-key",
            "one-generation",
            "--request-id",
            "actual-migration",
        ];
        let accepted = migration_cli(data.path(), &submit).await;
        assert!(accepted["receipt_id"].is_string());
        let id = accepted["result"]["migration_id"].as_str().unwrap();
        let state = migration_cli(data.path(), &["maintenance", "inspect", id]).await;
        assert_eq!(state["result"]["phase"], "succeeded");
        let replay = migration_owner_http(data.path(), &original).await;
        assert_eq!(replay["receipt_id"], before["receipt_id"]);
        assert_eq!(replay["result"], before["result"]);
        let runtime = data.path().join("runtime/owner.json");
        let prior: serde_json::Value =
            serde_json::from_slice(&nw_platform::security::read_private(&runtime, 16384).unwrap())
                .unwrap();
        eprintln!("NW_MIGRATION_STEP:waiting_for_idle_owner");
        wait_for_idle_owner_unlock(data.path()).await;
        let retried = migration_cli(data.path(), &submit).await;
        assert_eq!(retried["receipt_id"], accepted["receipt_id"]);
        assert_eq!(retried["result"], accepted["result"]);
        let current: serde_json::Value =
            serde_json::from_slice(&nw_platform::security::read_private(&runtime, 16384).unwrap())
                .unwrap();
        assert_ne!(
            prior["epoch"], current["epoch"],
            "The test must reconnect to a new real owner"
        );
        assert_eq!(prior["root_id"], current["root_id"]);
        let replay = migration_owner_http(data.path(), &original).await;
        assert_eq!(replay["receipt_id"], before["receipt_id"]);
        assert_eq!(replay["result"], before["result"]);
        let profiles = migration_owner_http(
            data.path(),
            &Request::query("access.profiles.list", json!({})),
        )
        .await;
        assert_eq!(
            profiles["result"].as_array().unwrap().len(),
            3,
            "Replay must not create a second profile"
        );
        wait_for_idle_owner_unlock(data.path()).await;
        let lease = nw_store::generations::RootLease::acquire(data.path()).unwrap();
        let selected = lease.selection().unwrap();
        assert_eq!(selected.generation, 3);
        let store = nw_store::Store::open(&lease.path(&selected).unwrap()).unwrap();
        assert_eq!(
            store
                .adoption_revision(id, selected.activation_id.as_deref().unwrap())
                .unwrap(),
            "0"
        );
        assert_eq!(
            store
                .list::<nw_domain::maintenance::MigrationRecord>("generation-migration/", 16)
                .unwrap()
                .len(),
            1
        );
        drop(store);
        drop(lease);
        // Bootstrap a real native owner, adopt once, then use the actual typed review CLI.
        let issued = migration_cli(data.path(), &["access", "replay-scope", "create"]).await;
        let mut business = Request::query(
            "access.profiles.create",
            json!({"name":"native-promotion-review","read_roots":[],"write_roots":[]}),
        );
        business.replay_scope = Some(issued["result"]["replay_scope"].as_str().unwrap().into());
        business.idempotency_key = Some("native-promotion-review-adoption".into());
        let accepted = migration_owner_http(data.path(), &business).await;
        assert!(accepted["receipt_id"].is_string());
        let reviewed = migration_cli(data.path(), &["maintenance", "promotion", "plan"]).await;
        assert!(reviewed["receipt_id"].is_null());
        let plan: nw_domain::maintenance::promotion::GenerationPromotionPlan =
            serde_json::from_value(reviewed["result"].clone()).unwrap();
        plan.validate_hash().unwrap();
        assert_eq!(plan.source_generation, 3);
        assert_eq!(plan.target_generation, 5);
        assert_eq!(plan.source_guard.migration_id, id);
        assert_eq!(plan.source_guard.revision, "1");
        let mcp = native_owner_mcp_query(data.path(), "maintenance.promotion.plan", json!({})).await;
        assert_eq!(mcp["ok"], true);
        assert!(mcp["receipt_id"].is_null());
        let mcp_plan: nw_domain::maintenance::promotion::GenerationPromotionPlan =
            serde_json::from_value(mcp["result"].clone()).unwrap();
        mcp_plan.validate_hash().unwrap();
        assert_eq!(mcp_plan.source_guard, plan.source_guard);
        assert_eq!(mcp_plan.source_records_sha256, plan.source_records_sha256);
        // Separate reviews close/reopen the store and may observe different allocator bytes.
        // Each original plan retains its own validated hash, lifetime and space estimate.
        eprintln!(
            "Promotion review snapshots cli_source_bytes={} mcp_source_bytes={} cli_additional_bytes={} mcp_additional_bytes={}",
            plan.source_bytes, mcp_plan.source_bytes, plan.estimated_additional_bytes, mcp_plan.estimated_additional_bytes,
        );
        let logical_source = |review: &nw_domain::maintenance::promotion::GenerationPromotionPlan| {
            let mut value = serde_json::to_value(review).unwrap();
            let fields = value.as_object_mut().unwrap();
            for field in ["id", "hash", "created_at", "expires_at", "source_bytes", "estimated_additional_bytes"] {
                assert!(fields.remove(field).is_some());
            }
            value
        };
        assert_eq!(
            logical_source(&mcp_plan), logical_source(&plan),
            "Native CLI and explicit owner MCP must review the same complete logical source, ancestry and target",
        );
        let media_started = std::time::Instant::now();
        let promotion_file = input.join("promotion-review.json");
        nw_platform::security::write_private(&promotion_file, &serde_json::to_vec(&reviewed["result"]).unwrap(), false).unwrap();
        let native_scope = issued["result"]["replay_scope"].as_str().unwrap();
        let promote = [
            "maintenance", "promotion", "accept", "--plan-file", promotion_file.to_str().unwrap(),
            "--replay-scope", native_scope, "--idempotency-key", "native-media-promotion",
            "--request-id", "native-media-promotion-request",
        ];
        let promoted = migration_cli(data.path(), &promote).await;
        let promotion_id = promoted["result"]["promotion_id"].as_str().unwrap();
        assert_eq!(promotion_id, plan.id);
        let promotion_state = migration_cli(data.path(), &["maintenance", "promotion", "inspect", promotion_id]).await;
        assert_eq!(promotion_state["result"]["phase"], "succeeded");
        let retry = migration_cli(data.path(), &promote).await;
        assert_eq!(retry["receipt_id"], promoted["receipt_id"]);
        assert_eq!(retry["result"], promoted["result"]);
        let reviewed_restore = migration_cli(data.path(), &["maintenance", "promotion", "restore", "plan", promotion_id]).await;
        let restore_plan: nw_domain::maintenance::media_lifecycle::GenerationRestorationPlan =
            serde_json::from_value(reviewed_restore["result"].clone()).unwrap();
        restore_plan.validate_hash().unwrap();
        assert_eq!(restore_plan.source_generation, plan.source_generation);
        assert_eq!(restore_plan.source_activation_id, plan.source_activation_id);
        assert_eq!(restore_plan.source_operation_id, id);
        assert_eq!(restore_plan.source_guard_revision, "1");
        let restore_file = input.join("restoration-review.json");
        nw_platform::security::write_private(&restore_file, &serde_json::to_vec(&reviewed_restore["result"]).unwrap(), false).unwrap();
        let restore = [
            "maintenance", "promotion", "restore", "accept", "--plan-file", restore_file.to_str().unwrap(),
            "--replay-scope", native_scope, "--idempotency-key", "native-media-restoration",
            "--request-id", "native-media-restoration-request",
        ];
        let restored = migration_cli(data.path(), &restore).await;
        let restoration_id = restored["result"]["restoration_id"].as_str().unwrap();
        assert_eq!(restoration_id, restore_plan.id);
        let restoration_state = migration_cli(data.path(), &["maintenance", "promotion", "restore", "inspect", restoration_id]).await;
        assert_eq!(restoration_state["result"]["id"], restoration_id);
        let promotion_state = migration_cli(data.path(), &["maintenance", "promotion", "inspect", promotion_id]).await;
        assert_eq!(promotion_state["result"]["phase"], "restored");
        let retry = migration_cli(data.path(), &restore).await;
        assert_eq!(retry["receipt_id"], restored["receipt_id"]);
        assert_eq!(retry["result"], restored["result"]);
        let old_accepted = migration_cli(data.path(), &promote).await;
        assert_eq!(old_accepted["receipt_id"], promoted["receipt_id"]);
        assert_eq!(old_accepted["result"], promoted["result"]);
        let original_replay = migration_owner_http(data.path(), &original).await;
        assert_eq!(original_replay["receipt_id"], before["receipt_id"]);
        assert_eq!(original_replay["result"], before["result"]);
        let mut after_restore = Request::query("access.profiles.create", json!({
            "name":"after-media-restoration","read_roots":[],"write_roots":[],
        }));
        after_restore.replay_scope = Some(native_scope.into());
        after_restore.idempotency_key = Some("native-old-business-after-restoration".into());
        let written = migration_owner_http(data.path(), &after_restore).await;
        assert!(written["receipt_id"].is_string());
        let next = migration_cli(data.path(), &["maintenance", "promotion", "plan"]).await;
        let next_plan: nw_domain::maintenance::promotion::GenerationPromotionPlan =
            serde_json::from_value(next["result"].clone()).unwrap();
        assert_eq!(next_plan.source_generation, plan.source_generation);
        assert_eq!(next_plan.source_activation_id, plan.source_activation_id);
        assert_eq!(next_plan.source_guard.migration_id, id);
        assert_eq!(next_plan.source_guard.revision, "2");
        if let Some(directory) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
            let evidence = json!({
                "schema_version":1,"status":"passed",
                "scope":"Actual current native CLI promotion/restoration/replay and one post-restoration business adoption; not pinned-old executable or fault/power-loss qualification",
                "source_commit":std::env::var("NW_SCHEMA_VALIDATOR_SOURCE").ok(),
                "target":std::env::var("NW_SCHEMA_VALIDATOR_TARGET").ok(),
                "added_elapsed_ms":media_started.elapsed().as_millis(),
                "source_generation":plan.source_generation,"source_activation_id":plan.source_activation_id,
                "original_operation_id":id,"source_guard_before":"1","source_guard_after_old_business":"2",
                "promotion_id":promotion_id,"restoration_id":restoration_id,
                "promotion_receipt":promoted["receipt_id"],"restoration_receipt":restored["receipt_id"],
                "promotion_replayed_without_reactivation":true,"restoration_replayed_without_reoverlay":true,
                "pre_migration_receipt_unchanged":true,
            });
            let bytes = serde_json::to_vec_pretty(&evidence).unwrap();
            assert!(bytes.len() <= 4096);
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("native-media-lifecycle.json"), bytes).unwrap();
        }
    })
    .await
    .expect("Actual CLI migration/restart deadline");
    project_compatibility::run().await;
}
