//! Observe an explicitly selected NVIDIA UUID through the installed system driver.
use super::*;

#[derive(Debug, PartialEq, Eq)]
pub struct NvidiaDeviceObservation {
    pub uuid: String,
    pub driver: String,
    pub memory_mib: u64,
}

/// This reports an installed device. The owner must separately authorize it
/// and qualify the actual codec/profile and process lifecycle before use.
pub async fn observe_nvidia_device(
    device: &str,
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
        let program = system_nvidia_smi()?;
        let output = run(
            &program,
            &device_arguments(device),
            Duration::from_secs(8),
            4096,
            cancel,
        )
        .await
        .map_err(|error| {
            if error.code == "PROCESS_FAILED" {
                unavailable("NVIDIA's installed system driver could not resolve the selected UUID")
            } else {
                error
            }
        })?;
        parse_observation(device, &output.stdout)
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    Err(unavailable(
        "Only Windows x64 can observe the selected NVIDIA device",
    ))
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn device_arguments(device: &str) -> [String; 3] {
    [
        format!("--id={device}"),
        "--query-gpu=uuid,driver_version,memory.total".into(),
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
fn decimal_driver_part(value: &str) -> bool {
    (1..=4).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
pub(super) fn observation_cases(gpu: &str) {
    let lines = format!("{gpu}, 594.48, 12282\r\n");
    let identity = parse_observation(gpu, lines.as_bytes()).unwrap();
    assert_eq!(identity.uuid, gpu);
    assert_eq!(identity.driver, "594.48");
    assert_eq!(identity.memory_mib, 12282);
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
}
