//! Bound and encode the command, environment and paths passed to Windows launch.
use super::error;
use crate::process::ComputeEnvironment;
use nw_domain::Result;
use std::{os::windows::ffi::OsStrExt, path::Path};

pub(super) fn wide(value: &std::ffi::OsStr) -> Result<Vec<u16>> {
    let mut result = value.encode_wide().collect::<Vec<_>>();
    if result.len() > 32766 || result.contains(&0) {
        return Err(error("INVOCATION_DENIED", "Invalid Windows launch text"));
    }
    result.push(0);
    Ok(result)
}
pub(super) fn command_line(program: &Path, args: &[String]) -> Result<Vec<u16>> {
    let program = program.as_os_str().encode_wide().collect::<Vec<_>>();
    if program.contains(&0) || program.contains(&(b'"' as u16)) {
        return Err(error("INVOCATION_DENIED", "Invalid executable text"));
    }
    let mut result = vec![b'"' as u16];
    result.extend_from_slice(&program);
    result.push(b'"' as u16);
    for argument in args {
        result.push(b' ' as u16);
        result.push(b'"' as u16);
        let mut slashes = 0;
        for unit in argument.encode_utf16() {
            if unit == b'\\' as u16 {
                slashes += 1;
                continue;
            }
            result.extend(std::iter::repeat_n(
                b'\\' as u16,
                if unit == b'"' as u16 {
                    slashes * 2 + 1
                } else {
                    slashes
                },
            ));
            slashes = 0;
            result.push(unit);
        }
        result.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
        result.push(b'"' as u16);
    }
    if result.len() > 32766 || result.contains(&0) {
        return Err(error(
            "INVOCATION_DENIED",
            "Windows command line exceeds bound",
        ));
    }
    result.push(0);
    Ok(result)
}
pub(super) const FRAME_ENV: &str = "NUMERA_WIZ_NATIVE_FRAME_NONCE";

pub(super) fn environment(compute: Option<&ComputeEnvironment>) -> Result<Vec<u16>> {
    environment_block(compute, None)
}

#[cfg(target_arch = "x86_64")]
pub(super) fn window_environment(nonce: Option<&str>) -> Result<Vec<u16>> {
    environment_block(None, nonce)
}

fn environment_block(
    compute: Option<&ComputeEnvironment>,
    nonce: Option<&str>,
) -> Result<Vec<u16>> {
    let mut result = Vec::new();
    if let Some(compute) = compute {
        result.extend("CUDA_VISIBLE_DEVICES=".encode_utf16());
        result.extend(compute.nvidia_device.encode_utf16());
        result.push(0);
    }
    for key in ["LANG", FRAME_ENV, "SystemRoot", "TEMP", "TMP", "WINDIR"] {
        let value = if key == FRAME_ENV {
            nonce.map(std::ffi::OsString::from)
        } else {
            std::env::var_os(key)
        };
        if let Some(value) = value {
            let value = value.encode_wide().collect::<Vec<_>>();
            if value.contains(&0) {
                return Err(error("INVOCATION_DENIED", "Invalid environment value"));
            }
            result.extend(key.encode_utf16());
            result.push(b'=' as u16);
            result.extend(value);
            result.push(0);
        }
    }
    if result.len() > 32765 {
        return Err(error(
            "INVOCATION_DENIED",
            "Windows environment exceeds bound",
        ));
    }
    if result.is_empty() {
        result.push(0);
    }
    result.push(0);
    Ok(result)
}
