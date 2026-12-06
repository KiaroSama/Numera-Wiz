//! Bounded observations of the exact held picture clock.
mod interval;
use super::identities;
use crate::{Engine, admission, blocking};
pub(super) use interval::{SampleWindow, WindowCadence, WindowTiming, activation_expression};
use nw_domain::{DomainError, Result, mux::StreamKind, records::Asset, time::Rational};
use nw_platform::{files::SourceStamp, process};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const ENTRIES: &str = "frame=stream_index,pts,duration:frame_tags=:frame_side_data_list=:frame_side_data=:frame_side_data_components=:frame_side_data_component=:frame_side_data_pieces=:frame_side_data_piece=:stream=index,time_base:stream_disposition=:stream_tags=:stream_side_data_list=:stream_side_data=";
const MAX_FRAME_ROWS: i64 = nw_domain::preview::MAX_FRAME as i64 + 1;
const DECODED_GAP: &str = "Requested sample lies in a decoded picture gap";
const DECODED_END: &str = "Requested sample lies at the exclusive end of the decoded pictures";

pub(super) fn is_uncovered_sample(error: &DomainError) -> bool {
    error.code == "UNSUPPORTED_SOURCE_CLOCK"
        && matches!(error.message.as_str(), DECODED_GAP | DECODED_END)
}

#[derive(Clone, Copy)]
pub(super) struct VideoCadence {
    pub(super) first: Rational,
    pub(super) period: Rational,
    pub(super) frames: i64,
}

impl VideoCadence {
    pub(super) fn covering(self, time: Rational) -> Result<(i64, Rational)> {
        let elapsed = time.checked_sub(self.first)?;
        let offset = elapsed.checked_mul(Rational::new(
            self.period.denominator(),
            self.period.numerator(),
        )?)?;
        let index = offset.numerator().div_euclid(offset.denominator());
        if !(0..self.frames).contains(&index) {
            return Err(unsupported());
        }
        let pts = self
            .first
            .checked_add(self.period.checked_mul(Rational::new(index, 1)?)?)?;
        Ok((index, pts))
    }

    pub(super) fn verify_carrier(self, carrier: MeasuredClock, shift: i64) -> Result<()> {
        let first = self.first.checked_add(Rational::new(shift, 1)?)?;
        if carrier.first != first
            || carrier.frames != self.frames
            || (self.frames > 1 && carrier.period != Some(self.period))
        {
            return Err(DomainError::new(
                "UNSUPPORTED_SOURCE_CLOCK",
                "Normalized picture does not preserve the measured original presentation clock",
            ));
        }
        Ok(())
    }
}

pub(super) struct MeasuredClock {
    first: Rational,
    period: Option<Rational>,
    duration: Option<Rational>,
    frames: i64,
    time_base: Rational,
}

#[derive(Default)]
struct ClockRows {
    row: Vec<u8>,
    first: Option<i64>,
    previous: Option<i64>,
    period: Option<i64>,
    duration: Option<i64>,
    frames: i64,
    time_base: Option<Rational>,
    variable_period: bool,
    unknown_duration: bool,
}

fn malformed() -> DomainError {
    DomainError::new("INVALID_PROBE", "Invalid held picture clock records")
}

fn unsupported() -> DomainError {
    DomainError::new(
        "UNSUPPORTED_SOURCE_CLOCK",
        "Picture sampling requires a complete constant decoded source cadence with exact frame coverage",
    )
}

fn exceeded() -> DomainError {
    DomainError::new(
        "PROCESS_TIMEOUT",
        "Picture clock observation exceeded its deadline",
    )
}

impl ClockRows {
    fn feed(&mut self, bytes: &[u8], index: u32) -> Result<()> {
        let mut row = std::mem::take(&mut self.row);
        for &byte in bytes {
            if byte == b'\n' {
                self.accept(&row, index)?;
                row.clear();
            } else if row.len() < 256 {
                row.push(byte);
            } else {
                return Err(malformed());
            }
        }
        self.row = row;
        Ok(())
    }

    fn accept(&mut self, row: &[u8], index: u32) -> Result<()> {
        let row = std::str::from_utf8(row).map_err(|_| malformed())?;
        let mut columns = row.trim_end_matches(['\r', '|']).split('|');
        let kind = columns.next().ok_or_else(malformed)?;
        let mut row_index = None;
        let mut pts = None;
        let mut duration = None;
        let mut base = None;
        for column in columns {
            let (key, value) = column.split_once('=').ok_or_else(malformed)?;
            match key {
                "index" | "stream_index" if row_index.is_none() => {
                    row_index = Some(value.parse::<u32>().map_err(|_| malformed())?);
                }
                "pts" if pts.is_none() => pts = value.parse::<i64>().ok(),
                "duration" if duration.is_none() => duration = value.parse::<i64>().ok(),
                "time_base" if base.is_none() => {
                    let (num, den) = value.split_once('/').ok_or_else(malformed)?;
                    base = Some(Rational::new(
                        num.parse().map_err(|_| malformed())?,
                        den.parse().map_err(|_| malformed())?,
                    )?);
                }
                _ => return Err(malformed()),
            }
        }
        if row_index != Some(index) {
            return Err(malformed());
        }
        if kind == "stream" && self.time_base.is_none() {
            self.time_base = base.filter(|base| *base > Rational::ZERO);
            return self.time_base.map(|_| ()).ok_or_else(malformed);
        }
        if kind != "frame" || base.is_some() || self.frames >= MAX_FRAME_ROWS {
            return Err(malformed());
        }
        let pts = pts.ok_or_else(unsupported)?;
        if let Some(previous) = self.previous {
            let delta = pts.checked_sub(previous).filter(|delta| *delta > 0);
            self.variable_period |=
                delta.is_none() || self.period.is_some_and(|expected| delta != Some(expected));
            self.period = self.period.or(delta);
        }
        self.first = self.first.or(Some(pts));
        self.previous = Some(pts);
        self.frames += 1;
        let duration = duration.filter(|duration| *duration > 0);
        self.unknown_duration |= duration.is_none()
            || self
                .duration
                .is_some_and(|expected| duration != Some(expected));
        self.duration = self.duration.or(duration);
        Ok(())
    }

    fn finish(self) -> Result<MeasuredClock> {
        if !self.row.is_empty() {
            return Err(malformed());
        }
        let time_base = self.time_base.ok_or_else(malformed)?;
        let first = self.first.ok_or_else(unsupported)?;
        let duration = (!self.unknown_duration).then_some(self.duration).flatten();
        let period = (!self.variable_period).then_some(self.period).flatten();
        let to_time = |ticks| time_base.checked_mul(Rational::new(ticks, 1)?);
        Ok(MeasuredClock {
            first: to_time(first)?,
            period: period.map(to_time).transpose()?,
            duration: duration.map(to_time).transpose()?,
            frames: self.frames,
            time_base,
        })
    }
}

impl Engine {
    pub(super) async fn original_video_cadence(
        &self,
        asset: &Asset,
        stamp: SourceStamp,
        index: u32,
        time_base: Rational,
        deadline: Duration,
        cancel: &CancellationToken,
    ) -> Result<(VideoCadence, SourceStamp)> {
        let started = Instant::now();
        let admission::RegisteredInput {
            input,
            source,
            expected,
            length,
        } = admission::registered_stream(asset, stamp, index, StreamKind::Video, cancel.clone())
            .await?;
        let measured = self
            .measure_video_clock(input, &source, index, left(started, deadline)?, cancel)
            .await?;
        if measured.time_base != time_base {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Observed frame clock differs from the registered stream",
            ));
        }
        let period = measured.duration.ok_or_else(unsupported)?;
        if measured.frames > 1 && measured.period != Some(period) {
            return Err(unsupported());
        }
        let cancel = cancel.clone();
        let source = blocking(move || {
            if source.identity_with_limit(&cancel, length)? != expected {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered picture changed during the clock observation",
                ));
            }
            Ok(source)
        })
        .await?;
        left(started, deadline)?;
        Ok((
            VideoCadence {
                first: measured.first,
                period,
                frames: measured.frames,
            },
            source,
        ))
    }

    pub(super) async fn measure_video_clock(
        &self,
        input: admission::Input,
        source: &SourceStamp,
        index: u32,
        deadline: Duration,
        cancel: &CancellationToken,
    ) -> Result<MeasuredClock> {
        let started = Instant::now();
        let mut args = [
            "-v",
            "error",
            "-max_alloc",
            "67108864",
            "-threads",
            "1",
            "-select_streams",
        ]
        .map(str::to_owned)
        .to_vec();
        args.push(index.to_string());
        args.extend(
            [
                "-show_frames",
                "-show_streams",
                "-show_entries",
                ENTRIES,
                "-of",
                "compact=p=1:nk=0",
            ]
            .map(str::to_owned),
        );
        args.extend(input.options());
        args.extend(["-i", "fd:"].map(str::to_owned));
        identities(self, cancel.clone()).await?;
        source.revalidate()?;
        let ticket = tokio::time::timeout(
            left(started, deadline)?,
            self.process_budget.acquire(cancel),
        )
        .await
        .map_err(|_| exceeded())??;
        let time = match left(started, deadline) {
            Ok(time) => time,
            Err(error) => return ticket.finish(Err(error)),
        };
        let rows = Arc::new(Mutex::new(ClockRows::default()));
        let consumer = rows.clone();
        let output = process::stream_verified_readonly(
            Path::new(&self.ffprobe.path),
            &args,
            time,
            input.file,
            process::StreamLimits {
                stdout_bytes: 32 * 1024 * 1024,
                stderr_bytes: 4096,
            },
            Box::new(move |bytes| consumer.lock().map_err(|_| malformed())?.feed(bytes, index)),
            cancel.clone(),
        )
        .await;
        if ticket.finish(output)?.diagnostic_bytes != 0 {
            return Err(malformed());
        }
        identities(self, cancel.clone()).await?;
        source.revalidate()?;
        left(started, deadline)?;
        Arc::try_unwrap(rows)
            .map_err(|_| malformed())?
            .into_inner()
            .map_err(|_| malformed())?
            .finish()
    }
}

fn left(started: Instant, deadline: Duration) -> Result<Duration> {
    deadline
        .checked_sub(started.elapsed())
        .filter(|left| !left.is_zero())
        .ok_or_else(exceeded)
}
