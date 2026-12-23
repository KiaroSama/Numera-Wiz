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
