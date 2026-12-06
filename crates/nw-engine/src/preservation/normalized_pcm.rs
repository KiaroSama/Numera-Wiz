//! Verify continuous PCM samples through a quantized container clock.
use super::{Rational, Result, invalid};
use nw_domain::records::MediaProbe;

#[derive(Clone, Copy)]
pub(super) struct Layout {
    rate: i64,
    frame_bytes: u64,
}

impl Layout {
    pub(super) fn for_stream(probe: &MediaProbe, index: u32) -> Result<Self> {
        let fields = probe.stream_details.get(&index).ok_or_else(clock_error)?;
        let rate = fields["sample_rate"]
            .as_str()
            .and_then(|value| value.parse().ok())
            .filter(|rate| matches!(rate, 44_100 | 48_000))
            .ok_or_else(clock_error)?;
        let channels = fields["channels"]
            .as_u64()
            .filter(|channels| matches!(channels, 1 | 2))
            .ok_or_else(clock_error)?;
        Ok(Self {
            rate,
            frame_bytes: channels * 2,
        })
    }

    fn span(self, bytes: u64) -> Result<Rational> {
        if !bytes.is_multiple_of(self.frame_bytes) {
            return Err(clock_error());
        }
        let frames = i64::try_from(bytes / self.frame_bytes).map_err(|_| clock_error())?;
        Rational::new(frames, self.rate)
    }
}

#[derive(Default)]
pub(super) struct Clock {
    origins: Option<(Rational, Rational)>,
}

impl Clock {
    pub(super) fn observe(
        &mut self,
        layout: Layout,
        tick: Rational,
        preceding_bytes: u64,
        packet_bytes: u64,
        timing: (Option<Rational>, Option<Rational>, Option<Rational>),
    ) -> Result<()> {
        let (Some(pts), Some(dts), Some(duration)) = timing else {
            return Err(clock_error());
        };
        let span = layout.span(packet_bytes)?;
        if pts != dts
            || packet_bytes == 0
            || duration <= Rational::ZERO
            || duration > span.checked_add(tick)?
            || span > duration.checked_add(tick)?
        {
            return Err(clock_error());
        }

        // Every packet narrows the same origin, allowing nearest-tick quantization.
        let measured = pts.checked_sub(layout.span(preceding_bytes)?)?;
        let half = tick.checked_mul(Rational::new(1, 2)?)?;
        let lower = measured.checked_sub(half)?;
        let upper = measured.checked_add(half)?;
        let (lower, upper) = self
            .origins
            .map_or((lower, upper), |(known_lower, known_upper)| {
                (lower.max(known_lower), upper.min(known_upper))
            });
        if lower > upper {
            return Err(clock_error());
        }
        self.origins = Some((lower, upper));
        Ok(())
    }
}

fn clock_error() -> nw_domain::DomainError {
    invalid("Normalized PCM lacks a continuous sample clock")
}

#[cfg(test)]
pub(super) fn assert_packet_clock() {
    let layout = Layout {
        rate: 48_000,
        frame_bytes: 2,
    };
    let ms = |value| Rational::new(value, 1000).unwrap();
    let mut clock = Clock::default();
    for (preceding_bytes, pts) in [(0, 0), (2048, 21), (4096, 43)] {
        clock
            .observe(
                layout,
                ms(1),
                preceding_bytes,
                2048,
                (Some(ms(pts)), Some(ms(pts)), Some(ms(21))),
            )
            .unwrap();
    }
    assert!(
        clock
            .observe(
                layout,
                ms(1),
                6144,
                2048,
                (Some(ms(74)), Some(ms(74)), Some(ms(21))),
            )
            .is_err()
    );
}
