//! Bounded observation of actual original and staged picture intervals.
mod variable;
use super::*;
use serde::Deserialize;
use std::{io::Seek, ops::Range};
pub(in crate::media) use variable::activation_expression;

const PACKET_LIMIT: usize = 2048;
const FRAME_LIMIT: usize = PACKET_LIMIT * 2;
const PROBE_BYTES: u64 = 1024 * 1024;
const ENTRIES: &str = "packet=stream_index:frame=stream_index,pts,duration:stream=index,time_base";
const STAGE_ENTRIES: &str =
    "packet=stream_index:frame=stream_index,pts,duration,key_frame:stream=index,time_base";

#[derive(Clone, Copy)]
pub(in crate::media) struct SampleWindow {
    pub(in crate::media) first: Rational,
    pub(in crate::media) last: Rational,
    pub(in crate::media) step: Rational,
    pub(in crate::media) frames: i64,
}

pub(in crate::media) struct ObservedStageWindow {
    pub(in crate::media) seek: String,
    pub(in crate::media) start_tick: i64,
    pub(in crate::media) end_tick: i64,
    pub(in crate::media) frames: usize,
}

pub(in crate::media) enum WindowTiming {
    Constant { first: Rational, period: Rational },
    Variable { activations: Vec<i64> },
}

pub(in crate::media) struct WindowCadence {
    pub(in crate::media) timing: WindowTiming,
    pub(in crate::media) staged_tick: i64,
    pub(in crate::media) staged_base: Rational,
    pub(in crate::media) frames: i64,
}

#[derive(Deserialize)]
struct ProbeRows {
    packets_and_frames: Vec<ProbeRow>,
    streams: [ProbeStream; 1],
}

#[derive(Deserialize)]
struct ProbeStream {
    index: u32,
    time_base: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ProbeRow {
    Packet {
        stream_index: u32,
    },
    Frame {
        stream_index: u32,
        pts: i64,
        duration: Option<i64>,
        key_frame: Option<u8>,
    },
}

struct Frame {
    tick: i64,
    pts: Rational,
    duration: Rational,
    key_frame: bool,
}

struct ObservedWindow {
    frames: Vec<Frame>,
    base: Rational,
    began_at_start: bool,
    below_cap: bool,
}

impl ObservedWindow {
    fn read(output: &[u8], index: u32, began_at_start: bool) -> Result<Self> {
        let ProbeRows {
            packets_and_frames,
            streams: [stream],
        } = serde_json::from_slice(output).map_err(|_| malformed())?;
        let (num, den) = stream.time_base.split_once('/').ok_or_else(malformed)?;
        let base = Rational::new(
            num.parse().map_err(|_| malformed())?,
            den.parse().map_err(|_| malformed())?,
        )?;
        if stream.index != index || base <= Rational::ZERO {
            return Err(malformed());
        }
        let mut frames: Vec<Frame> = Vec::new();
        let mut packets = 0;
        for row in packets_and_frames {
            match row {
                ProbeRow::Packet { stream_index } if stream_index == index => packets += 1,
                ProbeRow::Frame {
                    stream_index,
                    pts,
                    duration,
                    key_frame,
                } if stream_index == index => {
                    let tick = pts;
                    let pts = base.checked_mul(Rational::new(pts, 1)?)?;
                    let duration = base.checked_mul(Rational::new(duration.unwrap_or(0), 1)?)?;
                    if frames.len() == FRAME_LIMIT
                        || frames.last().is_some_and(|previous| previous.pts >= pts)
                    {
                        return Err(unsupported());
                    }
                    frames.push(Frame {
                        tick,
                        pts,
                        duration,
                        key_frame: key_frame == Some(1),
                    });
                }
                _ => return Err(malformed()),
            }
        }
        if !(1..=PACKET_LIMIT).contains(&packets) {
            return Err(unsupported());
        }
        Ok(Self {
            frames,
            base,
            began_at_start,
            below_cap: packets < PACKET_LIMIT,
        })
    }

    fn covering(&self, sample: Rational) -> Result<usize> {
        let index = self.frames.partition_point(|frame| frame.pts <= sample);
        let index = index.checked_sub(1).ok_or_else(unsupported)?;
        let frame = &self.frames[index];
        if frame.duration <= Rational::ZERO {
            return Err(unsupported());
        }
        let end = frame.pts.checked_add(frame.duration)?;
        if end <= sample {
            return Err(if index + 1 < self.frames.len() {
                DomainError::new("UNSUPPORTED_SOURCE_CLOCK", DECODED_GAP)
            } else if self.began_at_start && self.below_cap && end == sample {
                DomainError::new("UNSUPPORTED_SOURCE_CLOCK", DECODED_END)
            } else {
                unsupported()
            });
        }
        Ok(index)
    }

    fn visible(&self, window: SampleWindow) -> Result<Range<usize>> {
        let first = self.covering(window.first)?;
        let last = self.covering(window.last)?;
        if first > last {
            return Err(unsupported());
        }
        if let Some(left) = first.checked_sub(1) {
            let prior = &self.frames[left];
            if prior.duration <= Rational::ZERO
                || prior.pts.checked_add(prior.duration)? > self.frames[first].pts
            {
                return Err(unsupported());
            }
        } else if !self.began_at_start {
            return Err(unsupported());
        }
        Ok(first..last + 1)
    }
}

fn verify_constant(
    original: &ObservedWindow,
    staged: &ObservedWindow,
    source_window: SampleWindow,
    shift: Rational,
) -> Result<WindowCadence> {
    let source = original.visible(source_window)?;
    let carrier = staged.visible(source_window.shift(shift)?)?;
    let source_next = source.end < original.frames.len();
    let carrier_next = carrier.end < staged.frames.len();
    let bounded_tail = original.below_cap && staged.below_cap;
    if source.len() != carrier.len()
        || source_next != carrier_next
        || !(source_next || bounded_tail)
    {
        return Err(unsupported());
    }
    let source_end = source.end + usize::from(source_next);
    let carrier_end = carrier.end + usize::from(carrier_next);
    let source = &original.frames[source.start..source_end];
    let carrier = &staged.frames[carrier.start..carrier_end];
    let first = source[0].pts;
    let period = source[0].duration;
    let mut next = first;
    for (source, staged) in source.iter().zip(carrier) {
        if source.pts != next
            || source.duration != period
            || staged.duration != period
            || staged.pts != next.checked_add(shift)?
        {
            return Err(unsupported());
        }
        next = next.checked_add(period)?;
    }
    // Reaching a quiet demux boundary can close only the last positive
    // measured interval. It does not extend that interval or certify media integrity.
    Ok(WindowCadence {
        timing: WindowTiming::Constant { first, period },
        staged_tick: carrier[0].tick,
        staged_base: staged.base,
        frames: i64::try_from(source.len()).map_err(|_| unsupported())?,
    })
}

impl SampleWindow {
    fn shift(self, offset: Rational) -> Result<Self> {
        Ok(Self {
            first: self.first.checked_add(offset)?,
            last: self.last.checked_add(offset)?,
            ..self
        })
    }
}

fn seek_before(first: Rational) -> Result<Option<String>> {
    let start = first.checked_sub(Rational::new(1, 1)?)?;
    if start <= Rational::ZERO {
        return Ok(None);
    }
    // Seek is only a work hint. The actual rows establish coverage.
    let micros = i128::from(start.numerator()) * 1_000_000 / i128::from(start.denominator());
    let micros = i64::try_from(micros).map_err(|_| unsupported())?;
    Ok(Some(format!("{micros}us")))
}

impl Engine {
    pub(in crate::media) async fn observe_stage_video_window(
        &self,
        original: (&SourceStamp, &str, u32, Rational),
        window: SampleWindow,
        deadline: Duration,
        cancel: &CancellationToken,
    ) -> Result<ObservedStageWindow> {
        let (source, format, index, expected_base) = original;
        let seek = seek_before(window.first)?.ok_or_else(unsupported)?;
        let observed = self
            .read_video_interval(
                (source, format, index),
                window.first,
                deadline,
                cancel,
                true,
            )
            .await?;
        if observed.base != expected_base {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Observed frame clock differs from the registered stream",
            ));
        }
        let covered = observed.visible(window)?;
        let predecessor = covered.start.checked_sub(1).ok_or_else(unsupported)?;
        if predecessor == 0 || !observed.frames[0].key_frame {
            return Err(unsupported());
        }
        // The short carrier is anchored on an actual predecessor and successor.
        let rows = observed
            .frames
            .get(predecessor..=covered.end)
            .ok_or_else(unsupported)?;
        let first = &rows[0];
        let period = first.duration;
        let mut next = first.pts;
        for row in rows {
            if row.pts != next || row.duration != period || period <= Rational::ZERO {
                return Err(unsupported());
            }
            next = next.checked_add(period)?;
        }
        let end = next.checked_mul(Rational::new(
            observed.base.denominator(),
            observed.base.numerator(),
        )?)?;
        if end.denominator() != 1 || rows.len() > 256 {
            return Err(unsupported());
        }
        Ok(ObservedStageWindow {
            seek,
            start_tick: first.tick,
            end_tick: end.numerator(),
            frames: rows.len(),
        })
    }

    pub(in crate::media) async fn measure_video_window(
        &self,
        original: (&SourceStamp, &str, u32, Rational),
        stage: (&SourceStamp, u32, i64),
        window: SampleWindow,
        deadline: Duration,
        cancel: &CancellationToken,
    ) -> Result<WindowCadence> {
        let started = Instant::now();
        let (source, format, index, expected_base) = original;
        let (carrier, ordinal, offset) = stage;
        let shift = Rational::new(offset, 1)?;
        let original = self
            .read_video_interval(
                (source, format, index),
                window.first,
                left(started, deadline)?,
                cancel,
                false,
            )
            .await?;
        if original.base != expected_base {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Observed frame clock differs from the registered stream",
            ));
        }
        let staged = self
            .read_video_interval(
                (carrier, "nut", ordinal),
                window.first.checked_add(shift)?,
                left(started, deadline)?,
                cancel,
                false,
            )
            .await?;
        match verify_constant(&original, &staged, window, shift) {
            Err(error) if error.code == "UNSUPPORTED_SOURCE_CLOCK" => {
                variable::verify(&original, &staged, window, shift)
            }
            result => result,
        }
    }

    async fn read_video_interval(
        &self,
        (source, format, index): (&SourceStamp, &str, u32),
        first: Rational,
        deadline: Duration,
        cancel: &CancellationToken,
        stage_admission: bool,
    ) -> Result<ObservedWindow> {
        let started = Instant::now();
        let seek = seek_before(first)?;
        let interval = format!("{}%+#{PACKET_LIMIT}", seek.as_deref().unwrap_or_default());
        let mut args = [
            "-v",
            "error",
            "-max_alloc",
            "67108864",
            "-threads",
            "1",
            "-err_detect",
            "crccheck+explode",
            "-select_streams",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend([
            index.to_string(),
            "-read_intervals".into(),
            interval,
            "-show_packets".into(),
            "-show_frames".into(),
            "-show_streams".into(),
            "-show_entries".into(),
            if stage_admission {
                STAGE_ENTRIES
            } else {
                ENTRIES
            }
            .into(),
            "-of".into(),
            "json".into(),
        ]);
        args.extend(admission::options(format));
        args.extend(["-i", "fd:"].map(str::to_owned));
        let mut file = source.try_clone_file()?;
        file.rewind().map_err(nw_platform::files::io_error)?;
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let consumer = bytes.clone();
        identities(self, cancel.clone()).await?;
        source.revalidate()?;
        let (ticket, remaining) = self
            .process_budget
            .acquire_with_time(cancel, || left(started, deadline))
            .await?;
        let output = process::stream_verified_readonly(
            Path::new(&self.ffprobe.path),
            &args,
            remaining,
            file,
            process::StreamLimits {
                stdout_bytes: PROBE_BYTES,
                stderr_bytes: 4096,
            },
            Box::new(move |chunk| {
                consumer
                    .lock()
                    .map_err(|_| malformed())?
                    .extend_from_slice(chunk);
                Ok(())
            }),
            cancel.clone(),
        )
        .await;
        if ticket.finish(output)?.diagnostic_bytes != 0 {
            return Err(if stage_admission {
                DomainError::new(
                    "INVALID_PROBE",
                    "Registered picture emitted decoder diagnostics during stage admission",
                )
            } else {
                unsupported()
            });
        }
        identities(self, cancel.clone()).await?;
        source.revalidate()?;
        left(started, deadline)?;
        let captured = Arc::try_unwrap(bytes)
            .map_err(|_| malformed())?
            .into_inner()
            .map_err(|_| malformed())?;
        match ObservedWindow::read(&captured, index, seek.is_none()) {
            // A quiet inconclusive row shape is optional for short staging.
            Err(error) if stage_admission && error.code == "INVALID_PROBE" => Err(unsupported()),
            result => result,
        }
    }
}
