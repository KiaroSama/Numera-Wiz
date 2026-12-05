//! Candidate helper protocol for observing one inherited Windows process.
mod windows;

pub use super::gpu_device::{NvidiaFreeMemory, observe_nvidia_free_memory};
pub use super::media_session::{WddmCapture, WddmPreflightTarget};
use nw_domain::execution::wddm_probe::encode_reply;
pub use nw_domain::execution::wddm_probe::{
    BUDGET_ARGUMENT, OUTPUT_LIMIT, ProbeIdentity, ProbeObservation, ProbeReply, ProbeStage,
    ProbeVersion, WORKER_MODE, decode_reply,
};
use nw_domain::{DomainError, Result, avc_export::NvidiaDeviceId};
use std::ffi::{OsStr, OsString};

fn invalid_arguments() -> DomainError {
    DomainError::new(
        "INVALID_WDDM_OBSERVER_ARGUMENTS",
        "The private WDDM worker requires the inherited process and exact observation identity",
    )
}

fn decimal<T: std::str::FromStr + ToString>(argument: &str) -> Result<T> {
    let value: T = argument.parse().map_err(|_| invalid_arguments())?;
    if value.to_string() != argument {
        return Err(invalid_arguments());
    }
    Ok(value)
}

/// Run only in the disposable candidate helper. Native process lifetime and
/// its inherited-handle closure stay with the caller's owned Jobs.
pub fn worker_frame(mut args: impl Iterator<Item = OsString>) -> Result<Vec<u8>> {
    let mut value = || {
        args.next()
            .and_then(|item| item.into_string().ok())
            .ok_or_else(invalid_arguments)
    };
    let handle: usize = decimal(&value()?)?;
    let creation_filetime: u64 = decimal(&value()?)?;
    let gpu_uuid = NvidiaDeviceId::parse(&value()?)?;
    let nonce = value()?;
    let version = match args.next().as_deref() {
        None => ProbeVersion::Usage,
        Some(flag) if flag == OsStr::new(BUDGET_ARGUMENT) && args.next().is_none() => {
            ProbeVersion::Budget
        }
        _ => return Err(invalid_arguments()),
    };
    if handle == 0 {
        return Err(invalid_arguments());
    }
    let identity = ProbeIdentity::new(creation_filetime, gpu_uuid, nonce)?;
    let observation = windows::observe(handle, &identity, version);
    encode_reply(identity, observation, version)
}
