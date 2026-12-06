//! Prepare and hand off a checked finite source or Program preview.
use super::*;

/// A checked cache lease and, for Program, its checked project generation.
pub struct BrowserSegmentDelivery {
    segment: Arc<nw_engine::BrowserSegment>,
    program_generation: Option<u64>,
}

impl BrowserSegmentDelivery {
    pub fn bytes(&self) -> &[u8] {
        &self.segment.bytes
    }
}

impl Service {
    pub fn browser_segment_bytes(
        &self,
        context: &Context,
        id: &str,
    ) -> Result<Arc<nw_engine::BrowserSegment>> {
        self.browser_segment_bytes_cancellable(context, id, &CancellationToken::new())
    }

    pub fn browser_segment_bytes_cancellable(
        &self,
        context: &Context,
        id: &str,
        cancel: &CancellationToken,
    ) -> Result<Arc<nw_engine::BrowserSegment>> {
        self.prepare_browser_segment_delivery(context, id, cancel)
            .map(|delivery| delivery.segment)
    }

    pub fn prepare_browser_segment_delivery(
        &self,
        context: &Context,
        id: &str,
        cancel: &CancellationToken,
    ) -> Result<BrowserSegmentDelivery> {
        let (segment, authority) = {
            let mut segments = self.browser_segments.lock().map_err(|_| lock_error())?;
            let now = Instant::now();
            segments.retain(|_, entry| now < entry.expires);
            let entry = segments
                .get(id)
                .filter(|entry| entry.owned_by(context))
                .ok_or_else(DomainError::object_not_found)?;
            (entry.segment.clone(), entry.authority.clone())
        };
        // Keep program authorization and the exact cached lease aligned at handoff.
        let delivery = match &authority {
            SegmentAuthority::Source {
                asset_id,
                sha256,
                stamp,
            } => {
                let asset: Asset = self
                    .store
                    .get(&named("asset", asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                if asset.identity.sha256 != *sha256 {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "The registered preview source changed",
                    ));
                }
                self.complete_analysis(context, &[&asset], SOURCE_COMMAND, cancel)?;
                stamp.revalidate()?;
                None
            }
            SegmentAuthority::Program { .. } => {
                let delivery = lock_media_mutation(&self.mutation, cancel, || Ok(()))?;
                self.recheck_program_capture(context, &authority)?;
                Some(delivery)
            }
        };
        if cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Media delivery stopped"));
        }
        let segments = self.browser_segments.lock().map_err(|_| lock_error())?;
        checked_segment_lease(segments.get(id), context, &segment)?;
        let program_generation = delivery
            .as_ref()
            .map(|_| self.program_project_generation.load(Ordering::Relaxed));
        Ok(BrowserSegmentDelivery {
            segment,
            program_generation,
        })
    }

    /// Run a short transport callback while the checked lease and revision are
    /// current. Contention or a generation change asks the caller to revalidate.
    pub fn try_handoff_browser_segment<T>(
        &self,
        context: &Context,
        id: &str,
        delivery: &BrowserSegmentDelivery,
        handoff: impl FnOnce() -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        use std::sync::TryLockError;
        let _publication = if let Some(authorized) = delivery.program_generation {
            let guard = match self.mutation.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Poisoned(_)) => return Err(lock_error()),
            };
            if self.program_project_generation.load(Ordering::Relaxed) != authorized {
                return Ok(None);
            }
            Some(guard)
        } else {
            None
        };
        let segments = match self.browser_segments.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(_)) => return Err(lock_error()),
        };
        checked_segment_lease(segments.get(id), context, &delivery.segment)?;
        handoff()
    }
}

fn checked_segment_lease(
    entry: Option<&BrowserSegmentLease>,
    context: &Context,
    segment: &Arc<nw_engine::BrowserSegment>,
) -> Result<()> {
    entry
        .filter(|entry| {
            entry.owned_by(context)
                && Instant::now() < entry.expires
                && Arc::ptr_eq(&entry.segment, segment)
        })
        .map(|_| ())
        .ok_or_else(DomainError::object_not_found)
}
