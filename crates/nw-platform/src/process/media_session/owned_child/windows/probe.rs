//! A worker may query only the exact live FFmpeg process already owned here.
#[cfg(test)]
mod cases;
#[cfg(feature = "wddm-preflight")]
use super::OutputReader;
use super::{Handle, OwnedChild, Result, error, failure, last_code};
#[cfg(feature = "wddm-preflight")]
use crate::process::media_session::held;
#[cfg(feature = "wddm-preflight")]
use crate::process::wddm_probe::{BUDGET_ARGUMENT, ProbeIdentity, WORKER_MODE};
#[cfg(test)]
pub(super) use cases::arm_sentinel;
#[cfg(test)]
pub(in crate::process::media_session) use cases::custody_cases;
#[cfg(feature = "wddm-preflight")]
use nw_domain::avc_export::NvidiaDeviceId;
#[cfg(feature = "wddm-preflight")]
use std::path::Path;
use std::ptr;
use windows_sys::Win32::{
    Foundation::{DuplicateHandle, FILETIME},
    System::Threading::{GetCurrentProcess, GetProcessTimes, PROCESS_QUERY_INFORMATION},
};

impl OwnedChild {
    #[cfg(feature = "wddm-preflight")]
    pub(in crate::process::media_session) fn launch_wddm_probe(
        &mut self,
        source: &OwnedChild,
        program: &Path,
        pin: &held::ExecutablePin,
        device: NvidiaDeviceId,
        check_cancelled: &dyn Fn() -> Result<()>,
    ) -> Result<(ProbeIdentity, OutputReader, OutputReader)> {
        pin.revalidate()?;
        let creation = source.duplicate_query_input(&mut self.query_input)?;
        let identity =
            ProbeIdentity::new(creation, device, uuid::Uuid::new_v4().simple().to_string())?;
        let args = [
            WORKER_MODE.into(),
            (self.query_input.raw()? as usize).to_string(),
            identity.creation_filetime.to_string(),
            identity.gpu_uuid.as_str().into(),
            identity.nonce.clone(),
            BUDGET_ARGUMENT.into(),
        ];
        let (stdout, stderr) =
            self.launch_with_input(program, &args, None, Some(pin), check_cancelled)?;
        Ok((identity, stdout, stderr))
    }

    #[expect(
        unsafe_code,
        reason = "Duplicate the coordinator's exact primary process as a noninheritable query-only handle"
    )]
    fn duplicate_query_input(&self, target: &mut Handle) -> Result<u64> {
        if !self.assigned || self.exit.is_some() || !target.absent() {
            return Err(error("WDDM_PROBE_UNAVAILABLE", "Owned source is not live"));
        }
        let process = self.process.raw()?;
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: all outputs are initialized storage, and `process` is the
        // exact original live handle owned by the same coordinator.
        if unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) }
            == 0
        {
            return Err(failure("WDDM source creation time", last_code()));
        }
        let mut duplicated = ptr::null_mut();
        // SAFETY: the pseudo handles refer to this containing process. The
        // duplicate is stored immediately and cannot inherit outside launch.
        let current = unsafe { GetCurrentProcess() };
        if unsafe {
            DuplicateHandle(
                current,
                process,
                current,
                &mut duplicated,
                PROCESS_QUERY_INFORMATION,
                0,
                0,
            )
        } == 0
        {
            return Err(failure("WDDM source query duplicate", last_code()));
        }
        target.adopt(duplicated)?;
        Ok(u64::from(creation.dwHighDateTime) << 32 | u64::from(creation.dwLowDateTime))
    }
}
