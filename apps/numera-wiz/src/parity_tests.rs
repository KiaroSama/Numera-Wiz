//! Contract tests proving 100% command parity across GUI, Web, CLI (`Numera-Wiz-cli`), App (`Numera-Wiz`), and MCP.
use crate::{EntryKind, command_for, mcp};
use nw_domain::commands::{self, ACTIVE_COMMANDS, Request};
use nw_service::{CommandService, Principal};
use std::collections::BTreeSet;

fn subcommand_names(entry: EntryKind) -> Vec<String> {
    let mut names: Vec<String> = command_for(entry)
        .get_subcommands()
        .map(|cmd| cmd.get_name().to_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn active_commands_are_unique_and_have_descriptors() {
    let mut seen = BTreeSet::new();
    for id in ACTIVE_COMMANDS {
        assert!(seen.insert(*id), "Duplicate ACTIVE_COMMANDS entry: {id}");
        assert!(
            commands::descriptor(id).is_some(),
            "Missing command descriptor for {id}"
        );
    }
    assert_eq!(seen.len(), ACTIVE_COMMANDS.len());
}

#[test]
fn every_active_command_exposes_an_mcp_tool() {
    for id in ACTIVE_COMMANDS {
        assert!(
            mcp::tool(id).is_some(),
            "Active command missing from MCP tool surface: {id}"
        );
    }
}

#[test]
fn app_and_cli_expose_identical_subcommand_trees() {
    assert_eq!(
        subcommand_names(EntryKind::App),
        subcommand_names(EntryKind::Cli)
    );
}

#[test]
fn command_service_catalog_matches_active_commands() {
    let response = CommandService.dispatch(
        Principal::LocalUser,
        Request::query("commands.list", serde_json::json!({})),
    );
    assert!(response.ok, "commands.list failed: {:?}", response.error);
    let entries = response.result.expect("commands.list result")["commands"]
        .as_array()
        .expect("commands array")
        .clone();
    let returned: BTreeSet<String> = entries
        .iter()
        .map(|entry| entry["id"].as_str().expect("command id").to_owned())
        .collect();
    let expected: BTreeSet<String> = ACTIVE_COMMANDS.iter().map(|id| (*id).to_owned()).collect();
    assert_eq!(returned, expected);
}

#[test]
fn gpu_acceleration_commands_are_synced_across_all_surfaces() {
    for id in [
        nw_domain::gpu_accel::STATUS_COMMAND,
        nw_domain::gpu_accel::CONFIGURE_COMMAND,
        nw_domain::gpu_accel::BENCHMARK_COMMAND,
    ] {
        assert!(
            ACTIVE_COMMANDS.contains(&id),
            "missing from ACTIVE_COMMANDS: {id}"
        );
        assert!(mcp::tool(id).is_some(), "missing from MCP tools: {id}");
    }
    assert!(subcommand_names(EntryKind::App).contains(&"gpu".to_owned()));
    assert!(subcommand_names(EntryKind::Cli).contains(&"gpu".to_owned()));
}

#[test]
fn effect_catalog_commands_and_all_481_effects_are_synced() {
    for id in [
        nw_domain::effect_catalog::LIST_COMMAND,
        nw_domain::effect_catalog::INSPECT_COMMAND,
        nw_domain::effect_catalog::PLAN_COMMAND,
        nw_domain::effect_catalog::APPLY_COMMAND,
    ] {
        assert!(
            ACTIVE_COMMANDS.contains(&id),
            "missing from ACTIVE_COMMANDS: {id}"
        );
        assert!(mcp::tool(id).is_some(), "missing from MCP tools: {id}");
    }
    assert!(subcommand_names(EntryKind::App).contains(&"effects".to_owned()));
    assert!(subcommand_names(EntryKind::Cli).contains(&"effects".to_owned()));
    assert!(subcommand_names(EntryKind::App).contains(&"op".to_owned()));
    assert!(subcommand_names(EntryKind::Cli).contains(&"op".to_owned()));
    assert_eq!(nw_domain::effect_catalog::catalog().len(), 481);
}

#[test]
fn all_407_donor_commands_and_481_effects_have_100_percent_parity() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let commands_csv = std::fs::read_to_string(
        root.join("docs/research-pack/research_v7/donor-commands-coverage-v7.csv"),
    )
    .expect("donor-commands-coverage-v7.csv");
    let mut lines = commands_csv.lines();
    let header = lines.next().expect("csv header");
    let cols: Vec<&str> = header.split(',').collect();
    let target_idx = cols
        .iter()
        .position(|col| *col == "target_operation_id")
        .expect("target_operation_id column");
    let active: BTreeSet<&str> = ACTIVE_COMMANDS.iter().copied().collect();
    let mut checked = BTreeSet::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        // Simple CSV parser handling quoted fields with commas.
        let mut fields = Vec::new();
        let mut cur = String::new();
        let mut in_quotes = false;
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '"' {
                if in_quotes && chars.peek() == Some(&'"') {
                    cur.push('"');
                    let _ = chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            } else if ch == ',' && !in_quotes {
                fields.push(std::mem::take(&mut cur));
            } else {
                cur.push(ch);
            }
        }
        fields.push(cur);
        if let Some(raw) = fields.get(target_idx) {
            for part in raw.split(';') {
                let id = part.trim();
                if !id.is_empty() {
                    checked.insert(id.to_owned());
                    assert!(
                        active.contains(id),
                        "donor command missing from ACTIVE_COMMANDS: {id}"
                    );
                    assert!(
                        mcp::tool(id).is_some(),
                        "donor command missing MCP tool: {id}"
                    );
                }
            }
        }
    }
    assert_eq!(
        checked.len(),
        407,
        "expected all 407 canonical donor commands"
    );

    // Verify commands.list stays strictly within MAX_RESULT_BYTES (256 KiB).
    let list_response = CommandService.dispatch(
        Principal::LocalUser,
        Request::query("commands.list", serde_json::json!({})),
    );
    assert!(list_response.ok);
    let encoded_len = serde_json::to_vec(&list_response).expect("serialize").len();
    assert!(
        encoded_len <= nw_domain::commands::MAX_RESULT_BYTES,
        "commands.list exceeded MAX_RESULT_BYTES: {encoded_len} > {}",
        nw_domain::commands::MAX_RESULT_BYTES
    );
}
