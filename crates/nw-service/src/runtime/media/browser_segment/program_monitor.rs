//! Retain the renderer's authority checks only for the lifetime of a checked native display.
use super::*;
use nw_domain::preview::program_delivery::PROGRAM_MONITOR_LEASE_SECONDS;

const MAX_MONITORS: usize = 2;
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(PROGRAM_PLAYBACK_MAX_SECONDS as u64 + 65);
const DISPLAY_LEASE: Duration = Duration::from_secs(PROGRAM_MONITOR_LEASE_SECONDS);
const LOCAL_STAGING_LEASE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy)]
enum MonitorPhase {
    Delivering,
    Staging,
    Displaying { end: Instant },
}

pub(in crate::runtime) struct ProgramMonitorLease {
    context: Context,
    binding: [u8; 32],
    authority: SegmentAuthority,
    listener: CancellationToken,
    expires: Instant,
    display_limit: Duration,
    clock: Arc<dyn Fn() -> Instant + Send + Sync>,
    phase: MonitorPhase,
}

impl ProgramMonitorLease {
    fn live(&self, now: Instant) -> bool {
        now < self.expires && !self.listener.is_cancelled()
    }

    fn matches(&self, context: &Context, binding: [u8; 32], now: Instant) -> bool {
        self.live(now)
            && self.binding == binding
            && self.context.principal == context.principal
            && self.context.profile == context.profile
    }
}

pub struct BrowserProgramMonitorCapture {
    id: Uuid,
    service: Arc<Service>,
    complete: bool,
}

impl BrowserProgramMonitorCapture {
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// Allow local writes to settle after the encoder and final source recheck agree.
    pub fn delivered(&mut self) -> Result<()> {
        let mut leases = self
            .service
            .program_monitors
            .lock()
            .map_err(|_| lock_error())?;
        let lease = leases
            .get_mut(&self.id)
            .filter(|lease| {
                lease.live((lease.clock)()) && matches!(lease.phase, MonitorPhase::Delivering)
            })
            .ok_or_else(DomainError::object_not_found)?;
        lease.phase = MonitorPhase::Staging;
        lease.expires = lease.expires.min((lease.clock)() + LOCAL_STAGING_LEASE);
        self.complete = true;
        Ok(())
    }
}

impl Drop for BrowserProgramMonitorCapture {
    fn drop(&mut self) {
        if !self.complete
            && let Ok(mut leases) = self.service.program_monitors.lock()
        {
            leases.remove(&self.id);
        }
    }
}

impl BrowserProgramTransfer {
    pub fn begin_monitor(
        &mut self,
        binding: [u8; 32],
        listener: CancellationToken,
    ) -> Result<BrowserProgramMonitorCapture> {
        self.begin_monitor_with_clock(binding, listener, Instant::now)
    }

    /// Bind a monotonic clock for the entire capture and its lease. The packaged
    /// route uses the system monotonic clock; an owned fixture may control it.
    pub fn begin_monitor_with_clock(
        &mut self,
        binding: [u8; 32],
        listener: CancellationToken,
        now: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> Result<BrowserProgramMonitorCapture> {
        if self.monitored {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "A program capture can authorize only one monitor",
            ));
        }
        let SegmentAuthority::Program {
            delivery: ProgramDelivery::Playback,
            selection,
            ..
        } = &self.authority
        else {
            return Err(DomainError::object_not_found());
        };
        let length = selection.range.end.checked_sub(selection.range.start)?;
        let seconds = length.numerator() / length.denominator();
        let round_up = length.numerator() % length.denominator() != 0;
        let display_limit = Duration::from_secs(seconds as u64 + u64::from(round_up) + 30);
        let captured = now();
        let mut leases = self
            .service
            .program_monitors
            .lock()
            .map_err(|_| lock_error())?;
        leases.retain(|_, lease| lease.live((lease.clock)()));
        if leases.len() >= MAX_MONITORS {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Program monitor capacity is full",
            ));
        }
        let id = Uuid::new_v4();
        leases.insert(
            id,
            ProgramMonitorLease {
                context: self.context.clone(),
                binding,
                authority: self.authority.clone(),
                listener,
                expires: captured + CAPTURE_TIMEOUT,
                display_limit,
                clock: Arc::new(now),
                phase: MonitorPhase::Delivering,
            },
        );
        drop(leases);
        self.monitored = true;
        expire(self.service.clone(), id);
        Ok(BrowserProgramMonitorCapture {
            id,
            service: self.service.clone(),
            complete: false,
        })
    }
}

fn expire(service: Arc<Service>, id: Uuid) {
    let service = Arc::downgrade(&service);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let Some(service) = service.upgrade() else {
                break;
            };
            let Ok(mut leases) = service.program_monitors.lock() else {
                break;
            };
            if !leases
                .get(&id)
                .is_some_and(|lease| lease.live((lease.clock)()))
            {
                leases.remove(&id);
                break;
            }
        }
    });
}

impl Service {
    /// Check the command, capture/revision, original grants and retained source identities together.
    pub fn refresh_program_monitor(
        &self,
        id: Uuid,
        context: &Context,
        binding: [u8; 32],
    ) -> Result<()> {
        let authority = {
            let leases = self.program_monitors.lock().map_err(|_| lock_error())?;
            leases
                .get(&id)
                .filter(|lease| {
                    !matches!(lease.phase, MonitorPhase::Delivering)
                        && lease.matches(context, binding, (lease.clock)())
                })
                .map(|lease| lease.authority.clone())
                .ok_or_else(DomainError::object_not_found)?
        };
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        let checked = self.recheck_program_capture(context, &authority);
        let mut leases = self.program_monitors.lock().map_err(|_| lock_error())?;
        if checked.is_err() {
            leases.remove(&id);
            return checked;
        }
        let lease = leases
            .get_mut(&id)
            .ok_or_else(DomainError::object_not_found)?;
        let now = (lease.clock)();
        if !lease.matches(context, binding, now) {
            return Err(DomainError::object_not_found());
        }
        let end = match lease.phase {
            MonitorPhase::Delivering => return Err(DomainError::object_not_found()),
            MonitorPhase::Staging => now + lease.display_limit,
            MonitorPhase::Displaying { end } => end,
        };
        if end.saturating_duration_since(now) < DISPLAY_LEASE {
            leases.remove(&id);
            return Err(DomainError::object_not_found());
        }
        lease.phase = MonitorPhase::Displaying { end };
        lease.expires = now + DISPLAY_LEASE;
        Ok(())
    }

    pub fn close_program_monitor(
        &self,
        id: Uuid,
        context: &Context,
        binding: [u8; 32],
    ) -> Result<()> {
        let mut leases = self.program_monitors.lock().map_err(|_| lock_error())?;
        if !leases
            .get(&id)
            .is_some_and(|lease| lease.matches(context, binding, (lease.clock)()))
        {
            return Err(DomainError::object_not_found());
        }
        leases.remove(&id);
        Ok(())
    }
}
