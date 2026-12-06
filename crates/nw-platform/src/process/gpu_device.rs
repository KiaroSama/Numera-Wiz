//! Observe an explicitly selected NVIDIA UUID through the installed system driver.
use super::*;

#[derive(Debug, PartialEq, Eq)]
pub struct NvidiaDeviceObservation {
    pub uuid: String,
    pub driver: String,
    pub memory_mib: u64,
}

#[cfg(any(test, all(windows, target_arch = "x86_64", feature = "wddm-preflight")))]
#[derive(Debug, PartialEq, Eq)]
pub struct NvidiaFreeMemory {
    pub free_mib: u64,
    pub total_mib: u64,
}

/// Sample current device-wide memory in the owner preflight.
#[cfg(all(windows, target_arch = "x86_64", feature = "wddm-preflight"))]
pub async fn observe_nvidia_free_memory(
    expected: &nw_domain::avc_export::NvidiaBinding,
    cancel: CancellationToken,
) -> Result<NvidiaFreeMemory> {
    expected.validate_for(&expected.device)?;
    MediaProcessSession::query_nvidia_free_memory(expected, cancel).await
}

/// This reports an installed device. The owner must separately authorize it
/// and qualify the actual codec/profile and process lifecycle before use.
pub async fn observe_nvidia_device(
    device: &str,
    cancel: CancellationToken,
) -> Result<NvidiaDeviceObservation> {
    observe_selected_device(device, false, cancel).await
}

pub async fn observe_nvidia_ada_device(
    device: &str,
    cancel: CancellationToken,
) -> Result<NvidiaDeviceObservation> {
    observe_selected_device(device, true, cancel).await
}

async fn observe_selected_device(
    device: &str,
    require_ada: bool,
    cancel: CancellationToken,
) -> Result<NvidiaDeviceObservation> {
    validate_gpu_uuid(device)?;
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Device observation cancelled",
        ));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        MediaProcessSession::query_nvidia_device(device, require_ada, cancel).await
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = require_ada;
        Err(unavailable(
            "Only Windows x64 can observe the selected NVIDIA device",
        ))
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn device_arguments(device: &str, require_ada: bool) -> [String; 3] {
    [
        format!("--id={device}"),
        if require_ada {
            "--query-gpu=uuid,driver_version,memory.total,compute_cap"
        } else {
            "--query-gpu=uuid,driver_version,memory.total"
        }
        .into(),
        "--format=csv,noheader,nounits".into(),
    ]
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[expect(
    unsafe_code,
    reason = "Get the OS-provided Windows system directory using a bounded UTF-16 buffer"
)]
pub(super) fn system_nvidia_smi() -> Result<std::path::PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut path = [0u16; 1024];
    // SAFETY: the initialized buffer is writable for the supplied number of UTF-16 code units.
    let count = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    if count == 0 || count >= path.len() {
        return Err(unavailable("The Windows system directory is unavailable"));
    }
    let system = PathBuf::from(OsString::from_wide(&path[..count]));
    let program = system.join("nvidia-smi.exe");
    if !program.is_absolute() || !program.is_file() {
        return Err(unavailable(
            "The native Windows system directory has no NVIDIA driver utility",
        ));
    }
    Ok(program)
}

fn unavailable(message: &str) -> DomainError {
    DomainError::new("COMPUTE_UNAVAILABLE", message)
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(super) fn parse_observation(
    expected_uuid: &str,
    stdout: &[u8],
) -> Result<NvidiaDeviceObservation> {
    let invalid = || unavailable("The NVIDIA driver did not report the exact selected device");
    let row = std::str::from_utf8(stdout).map_err(|_| invalid())?.trim();
    let mut columns = row.split(',').map(str::trim);
    let [Some(uuid), Some(driver), Some(memory), None] = [
        columns.next(),
        columns.next(),
        columns.next(),
        columns.next(),
    ] else {
        return Err(invalid());
    };
    let memory_mib = memory.parse::<u64>().map_err(|_| invalid())?;
    let (major, minor) = driver.split_once('.').ok_or_else(invalid)?;
    if uuid != expected_uuid
        || memory_mib.to_string() != memory
        || !(1..=1024 * 1024).contains(&memory_mib)
        || !decimal_driver_part(major)
        || !decimal_driver_part(minor)
    {
        return Err(invalid());
    }
    Ok(NvidiaDeviceObservation {
        uuid: uuid.into(),
        driver: driver.into(),
        memory_mib,
    })
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(super) fn parse_ada_observation(
    expected_uuid: &str,
    stdout: &[u8],
) -> Result<NvidiaDeviceObservation> {
    let invalid =
        || unavailable("The selected NVIDIA device did not report compute capability 8.9");
    let row = std::str::from_utf8(stdout).map_err(|_| invalid())?.trim();
    let (identity, capability) = row.rsplit_once(',').ok_or_else(invalid)?;
    if row.contains(['\r', '\n']) || capability.trim() != "8.9" {
        return Err(invalid());
    }
    parse_observation(expected_uuid, identity.as_bytes())
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
fn decimal_driver_part(value: &str) -> bool {
    (1..=4).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(any(test, all(windows, target_arch = "x86_64", feature = "wddm-preflight")))]
pub(super) fn parse_free_memory(
    expected: &nw_domain::avc_export::NvidiaBinding,
    stdout: &[u8],
) -> Result<NvidiaFreeMemory> {
    let invalid = || unavailable("The selected NVIDIA device did not report free memory");
    let row = std::str::from_utf8(stdout).map_err(|_| invalid())?.trim();
    if row.contains(['\r', '\n']) {
        return Err(invalid());
    }
    let (identity, free) = row.rsplit_once(',').ok_or_else(invalid)?;
    let observed = parse_observation(expected.device.as_str(), identity.as_bytes())?;
    let free = free.trim();
    let free_mib = free.parse::<u64>().map_err(|_| invalid())?;
    if observed.driver != expected.driver
        || observed.memory_mib != expected.memory_mib
        || free_mib.to_string() != free
        || free_mib > observed.memory_mib
    {
        return Err(invalid());
    }
    Ok(NvidiaFreeMemory {
        free_mib,
        total_mib: observed.memory_mib,
    })
}

#[cfg(test)]
pub(super) fn observation_cases(gpu: &str) {
    let lines = format!("{gpu}, 594.48, 12282\r\n");
    let identity = parse_observation(gpu, lines.as_bytes()).unwrap();
    assert_eq!(identity.uuid, gpu);
    assert_eq!(identity.driver, "594.48");
    assert_eq!(identity.memory_mib, 12282);
    assert_eq!(
        parse_ada_observation(gpu, format!("{gpu}, 594.48, 12282, 8.9\r\n").as_bytes()).unwrap(),
        identity
    );
    for invalid in [
        format!("{gpu}, 594.48, 12282, 8.6"),
        format!("{gpu}, 594.48, 12282, N/A"),
        format!("{gpu}, 594.48, 12282, 08.9"),
        format!("{gpu}, 594.48, 12282, 8.9\n{gpu}, 594.48, 12282, 8.9"),
        "GPU-00000000-0000-0000-0000-000000000000, 594.48, 12282, 8.9".into(),
    ] {
        assert_eq!(
            parse_ada_observation(gpu, invalid.as_bytes())
                .unwrap_err()
                .code,
            "COMPUTE_UNAVAILABLE"
        );
    }
    for invalid in [
        format!("{lines}{lines}"),
        format!("{gpu}, 594., 12282"),
        format!("{gpu}, 594.48.1, 12282"),
        format!("{gpu}, 594.48, 0"),
        format!("{gpu}, 594.48, 012282"),
        format!("{gpu}, 594.48, 12282, unexpected"),
        "GPU-00000000-0000-0000-0000-000000000000, 594.48, 12282".into(),
    ] {
        assert_eq!(
            parse_observation(gpu, invalid.as_bytes()).unwrap_err().code,
            "COMPUTE_UNAVAILABLE"
        );
    }

    let expected = nw_domain::avc_export::NvidiaBinding {
        device: nw_domain::avc_export::NvidiaDeviceId::parse(gpu).unwrap(),
        driver: "594.48".into(),
        memory_mib: 12282,
    };
    for free_mib in [0, 6000, expected.memory_mib] {
        let row = format!("{gpu}, 594.48, 12282, {free_mib}\r\n");
        assert_eq!(
            parse_free_memory(&expected, row.as_bytes()).unwrap(),
            NvidiaFreeMemory {
                free_mib,
                total_mib: 12282
            }
        );
    }
    for invalid in [
        format!("{gpu}, 594.48, 12282"),
        format!("{gpu}, 594.48, 12282, 12283"),
        format!("{gpu}, 594.48, 12282, N/A"),
        format!("{gpu}, 594.48, 12282, 06000"),
        format!("{gpu}, 594.48, 12282, -1"),
        format!("{gpu}, 594.48, 12282, 0, 1"),
        format!("{gpu}, 594.48, 12281, 6000"),
        format!("{gpu}, 596.12, 12282, 6000"),
        "GPU-00000000-0000-0000-0000-000000000000, 594.48, 12282, 0".into(),
        format!("{gpu}, 594.48, 12282, 6000\n{gpu}, 594.48, 12282, 6000"),
        format!("{gpu}, 594.48, 12282\n, 6000"),
    ] {
        assert_eq!(
            parse_free_memory(&expected, invalid.as_bytes())
                .unwrap_err()
                .code,
            "COMPUTE_UNAVAILABLE"
        );
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    MediaProcessSession::query_settlement_cases();
}
