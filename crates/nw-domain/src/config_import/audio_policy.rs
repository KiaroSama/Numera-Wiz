//! Native admission for the pinned configured-audio selector and sparse classifier.
mod selector;
mod sparse;
use crate::{DomainError, Result, audio_analysis::MAX_TRACKS};

pub fn nonsparse_positions(sizes: Vec<i64>, durations: Vec<f64>) -> Result<Vec<usize>> {
    let rates = sizes
        .iter()
        .zip(&durations)
        .map(|(&size, &seconds)| {
            if size < 0 || seconds <= 0.0 {
                return -1;
            }
            ((size as f64 * 8.0 / seconds / 1000.0).round_ties_even() as i64).max(1)
        })
        .collect();
    let count = sizes.len();
    let policy =
        sparse::classify_config_audio(sizes, durations.clone(), rates).map_err(unavailable)?;
    if policy.len() != count || durations.len() != count {
        return Err(unavailable(
            "Sparse classification omitted audio observations",
        ));
    }
    Ok(policy
        .iter()
        .zip(durations)
        .enumerate()
        .filter_map(|(index, (&state, duration))| (state == 0 && duration > 0.0).then_some(index))
        .collect())
}

pub fn keep_original_ordinals(count: usize, pairs: Vec<i64>) -> Result<Vec<u32>> {
    if count > MAX_TRACKS {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Configured audio compares at most 16 original tracks",
        ));
    }
    let positions = selector::select_config_audio(count as i64, "d".into(), pairs, vec![], vec![])
        .map_err(unavailable)?;
    if count > 0 && positions.is_empty() {
        return Err(unavailable(
            "Configured duplicate selector omitted every audio stream",
        ));
    }
    positions
        .into_iter()
        .map(|position| {
            u32::try_from(position).map_err(|_| unavailable("Invalid original audio ordinal"))
        })
        .collect()
}

fn unavailable(message: impl Into<String>) -> DomainError {
    DomainError::new("MEASUREMENT_UNAVAILABLE", message)
}
