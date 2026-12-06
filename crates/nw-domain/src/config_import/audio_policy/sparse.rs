//! FFmWiz's sparse audio policy over admitted packet and clock observations.

#![forbid(unsafe_code)]

const EMPTY_MAX_BYTES: i64 = 4096;
const PEER_THRESHOLD_BYTES: i64 = 1024 * 1024;
const PEER_RATIO: f64 = 0.03;
const NEAR_EMPTY_MAX_KBPS: i64 = 12;
const LONG_TRACK_BYTES: i64 = 64 * 1024;
const LONG_TRACK_SECONDS: f64 = 10.0;

pub fn classify_config_audio(
    packet_bytes: Vec<i64>,
    durations: Vec<f64>,
    kbps: Vec<i64>,
) -> Result<Vec<i64>, String> {
    if packet_bytes.len() > 16
        || packet_bytes.len() != durations.len()
        || kbps.len() != durations.len()
        || packet_bytes.iter().chain(&kbps).any(|&value| value < -1)
        || durations
            .iter()
            .any(|&value| !value.is_finite() || (value < 0.0 && value != -1.0))
    {
        return Ok(Vec::new());
    }

    let peer_bytes = packet_bytes.iter().copied().max().unwrap_or(-1);
    let peers_are_large = peer_bytes > PEER_THRESHOLD_BYTES;
    let relative_cutoff =
        ((peer_bytes as f64 * PEER_RATIO).round_ties_even() as i64).max(EMPTY_MAX_BYTES);
    Ok(packet_bytes
        .into_iter()
        .zip(durations)
        .zip(kbps)
        .map(|((size, duration), rate)| {
            if (0..=EMPTY_MAX_BYTES).contains(&size) {
                return 1;
            }
            let long_track = duration == -1.0 || duration >= LONG_TRACK_SECONDS;
            let small_relative_to_peers = peers_are_large && (0..=relative_cutoff).contains(&size);
            let low_bitrate = (0..=NEAR_EMPTY_MAX_KBPS).contains(&rate) && long_track;
            let tiny_long_track = (0..=LONG_TRACK_BYTES).contains(&size) && long_track;
            if small_relative_to_peers || low_bitrate || tiny_long_track {
                2
            } else {
                0
            }
        })
        .collect())
}
