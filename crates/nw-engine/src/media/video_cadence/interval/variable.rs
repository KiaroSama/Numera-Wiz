//! A bounded variable-rate span is admitted by its actual original intervals.
use super::*;
use std::fmt::Write;

const EXACT_FILTER_INTEGER: u64 = 1 << 48;

pub(super) fn verify(
    original: &ObservedWindow,
    staged: &ObservedWindow,
    window: SampleWindow,
    shift: Rational,
) -> Result<WindowCadence> {
    // The private NUT carrier preserves frame PTS, but may omit durations
    // for variable-rate inputs. Only the original intervals govern coverage.
    let source = original.visible(window)?;
    let first = original.frames[source.start].pts.checked_add(shift)?;
    let staged_start = staged
        .frames
        .binary_search_by_key(&first, |frame| frame.pts)
        .map_err(|_| unsupported())?;
    let staged_end = staged_start + source.len();
    if staged_end > staged.frames.len() || (staged_start == 0 && !staged.began_at_start) {
        return Err(unsupported());
    }
    let source_next = source.end < original.frames.len();
    let staged_next = staged_end < staged.frames.len();
    let bounded_tail = original.below_cap && staged.below_cap;
    if source_next != staged_next || !(source_next || bounded_tail) {
        return Err(unsupported());
    }
    let rows = &original.frames[source.start..source.end];
    let source_rows = &original.frames[source.start..source.end + usize::from(source_next)];
    let staged_rows = &staged.frames[staged_start..staged_end + usize::from(staged_next)];
    for (source, carrier) in source_rows.iter().zip(staged_rows) {
        if source.pts.checked_add(shift)? != carrier.pts {
            return Err(unsupported());
        }
    }
    let mut covered = 0;
    let mut end = rows[0].pts;
    let mut activations = Vec::with_capacity(source_rows.len() + 1);
    for frame in rows {
        if frame.duration <= Rational::ZERO || frame.pts < end {
            return Err(unsupported());
        }
        end = frame.pts.checked_add(frame.duration)?;
        let begins = activation(frame.pts, window)?;
        let first_tick = begins.clamp(0, window.frames);
        let last_tick = activation(end, window)?.clamp(0, window.frames);
        if last_tick > first_tick {
            if first_tick != covered {
                return Err(unsupported());
            }
            covered = last_tick;
        }
        activations.push(begins);
    }
    if covered != window.frames {
        return Err(unsupported());
    }
    if source_next {
        let successor = source_rows[rows.len()].pts;
        if successor < end {
            return Err(unsupported());
        }
        activations.push(activation(successor, window)?);
    }
    // setpts observes N after consuming the real trimmed rows when it
    // translates EOF. Keep that status beyond the last covered sample,
    // without introducing a frame or granting new source coverage.
    let eof = window
        .frames
        .max(*activations.last().ok_or_else(unsupported)?);
    activations.push(eof);
    Ok(WindowCadence {
        timing: WindowTiming::Variable { activations },
        staged_tick: staged_rows[0].tick,
        staged_base: staged.base,
        frames: i64::try_from(source_rows.len()).map_err(|_| unsupported())?,
    })
}

fn activation(pts: Rational, window: SampleWindow) -> Result<i64> {
    let offset = pts.checked_sub(window.first)?.checked_mul(Rational::new(
        window.step.denominator(),
        window.step.numerator(),
    )?)?;
    let active = offset.numerator().div_euclid(offset.denominator())
        + i64::from(offset.numerator().rem_euclid(offset.denominator()) != 0);
    if active.unsigned_abs() >= EXACT_FILTER_INTEGER {
        return Err(unsupported());
    }
    Ok(active)
}

pub(in crate::media) fn activation_expression(activations: &[i64]) -> Result<String> {
    if !(2..=FRAME_LIMIT + 1).contains(&activations.len()) {
        return Err(unsupported());
    }
    let mut expression = String::new();
    append(&mut expression, activations, 0).map_err(|_| unsupported())?;
    if expression.len() > nw_domain::media::MAX_PLAN_BYTES {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Mixed filtergraph exceeds the reviewed media budget",
        ));
    }
    Ok(expression)
}

fn append(expression: &mut String, activations: &[i64], first: usize) -> std::fmt::Result {
    if let [tick] = activations {
        return write!(expression, "{tick}");
    }
    let (lower, upper) = activations.split_at(activations.len() / 2);
    let middle = first + lower.len();
    write!(expression, "if(lt(N,{middle}),")?;
    append(expression, lower, first)?;
    expression.push(',');
    append(expression, upper, middle)?;
    expression.push(')');
    Ok(())
}
