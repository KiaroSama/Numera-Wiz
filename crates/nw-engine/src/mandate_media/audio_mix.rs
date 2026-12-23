//! Pure FFmpeg 9.1 filtergraph lowering helpers for Wave 2B audio mixing,
//! ducking, loudness matching, music remix, captions burn-in, and flite TTS.
use nw_domain::{DomainError, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct SendSpec {
    pub target_bus_id: String,
    pub gain_db: f64,
    pub pre_fader: bool,
}

fn err(field: &str, message: impl Into<String>) -> DomainError {
    DomainError::new("VALIDATION_ERROR", message).field(field)
}

fn check_finite_range(value: f64, min: f64, max: f64, field: &str) -> Result<f64> {
    if !value.is_finite() || value < min || value > max {
        return Err(err(
            field,
            format!("{field} must be finite within [{min}, {max}]"),
        ));
    }
    Ok(value)
}

fn validate_label(raw: &str, field: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(err(
            field,
            format!("invalid FFmpeg graph label '{trimmed}'"),
        ));
    }
    Ok(trimmed.to_owned())
}

/// Escape an option value for FFmpeg's single-quoted filter option syntax.
/// Rejects newlines and NUL/control characters to avoid graph injection.
pub fn escape_filter_value(input: &str, field: &str) -> Result<String> {
    if input.chars().any(|c| c.is_control()) {
        return Err(err(field, "control characters and newlines are forbidden"));
    }
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("'\\''"),
            ':' => out.push_str("\\:"),
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            '[' => out.push_str("\\["),
            ']' => out.push_str("\\]"),
            _ => out.push(ch),
        }
    }
    Ok(out)
}

/// Lower channel strip gain, stereo balance pan, mute, and optional bus sends.
pub fn lower_mixer_graph(gain_db: f64, pan: f64, mute: bool, sends: &[SendSpec]) -> Result<String> {
    let gain = check_finite_range(gain_db, -96.0, 24.0, "gain_db")?;
    let pan_val = check_finite_range(pan, -1.0, 1.0, "pan")?;
    let main_gain = if mute { 0.0 } else { 10_f64.powf(gain / 20.0) };
    let left_gain = ((1.0 - pan_val) * 0.5).sqrt();
    let right_gain = ((1.0 + pan_val) * 0.5).sqrt();
    let fader =
        format!("volume={main_gain:.6},pan=stereo|c0={left_gain:.4}*c0|c1={right_gain:.4}*c1");

    if sends.is_empty() {
        return Ok(format!("[in]{fader}[main_out]"));
    }

    let mut pre_sends = Vec::new();
    let mut post_sends = Vec::new();
    for send in sends {
        let target = validate_label(&send.target_bus_id, "target_bus_id")?;
        let sg = check_finite_range(send.gain_db, -96.0, 24.0, "send.gain_db")?;
        if send.pre_fader {
            pre_sends.push((target, sg));
        } else {
            post_sends.push((target, sg));
        }
    }

    let mut parts = Vec::new();
    let mut current_in = "in".to_owned();
    if !pre_sends.is_empty() {
        let branches = pre_sends.len() + 1;
        let mut labels = vec!["[pre_main]".to_owned()];
        for (idx, _) in pre_sends.iter().enumerate() {
            labels.push(format!("[pre_s{idx}]"));
        }
        parts.push(format!(
            "[{current_in}]asplit={branches}{}",
            labels.concat()
        ));
        for (idx, (bus, sg)) in pre_sends.iter().enumerate() {
            parts.push(format!("[pre_s{idx}]volume={sg:.2}dB[send_{bus}_pre]"));
        }
        current_in = "pre_main".to_owned();
    }

    if post_sends.is_empty() {
        parts.push(format!("[{current_in}]{fader}[main_out]"));
    } else {
        parts.push(format!("[{current_in}]{fader}[post_tap]"));
        let branches = post_sends.len() + 1;
        let mut labels = vec!["[main_out]".to_owned()];
        for (idx, _) in post_sends.iter().enumerate() {
            labels.push(format!("[post_s{idx}]"));
        }
        parts.push(format!("[post_tap]asplit={branches}{}", labels.concat()));
        for (idx, (bus, sg)) in post_sends.iter().enumerate() {
            parts.push(format!("[post_s{idx}]volume={sg:.2}dB[send_{bus}_post]"));
        }
    }

    let mut mix_inputs = vec!["[main_out]".to_owned()];
    for (bus, _) in &pre_sends {
        mix_inputs.push(format!("[send_{bus}_pre]"));
    }
    for (bus, _) in &post_sends {
        mix_inputs.push(format!("[send_{bus}_post]"));
    }
    parts.push(format!(
        "{}amix=inputs={}:duration=longest:normalize=0[mix_out]",
        mix_inputs.concat(),
        mix_inputs.len()
    ));
    Ok(parts.join(";"))
}

/// Lower ducking compression using FFmpeg's `sidechaincompress` filter.
pub fn lower_ducking_graph(
    threshold_db: f64,
    ratio: f64,
    attack_ms: u64,
    release_ms: u64,
) -> Result<String> {
    let thresh_db = check_finite_range(threshold_db, -60.0, 0.0, "threshold_db")?;
    let ratio_val = check_finite_range(ratio, 1.0, 20.0, "ratio")?;
    if !(1..=2000).contains(&attack_ms) {
        return Err(err("attack_ms", "attack_ms must be within [1, 2000]"));
    }
    if !(1..=9000).contains(&release_ms) {
        return Err(err("release_ms", "release_ms must be within [1, 9000]"));
    }
    let linear_threshold = 10_f64.powf(thresh_db / 20.0).clamp(0.000_976_563, 1.0);
    Ok(format!(
        "[music][trigger]sidechaincompress=threshold={linear_threshold:.6}:ratio={ratio_val:.2}:attack={attack_ms}:release={release_ms}[ducked]"
    ))
}

/// Lower EBU R128 loudness normalization via FFmpeg `loudnorm`.
pub fn lower_loudness_match(target_lufs: f64, true_peak_db: f64) -> Result<String> {
    let i = check_finite_range(target_lufs, -70.0, -5.0, "target_lufs")?;
    let tp = check_finite_range(true_peak_db, -9.0, 0.0, "true_peak_db")?;
    Ok(format!("loudnorm=I={i:.2}:TP={tp:.2}:LRA=11"))
}

/// Lower music remix segmentation using `atrim` + chained `acrossfade`.
pub fn lower_music_remix(segment_count: usize, crossfade_ms: u64) -> Result<String> {
    if segment_count == 0 || segment_count > 64 {
        return Err(err("segment_count", "segment_count must be within [1, 64]"));
    }
    if crossfade_ms > 5_000 {
        return Err(err("crossfade_ms", "crossfade_ms must be <= 5000"));
    }
    let mut parts = Vec::new();
    let split_labels: String = (0..segment_count).map(|i| format!("[r{i}]")).collect();
    if segment_count == 1 {
        parts.push("[0:a]atrim=start=0,asetpts=PTS-STARTPTS[remix_out]".to_owned());
        return Ok(parts.join(";"));
    }
    parts.push(format!("[0:a]asplit={segment_count}{split_labels}"));
    for i in 0..segment_count {
        parts.push(format!(
            "[r{i}]atrim=start={i}:duration=4,asetpts=PTS-STARTPTS[s{i}]"
        ));
    }
    let fade_s = (crossfade_ms as f64) / 1_000.0;
    let mut prev = "s0".to_owned();
    for i in 1..segment_count {
        let out_label = if i + 1 == segment_count {
            "remix_out".to_owned()
        } else {
            format!("xf{i}")
        };
        parts.push(format!(
            "[{prev}][s{i}]acrossfade=d={fade_s:.3}:c1=tri:c2=tri[{out_label}]"
        ));
        prev = out_label;
    }
    Ok(parts.join(";"))
}

/// Lower subtitle burn-in filter (`subtitles` for SRT/VTT, `ass` for ASS/SSA).
pub fn lower_caption_burn(format: &str, subtitle_path: &str) -> Result<String> {
    if subtitle_path.trim().is_empty() {
        return Err(err("subtitle_path", "subtitle_path cannot be empty"));
    }
    let escaped = escape_filter_value(subtitle_path, "subtitle_path")?;
    match format.trim().to_ascii_lowercase().as_str() {
        "srt" | "vtt" | "webvtt" => Ok(format!("subtitles='{escaped}'")),
        "ass" | "ssa" => Ok(format!("ass='{escaped}'")),
        other => Err(err(
            "format",
            format!("unsupported caption burn format '{other}'"),
        )),
    }
}

/// Lower basic English narration synthesis via FFmpeg's `flite` source filter.
pub fn lower_narration_synthesis(text: &str, voice: &str) -> Result<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(err("text", "narration text cannot be empty"));
    }
    if trimmed.chars().count() > 2_000 {
        return Err(err("text", "narration text exceeds 2000 character bound"));
    }
    let voice_clean = validate_label(voice, "voice")?;
    let escaped = escape_filter_value(trimmed, "text")?;
    Ok(format!("flite=text='{escaped}':voice={voice_clean}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_clean_graph(graph: &str) {
        assert!(!graph.contains('\n'), "graph must be newline-free: {graph}");
        assert!(!graph.contains('\r'), "graph must be CR-free: {graph}");
        let mut in_single = false;
        let bytes = graph.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'\'' {
                in_single = !in_single;
            }
            i += 1;
        }
        assert!(!in_single, "unbalanced single quotes in graph: {graph}");
    }

    #[test]
    fn mixer_graph_with_pre_and_post_sends() {
        let simple = lower_mixer_graph(0.0, 0.0, false, &[]).unwrap();
        assert!(simple.contains("volume=1.000000"));
        assert!(simple.contains("pan=stereo"));
        assert_clean_graph(&simple);

        let muted = lower_mixer_graph(6.0, -0.5, true, &[]).unwrap();
        assert!(muted.contains("volume=0.000000"));
        assert_clean_graph(&muted);

        let routed = lower_mixer_graph(
            -3.0,
            0.25,
            false,
            &[
                SendSpec {
                    target_bus_id: "reverb_bus".into(),
                    gain_db: -12.0,
                    pre_fader: true,
                },
                SendSpec {
                    target_bus_id: "delay_bus".into(),
                    gain_db: -6.0,
                    pre_fader: false,
                },
            ],
        )
        .unwrap();
        assert!(routed.contains("asplit="));
        assert!(routed.contains("amix=inputs=3"));
        assert_clean_graph(&routed);
    }

    #[test]
    fn ducking_loudness_and_remix_graphs_are_valid() {
        let duck = lower_ducking_graph(-20.0, 4.0, 50, 400).unwrap();
        assert!(
            duck.contains("sidechaincompress=threshold=0.100000:ratio=4.00:attack=50:release=400")
        );
        assert_clean_graph(&duck);
        assert!(lower_ducking_graph(-20.0, 0.5, 50, 400).is_err());

        let loud = lower_loudness_match(-16.0, -1.0).unwrap();
        assert_eq!(loud, "loudnorm=I=-16.00:TP=-1.00:LRA=11");
        assert!(lower_loudness_match(-2.0, -1.0).is_err());

        let remix1 = lower_music_remix(1, 250).unwrap();
        assert!(remix1.contains("atrim="));
        let remix3 = lower_music_remix(3, 250).unwrap();
        assert!(remix3.contains("acrossfade=d=0.250"));
        assert_clean_graph(&remix3);
        assert!(lower_music_remix(0, 250).is_err());
    }

    #[test]
    fn caption_and_narration_escape_safely_and_reject_newlines() {
        let burn = lower_caption_burn("srt", r"C:\caps\persian:test[1].srt").unwrap();
        assert!(burn.starts_with("subtitles='"));
        assert!(burn.contains("\\:"));
        assert_clean_graph(&burn);

        let narr = lower_narration_synthesis("It's Numera: ready, [ok]!", "kal").unwrap();
        assert!(narr.starts_with("flite=text='"));
        assert!(narr.contains(":voice=kal"));
        assert_clean_graph(&narr);

        assert!(lower_narration_synthesis("line1\nline2", "kal").is_err());
        assert!(lower_narration_synthesis("hello", "bad;voice").is_err());
    }
}
