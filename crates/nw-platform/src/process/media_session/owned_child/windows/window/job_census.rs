//! Sample all held members of the ready editor's original private qualification Job.
use super::NativeReadyFootprint;
use std::{
    os::windows::io::{AsHandle, AsRawHandle, RawHandle},
    thread,
    time::{Duration, Instant},
};
use win_custody::{Process, ProcessAccess, WaitOutcome};
use win32job::{ExtendedLimitInfo, Job, utils::get_process_memory_info};

const MEMBER_COUNT: u32 = 2;
pub(super) const MEMBER_CHANGE: &str = "job_membership_changed";
const QUERY_FAILED: &str = "job_census_unavailable";
const PROCESS_UNAVAILABLE: &str = "process_identity_or_working_set_unavailable";
const UNVERIFIED_TIMING: &str = "sample_timing_unverified";
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const SAMPLE_INTERVALS: u32 = 60;
const SCHEDULE_TOLERANCE: Duration = Duration::from_millis(250);
const SAMPLE_SKEW: Duration = Duration::from_millis(200);
pub(super) const NOT_READY: &str = "prepared_owner_or_renderer_readback_unavailable";
type Witness<T> = std::result::Result<T, &'static str>;

pub(super) struct QualificationJob(Job);

impl QualificationJob {
    pub(super) fn create() -> Result<Self, win32job::JobError> {
        let mut limits = ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        Job::create_with_limit_info(&limits).map(Self)
    }
}

impl AsRawHandle for QualificationJob {
    fn as_raw_handle(&self) -> RawHandle {
        self.0.handle() as RawHandle
    }
}

fn includes_exact_members(
    (active, total): (u32, u32),
    pids: &[usize],
    expected: [usize; MEMBER_COUNT as usize],
) -> bool {
    active == MEMBER_COUNT
        && total == MEMBER_COUNT
        && pids == expected.as_slice()
        && expected[0] != expected[1]
}

fn census(job: &Job, expected: [usize; MEMBER_COUNT as usize]) -> Witness<()> {
    let accounting = || -> Witness<(u32, u32)> {
        let counters = job
            .query_basic_and_io_accounting_info()
            .map_err(|_| QUERY_FAILED)?;
        Ok((counters.active_processes, counters.total_processes))
    };
    let before = accounting()?;
    let mut pids = job.query_process_id_list().map_err(|_| QUERY_FAILED)?;
    pids.sort_unstable();
    if includes_exact_members(before, &pids, expected) && before == accounting()? {
        Ok(())
    } else {
        Err(MEMBER_CHANGE)
    }
}

struct Member {
    pid: u32,
    born: u64,
    process: Process,
}

impl Member {
    fn open(pid: u32) -> Witness<Self> {
        let process = Process::open(pid, ProcessAccess::QueryLimitedAndSynchronize)
            .map_err(|_| PROCESS_UNAVAILABLE)?;
        let born = process.creation_time().map_err(|_| PROCESS_UNAVAILABLE)?;
        let member = Self { pid, born, process };
        member.require_live()?;
        Ok(member)
    }

    fn require_live(&self) -> Witness<()> {
        if self.born != 0
            && self.process.pid().ok() == Some(self.pid)
            && self.process.creation_time().ok() == Some(self.born)
            && self.process.wait(Some(Duration::ZERO)).ok() == Some(WaitOutcome::TimedOut)
        {
            Ok(())
        } else {
            Err(PROCESS_UNAVAILABLE)
        }
    }

    fn resident_bytes(&self) -> Witness<u64> {
        self.require_live()?;
        let handle = self.process.as_handle();
        let counters = get_process_memory_info(handle.as_raw_handle() as isize)
            .map_err(|_| PROCESS_UNAVAILABLE)?;
        if counters.working_set_size == 0 {
            return Err(PROCESS_UNAVAILABLE);
        }
        Ok(counters.working_set_size as u64)
    }
}

pub(super) fn sample_ready(
    job: &QualificationJob,
    desktop: u32,
    owner: u32,
    scope_live: impl Fn() -> bool,
) -> Witness<NativeReadyFootprint> {
    let job = &job.0;
    let mut expected = [desktop as usize, owner as usize];
    expected.sort_unstable();
    census(job, expected)?;
    let first = Member::open(desktop)?;
    let second = Member::open(owner)?;
    census(job, expected)?;

    let sampling_started = Instant::now();
    let mut first_completed = None;
    let mut samples = Vec::with_capacity(SAMPLE_INTERVALS as usize + 1);
    let mut max_skew = Duration::ZERO;
    for index in 0..=SAMPLE_INTERVALS {
        let scheduled = first_completed.unwrap_or(sampling_started) + SAMPLE_INTERVAL * index;
        if let Some(remaining) = scheduled.checked_duration_since(Instant::now()) {
            thread::sleep(remaining);
        }
        let started = Instant::now();
        if started < scheduled || started.duration_since(scheduled) > SCHEDULE_TOLERANCE {
            return Err(UNVERIFIED_TIMING);
        }
        if !scope_live() {
            return Err("ready_desktop_scope_changed");
        }
        census(job, expected)?;
        let bytes = first
            .resident_bytes()?
            .checked_add(second.resident_bytes()?)
            .ok_or(PROCESS_UNAVAILABLE)?;
        census(job, expected)?;
        first.require_live()?;
        second.require_live()?;
        if !scope_live() {
            return Err("ready_desktop_scope_changed");
        }
        let end = Instant::now();
        let skew = end
            .checked_duration_since(started)
            .ok_or(UNVERIFIED_TIMING)?;
        if skew > SAMPLE_SKEW {
            return Err(UNVERIFIED_TIMING);
        }
        max_skew = max_skew.max(skew);
        let elapsed = end
            .checked_duration_since(*first_completed.get_or_insert(end))
            .ok_or(UNVERIFIED_TIMING)?;
        samples.push((elapsed.as_millis() as u64, bytes));
    }
    let required_span_ms = (SAMPLE_INTERVAL * SAMPLE_INTERVALS).as_millis() as u64;
    if samples
        .last()
        .is_none_or(|sample| sample.0 < required_span_ms)
    {
        return Err(UNVERIFIED_TIMING);
    }
    Ok(NativeReadyFootprint {
        samples,
        sample_interval_ms: SAMPLE_INTERVAL.as_millis() as u64,
        max_sample_skew_ms: max_skew.as_millis() as u64,
    })
}

#[cfg(test)]
pub(super) fn cases() {
    let ids = [23, 46];
    assert!(includes_exact_members((2, 2), &ids, ids));
    for (counts, present) in [
        ((1, 2), vec![23]),
        ((2, 3), vec![23, 46]),
        ((2, 2), vec![23, 47]),
        ((2, 2), vec![23, 23]),
        ((3, 3), vec![23, 46, 81]),
    ] {
        assert!(!includes_exact_members(counts, &present, ids));
    }
    assert!(!includes_exact_members((2, 2), &[23, 23], [23, 23]));
    let current = Member::open(std::process::id()).unwrap();
    assert!(current.resident_bytes().unwrap() > 0);
}
