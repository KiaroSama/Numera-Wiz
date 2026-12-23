//! Clip original chapters against retained source ranges and compress the gaps.
use super::{Chapter, Import, import::range};
use crate::{
    DomainError, Result,
    time::{Rational, TimeRange},
};
use std::collections::BTreeMap;

pub(super) fn retime(
    chapters: &[Chapter],
    keep_ranges: &[TimeRange],
    source_duration: Option<Rational>,
) -> Result<Vec<Chapter>> {
    let duration = source_duration
        .filter(|duration| *duration > Rational::ZERO)
        .ok_or_else(|| {
            DomainError::new(
                "SOURCE_DURATION_REQUIRED",
                "Retiming chapters requires a registered source duration",
            )
        })?;
    if !(1..=64).contains(&keep_ranges.len()) {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Retain one to sixty-four source ranges",
        ));
    }

    let mut windows = Vec::with_capacity(keep_ranges.len());
    let mut previous_end = Rational::ZERO;
    let mut offset = Rational::ZERO;
    for &window in keep_ranges {
        window.validate()?;
        if window.start < previous_end || window.end > duration {
            return Err(DomainError::new(
                "INVALID_TIME",
                "Retained ranges must be ordered, disjoint and within the source duration",
            ));
        }
        windows.push((window, offset));
        offset = offset.checked_add(window.end.checked_sub(window.start)?)?;
        previous_end = window.end;
    }

    let output_base = Rational::new(1, 1_000_000_000)?;
    let nanoseconds = Rational::new(1_000_000_000, 1)?;
    let to_ticks = |timestamp: Rational| -> Result<String> {
        let ticks = timestamp.checked_mul(nanoseconds)?;
        if ticks.denominator() != 1 {
            return Err(DomainError::new(
                "INVALID_CHAPTERS",
                "Retimed chapter times must fit the Matroska nanosecond clock exactly",
            ));
        }
        Ok(ticks.numerator().to_string())
    };
    let mut result = Vec::new();
    for chapter in chapters {
        let original = range(chapter)?;
        let mut output: Option<TimeRange> = None;
        for (window, offset) in &windows {
            let start = original.start.max(window.start);
            let end = original.end.min(window.end);
            if start >= end {
                continue;
            }
            let start = offset.checked_add(start.checked_sub(window.start)?)?;
            let end = offset.checked_add(end.checked_sub(window.start)?)?;
            if let Some(output) = &mut output {
                output.end = end;
            } else {
                output = Some(TimeRange { start, end });
            }
        }
        if let Some(timing) = output {
            result.push(Chapter {
                time_base: output_base,
                start_ticks: to_ticks(timing.start)?,
                end_ticks: to_ticks(timing.end)?,
                tags: chapter.tags.clone(),
            });
        }
    }
    if result.is_empty() {
        return Err(DomainError::new(
            "NO_RETAINED_CHAPTERS",
            "The kept source ranges contain no chapter content",
        ));
    }
    let import = Import {
        chapters: result,
        global_tags: BTreeMap::new(),
    };
    import.validate(Some(offset))?;
    Ok(import.chapters)
}
