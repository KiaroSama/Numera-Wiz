//! Keep standalone retirement within proven native ownership.
use super::*;

impl RetainedStaging {
    pub fn new_standalone(mut staging: tempfile::NamedTempFile) -> Result<Self> {
        // Path-only TempPath removal could delete an unrelated replacement
        // when conversion or a later exact namespace check fails.
        staging.disable_cleanup(true);
        let retained = Self::new(staging)?;
        #[cfg(windows)]
        retained
            .cleanup_standalone
            .store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(retained)
    }
}

#[cfg(windows)]
impl Drop for RetainedStaging {
    fn drop(&mut self) {
        if self
            .cleanup_standalone
            .load(std::sync::atomic::Ordering::Relaxed)
            && let Err(error) = self.revalidate().and_then(|()| self.remove_windows_name())
        {
            tracing::warn!(code = %error.code, "Retained standalone staging after cleanup could not be confirmed");
        }
    }
}
