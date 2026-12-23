//! Headless CLI & MCP binary (`Numera-Wiz-cli`). Shares 100% of logic with `Numera-Wiz`.
fn main() -> std::process::ExitCode {
    numera_wiz::main_entry(numera_wiz::EntryKind::Cli)
}
