//! Native admission for the pinned configured-audio selector and sparse classifier.
mod selector;
mod sparse;
use crate::{DomainError, Result, audio_analysis::MAX_TRACKS};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConfiguredAudioMode {
    Duplicates,
    Sparse,
    DuplicatesAndSparse,
}

fn classify(sizes: Vec<i64>, durations: &[f64]) -> Result<Vec<i64>> {
    let rates = sizes
        .iter()
        .zip(durations)
        .map(|(&size, &seconds)| {
            if size < 0 || seconds <= 0.0 {
                return -1;
            }
            ((size as f64 * 8.0 / seconds / 1000.0).round_ties_even() as i64).max(1)
        })
        .collect();
    let count = sizes.len();
    let policy =
        sparse::classify_config_audio(sizes, durations.to_vec(), rates).map_err(unavailable)?;
    if policy.len() != count || durations.len() != count {
        return Err(unavailable(
            "Sparse classification omitted audio observations",
        ));
    }
    Ok(policy)
}

pub fn nonsparse_positions(sizes: Vec<i64>, durations: &[f64]) -> Result<Vec<usize>> {
    Ok(classify(sizes, durations)?
        .iter()
        .zip(durations)
        .enumerate()
        .filter_map(|(index, (&state, &duration))| (state == 0 && duration > 0.0).then_some(index))
        .collect())
}

pub fn keep_original_ordinals(count: usize, pairs: Vec<i64>) -> Result<Vec<u32>> {
    surviving_ordinals(count, "d", pairs, vec![], vec![])
}

pub fn keep_sparse_survivors(
    sizes: Vec<i64>,
    declared_durations: &[f64],
    packet_durations: &[f64],
    confirmed_pairs: Option<Vec<i64>>,
) -> Result<Vec<u32>> {
    let count = sizes.len();
    let declared = classify(sizes.clone(), declared_durations)?;
    let measured = classify(sizes, packet_durations)?;
    let mut empty = Vec::new();
    let mut near_empty = Vec::new();
    for index in 0..count {
        if declared_durations[index] > 0.0
            && packet_durations[index] > 0.0
            && declared[index] == measured[index]
        {
            match declared[index] {
                1 => empty.push(index as i64),
                2 => near_empty.push(index as i64),
                _ => {}
            }
        }
    }
    let (mode, pairs) = match confirmed_pairs {
        Some(pairs) => ("de", pairs),
        None => ("e", Vec::new()),
    };
    surviving_ordinals(count, mode, pairs, empty, near_empty)
}

fn surviving_ordinals(
    count: usize,
    mode: &str,
    pairs: Vec<i64>,
    empty: Vec<i64>,
    near_empty: Vec<i64>,
) -> Result<Vec<u32>> {
    if count > MAX_TRACKS {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Configured audio compares at most 16 original tracks",
        ));
    }
    let positions =
        selector::select_config_audio(count as i64, mode.into(), pairs, empty, near_empty)
            .map_err(unavailable)?;
    if count > 0 && positions.is_empty() {
        return Err(unavailable(
            "Configured audio selector omitted every original stream",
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
