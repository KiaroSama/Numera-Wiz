#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
//! Native Studio binary (`Numera Wiz`). Shares 100% of logic with `Numera-Wiz-cli`.

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "Standard NVIDIA Optimus discrete GPU selection symbol exported by the Windows desktop executable."
)]
#[unsafe(no_mangle)]
#[used]
pub static NvOptimusEnablement: u32 = 1;

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "Standard AMD PowerXpress discrete GPU selection symbol exported by the Windows desktop executable."
)]
#[unsafe(no_mangle)]
#[used]
pub static AmdPowerXpressRequestHighPerformance: i32 = 1;

fn main() -> std::process::ExitCode {
    numera_wiz::main_entry(numera_wiz::EntryKind::App)
}
