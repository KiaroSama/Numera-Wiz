#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
//! Native Studio binary (`Numera-Wiz`). Shares 100% of logic with `Numera-Wiz-cli`.
fn main() -> std::process::ExitCode {
    numera_wiz::main_entry(numera_wiz::EntryKind::App)
}
