//! Integration smoke checks for the headless `Numera-Wiz-cli` binary.
use std::process::Command;

#[test]
fn cli_binary_runs_headless_commands_and_points_agents_to_itself() {
    let bin = env!("CARGO_BIN_EXE_Numera-Wiz-cli");

    let version = Command::new(bin).arg("--version").output().unwrap();
    assert!(
        version.status.success(),
        "{}",
        String::from_utf8_lossy(&version.stderr)
    );
    let version_text = String::from_utf8_lossy(&version.stdout);
    assert!(
        version_text.contains("Numera-Wiz-cli"),
        "unexpected --version output: {version_text}"
    );

    let help = Command::new(bin).output().unwrap();
    assert!(
        help.status.success(),
        "no-arg CLI failed: {}",
        String::from_utf8_lossy(&help.stderr)
    );
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(
        help_text.contains("Usage: Numera-Wiz-cli"),
        "expected headless help on no-arg invocation, got: {help_text}"
    );

    let setup_data = tempfile::tempdir().unwrap();
    let unused_dir = setup_data.path().join("never-created");
    let setup = Command::new(bin)
        .arg("--data-dir")
        .arg(&unused_dir)
        .args(["agents", "setup", "--client", "generic"])
        .output()
        .unwrap();
    assert!(
        setup.status.success(),
        "agents setup failed: {}",
        String::from_utf8_lossy(&setup.stderr)
    );
    let config: serde_json::Value = serde_json::from_slice(&setup.stdout).unwrap();
    let command = config["mcpServers"]["numera-wiz"]["command"]
        .as_str()
        .expect("mcpServers.numera-wiz.command");
    assert!(
        command.contains("Numera-Wiz-cli"),
        "expected agents setup to point to Numera-Wiz-cli, got: {command}"
    );
    assert!(!unused_dir.exists());

    let data = tempfile::tempdir().unwrap();
    let commands = Command::new(bin)
        .arg("--data-dir")
        .arg(data.path())
        .args(["commands", "list"])
        .output()
        .unwrap();
    assert!(
        commands.status.success(),
        "commands list failed: {}",
        String::from_utf8_lossy(&commands.stderr)
    );
    let listed: serde_json::Value = serde_json::from_slice(&commands.stdout).unwrap();
    assert_eq!(listed["ok"], true);
    assert!(
        listed["result"]["commands"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
    );

    let doctor = Command::new(bin)
        .arg("--data-dir")
        .arg(data.path())
        .arg("doctor")
        .output()
        .unwrap();
    assert!(
        doctor.status.success(),
        "doctor failed: {}",
        String::from_utf8_lossy(&doctor.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert_eq!(report["product"], "Numera Wiz");
    assert_eq!(report["media_gpu_initialized"], false);
}
