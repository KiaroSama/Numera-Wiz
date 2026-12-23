//! Native Studio binary (`Numera-Wiz`). Shares 100% of logic with `Numera-Wiz-cli`.
fn main() -> std::process::ExitCode {
    numera_wiz::main_entry(numera_wiz::EntryKind::App)
}
