//! The pinned FFmWiz selection rule over a previously confirmed audio report.

#![forbid(unsafe_code)]

fn representative(parents: &[usize], mut track: usize) -> usize {
    while parents[track] != track {
        track = parents[track];
    }
    track
}

pub fn select_config_audio(
    track_count: i64,
    mode: String,
    confirmed_pairs: Vec<i64>,
    empty: Vec<i64>,
    near_empty: Vec<i64>,
) -> Result<Vec<i64>, String> {
    if !(0..=16).contains(&track_count)
        || confirmed_pairs.len() > 240
        || !confirmed_pairs.len().is_multiple_of(2)
        || confirmed_pairs
            .iter()
            .chain(&empty)
            .chain(&near_empty)
            .any(|position| !(0..track_count).contains(position))
    {
        return Ok(Vec::new());
    }
    let mode = mode.to_lowercase();
    let mut parents: Vec<_> = (0..track_count as usize).collect();
    if mode.contains('d') {
        for &[left, right] in confirmed_pairs.as_chunks::<2>().0 {
            let first = representative(&parents, left as usize);
            let second = representative(&parents, right as usize);
            parents[first.max(second)] = first.min(second);
        }
    }
    let remove_sparse = mode.contains('e');
    let mut selected: Vec<_> = (0..track_count)
        .filter(|position| {
            let position_index = *position as usize;
            representative(&parents, position_index) == position_index
                && !(remove_sparse && (empty.contains(position) || near_empty.contains(position)))
        })
        .collect();
    if selected.is_empty() && track_count > 0 {
        selected.push(
            (0..track_count)
                .find(|position| !empty.contains(position))
                .unwrap_or_default(),
        );
    }
    Ok(selected)
}
