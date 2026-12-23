//! Exact timestamp translation for the private NUT carrier.
use super::{BoundSource, DomainError, Rational, Result};

const MAX_SHIFT_SECONDS: i64 = 86_400;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct StageClock(i64);

impl StageClock {
    pub(super) fn choose<'a>(
        streams: impl Iterator<Item = &'a BoundSource> + Clone,
    ) -> Result<Self> {
        let first = streams
            .clone()
            .map(|stream| stream.stream_start)
            .min()
            .unwrap_or(Rational::ZERO);
        if first >= Rational::ZERO {
            return Ok(Self(0));
        }

        // A whole second is exact for FFmpeg's duration parser and on every
        // PCM sample grid. It must also be a multiple of each reduced base
        // numerator so the same translation is exact on the original PTS.
        let quantum = streams
            .clone()
            .try_fold(1_i64, |common, stream| {
                let numerator = stream.time_base.numerator();
                if numerator <= 0 {
                    return None;
                }
                (common / gcd(common, numerator))
                    .checked_mul(numerator)
                    .filter(|step| *step <= MAX_SHIFT_SECONDS)
            })
            .ok_or_else(unsupported)?;
        let period = i128::from(first.denominator()) * i128::from(quantum);
        let deficit = -i128::from(first.numerator());
        let seconds = ((deficit + period - 1) / period) * i128::from(quantum);
        let seconds = i64::try_from(seconds)
            .ok()
            .filter(|seconds| *seconds <= MAX_SHIFT_SECONDS)
            .ok_or_else(unsupported)?;
        let offset = Self(seconds);
        for stream in streams {
            let start =
                stream.original_tick(stream.stream_start.checked_sub(stream.asset_origin)?)?;
            offset.translate_tick(stream, start)?;
        }
        Ok(offset)
    }

    pub(super) fn offset_seconds(self) -> Option<i64> {
        (self.0 != 0).then_some(self.0)
    }

    pub(super) fn picture_tick(self, stream: &BoundSource, relative: Rational) -> Result<i64> {
        self.translate_tick(stream, stream.original_tick(relative)?)
    }

    fn translate_tick(self, stream: &BoundSource, original: i64) -> Result<i64> {
        if self.0 == 0 {
            return Ok(original);
        }
        let numerator = stream.time_base.numerator();
        (self.0 / numerator)
            .checked_mul(stream.time_base.denominator())
            .and_then(|offset| original.checked_add(offset))
            .filter(|shifted| *shifted >= 0)
            .ok_or_else(unsupported)
    }
}

fn gcd(mut first: i64, mut second: i64) -> i64 {
    while second != 0 {
        (first, second) = (second, first % second);
    }
    first
}

fn unsupported() -> DomainError {
    DomainError::new(
        "UNSUPPORTED_SOURCE_CLOCK",
        "Selected source streams require an exact NUT timestamp shift within 24 hours",
    )
}
