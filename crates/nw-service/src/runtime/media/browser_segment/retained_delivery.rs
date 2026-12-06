//! Prepare and hand off a checked finite source or Program preview.
use super::*;

/// A checked cache lease and its current project or scoped source authority.
pub struct BrowserSegmentDelivery {
    segment: Arc<nw_engine::BrowserSegment>,
    program_generation: Option<u64>,
    source_policy_generation: Option<Arc<()>>,
    source_stamp: Option<Arc<files::SourceStamp>>,
}

impl BrowserSegmentDelivery {
    pub fn bytes(&self) -> &[u8] {
        &self.segment.bytes
    }

    pub fn requires_source_recheck(&self) -> bool {
        self.source_stamp.is_some()
    }

    /// Check the held source without replacing its cached media or transport authority.
    /// The caller must use a blocking worker.
    pub fn revalidate_source(&self) -> Result<()> {
        if let Some(stamp) = &self.source_stamp {
            stamp.revalidate()?;
        }
        Ok(())
    }

    pub fn same_retained_segment(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.segment, &other.segment)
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
        let delivery = self.prepare_browser_segment_delivery(context, id, cancel)?;
        self.finish_browser_segment_bytes(context, id, cancel, delivery)
    }

    pub(super) fn finish_browser_segment_bytes(
        &self,
        context: &Context,
        id: &str,
        cancel: &CancellationToken,
        delivery: BrowserSegmentDelivery,
    ) -> Result<Arc<nw_engine::BrowserSegment>> {
        if delivery.source_policy_generation.is_none() {
            return Ok(delivery.segment);
        }
        self.try_handoff_browser_segment(context, id, &delivery, || {
            if cancel.is_cancelled() {
                return Err(DomainError::new("CANCELLED", "Media delivery stopped"));
            }
            Ok(Some(delivery.segment.clone()))
        })?
        .ok_or_else(|| {
            DomainError::new(
                "PERMISSION_DENIED",
                "The scoped preview authority could not be confirmed at delivery",
            )
        })
    }

    pub fn prepare_browser_segment_delivery(
        &self,
        context: &Context,
        id: &str,
        cancel: &CancellationToken,
    ) -> Result<BrowserSegmentDelivery> {
        self.prepare_browser_segment_observing(context, id, cancel, || {})
    }

    pub(super) fn prepare_browser_segment_observing(
        &self,
        context: &Context,
        id: &str,
        cancel: &CancellationToken,
        captured: impl FnOnce(),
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
        captured();
        let mut source_policy_generation = None;
        let mut source_stamp = None;
        // Keep media authorization and the exact cached lease aligned at handoff.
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
                {
                    let _publication = lock_media_mutation(&self.mutation, cancel, || Ok(()))?;
                    self.revalidate_analysis_access(context, &[&asset], SOURCE_COMMAND, cancel)?;
                    if context.profile.is_some() {
                        source_policy_generation =
                            Some(self.credentials.lock().map_err(|_| lock_error())?.clone());
                    }
                }
                stamp.revalidate()?;
                source_stamp = Some(stamp.clone());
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
        if cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Media delivery stopped"));
        }
        checked_segment_lease(segments.get(id), context, &segment)?;
        let program_generation = delivery
            .as_ref()
            .map(|_| self.program_project_generation.load(Ordering::Relaxed));
        Ok(BrowserSegmentDelivery {
            segment,
            program_generation,
            source_policy_generation,
            source_stamp,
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
        let _publication = if delivery.program_generation.is_some()
            || delivery.source_policy_generation.is_some()
        {
            let guard = match self.mutation.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Poisoned(_)) => return Err(lock_error()),
            };
            if delivery.program_generation.is_some_and(|authorized| {
                self.program_project_generation.load(Ordering::Relaxed) != authorized
            }) {
                return Ok(None);
            }
            if let Some(authorized) = &delivery.source_policy_generation {
                let generation = match self.credentials.try_lock() {
                    Ok(guard) => guard,
                    Err(TryLockError::WouldBlock) => return Ok(None),
                    Err(TryLockError::Poisoned(_)) => return Err(lock_error()),
                };
                if !Arc::ptr_eq(&generation, authorized) {
                    return Ok(None);
                }
                // The mutation gate still excludes policy edits. Release the
                // credential lock before the caller checks its transport grant.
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
