//! Handlers for all 15 `captions.*` commands plus Unicode-safe SRT/WebVTT
//! export/import helpers with explicit style-loss reporting.
use super::{
    AudioCaptionsState, CaptionCue, CaptionStyle, CaptionTrack, not_found, opt_i64, opt_str,
    opt_str_list, opt_u64, req_str, validation_err,
};
use crate::Result;
use serde_json::{Value, json};

pub(super) fn handle(state: &mut AudioCaptionsState, id: &str, p: &Value) -> Option<Result<Value>> {
    match id {
        "captions.add" => Some(cue_add(state, p)),
        "captions.export" => Some(captions_export(state, p)),
        "captions.from_transcript" => Some(from_transcript(state, p)),
        "captions.import" => Some(captions_import(state, p)),
        "captions.import_from_asset" => Some(import_from_asset(state, p)),
        "captions.list" => Some(captions_list(state, p)),
        "captions.merge" => Some(cues_merge(state, p)),
        "captions.move" => Some(cues_move(state, p)),
        "captions.remove" => Some(cues_remove(state, p)),
        "captions.split" => Some(cue_split(state, p)),
        "captions.styles.update" => Some(styles_update(state, p)),
        "captions.tracks.add" => Some(tracks_add(state, p)),
        "captions.tracks.remove" => Some(tracks_remove(state, p)),
        "captions.tracks.update" => Some(tracks_update(state, p)),
        "captions.update" => Some(cue_update(state, p)),
        _ => None,
    }
}

fn ensure_track(state: &mut AudioCaptionsState, track_id: &str) -> CaptionTrack {
    state
        .caption_tracks
        .entry(track_id.to_owned())
        .or_insert_with(|| CaptionTrack {
            id: track_id.to_owned(),
            sequence_id: "default".to_owned(),
            name: track_id.to_owned(),
            language: "und".to_owned(),
            format: "vtt".to_owned(),
            style: CaptionStyle::default(),
            enabled: true,
        })
        .clone()
}

fn tracks_add(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let name = req_str(p, &["name"])?;
    let id = opt_str(p, &["track_id"])
        .map(str::to_owned)
        .unwrap_or_else(|| state.alloc_id("captrk"));
    let mut style = CaptionStyle::default();
    if let Some(patch) = p.get("style") {
        style.apply_patch(patch);
    }
    let track = CaptionTrack {
        id: id.clone(),
        sequence_id: opt_str(p, &["sequence_id"]).unwrap_or("default").to_owned(),
        name: name.to_owned(),
        language: opt_str(p, &["language"]).unwrap_or("en").to_owned(),
        format: opt_str(p, &["format"])
            .unwrap_or("vtt")
            .to_ascii_lowercase(),
        style,
        enabled: true,
    };
    state.caption_tracks.insert(id, track.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "track": track}))
}

fn tracks_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let track_id = req_str(p, &["track_id"])?;
    let patch = p.get("settings_patch").unwrap_or(p);
    let track = state
        .caption_tracks
        .get_mut(track_id)
        .ok_or_else(|| not_found("caption track", track_id))?;
    let mut losses = Vec::new();
    if let Some(name) = opt_str(patch, &["name"]) {
        track.name = name.to_owned();
    }
    if let Some(lang) = opt_str(patch, &["language"]) {
        track.language = lang.to_owned();
    }
    if let Some(fmt) = opt_str(patch, &["format"]) {
        let lower = fmt.to_ascii_lowercase();
        if lower == "srt" && track.style.has_visual_styling() {
            losses.push("SRT format drops font, color, alignment, and position styling".to_owned());
        }
        track.format = lower;
    }
    if let Some(enabled) = patch.get("enabled").and_then(Value::as_bool) {
        track.enabled = enabled;
    }
    let out = track.clone();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "track": out, "conversion_losses": losses}))
}

fn tracks_remove(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let track_id = req_str(p, &["track_id"])?;
    if state.caption_tracks.remove(track_id).is_none() {
        return Err(not_found("caption track", track_id));
    }
    let before = state.captions.len();
    state.captions.retain(|_, c| c.track_id != track_id);
    let removed_cues = before - state.captions.len();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "removed_track_id": track_id, "removed_cues": removed_cues}))
}

fn cue_add(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let track_id = req_str(p, &["track_id"])?;
    let start_ms = opt_u64(p, &["start_ms", "start"]).unwrap_or(0);
    let end_ms = opt_u64(p, &["end_ms", "end"])
        .ok_or_else(|| validation_err("end", "missing cue end timestamp"))?;
    if end_ms <= start_ms {
        return Err(validation_err(
            "end",
            "cue end must be strictly after start",
        ));
    }
    let text = req_str(p, &["text"])?;
    let track = ensure_track(state, track_id);
    let mut style = track.style.clone();
    if let Some(patch) = p.get("style") {
        style.apply_patch(patch);
    }
    let id = opt_str(p, &["cue_id"])
        .map(str::to_owned)
        .unwrap_or_else(|| state.alloc_id("cue"));
    let cue = CaptionCue {
        id,
        track_id: track.id,
        start_ms,
        end_ms,
        text: text.to_owned(),
        language: track.language,
        style,
    };
    state.captions.insert(cue.id.clone(), cue.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "cue": cue}))
}

fn cue_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let cue_id = req_str(p, &["cue_id"])?;
    let text = req_str(p, &["text"])?;
    let cue = state
        .captions
        .get_mut(cue_id)
        .ok_or_else(|| not_found("caption cue", cue_id))?;
    cue.text = text.to_owned();
    let out = cue.clone();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "cue": out}))
}

fn cues_remove(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let ids = opt_str_list(p, &["cue_ids", "cue_id"]);
    if ids.is_empty() {
        return Err(validation_err("cue_ids", "cue_ids must be non-empty"));
    }
    let before = state.captions.len();
    for id in &ids {
        state.captions.remove(id);
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "removed": before - state.captions.len()}))
}

fn cues_move(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let ids = opt_str_list(p, &["cue_ids", "cue_id"]);
    if ids.is_empty() {
        return Err(validation_err("cue_ids", "cue_ids must be non-empty"));
    }
    let delta = opt_i64(p, &["time_delta_ms", "time_delta"]).unwrap_or(0);
    let dest_track = opt_str(p, &["destination_track"]);
    if let Some(tid) = dest_track {
        ensure_track(state, tid);
    }
    // Validate none go negative before mutating for atomicity.
    for id in &ids {
        let cue = state
            .captions
            .get(id)
            .ok_or_else(|| not_found("caption cue", id))?;
        if (cue.start_ms as i128) + (delta as i128) < 0 {
            return Err(validation_err(
                "time_delta",
                "move would produce negative cue start time",
            ));
        }
    }
    for id in &ids {
        if let Some(cue) = state.captions.get_mut(id) {
            cue.start_ms = ((cue.start_ms as i128) + (delta as i128)) as u64;
            cue.end_ms = ((cue.end_ms as i128) + (delta as i128)) as u64;
            if let Some(tid) = dest_track {
                cue.track_id = tid.to_owned();
            }
        }
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "moved": ids.len(), "time_delta_ms": delta}))
}

fn cue_split(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let cue_id = req_str(p, &["cue_id"])?;
    let split_ms = opt_u64(p, &["time_ms", "time"])
        .ok_or_else(|| validation_err("time", "missing split timestamp"))?;
    let policy = opt_str(p, &["text_split_policy"]).unwrap_or("proportional");
    let orig = state
        .captions
        .get(cue_id)
        .cloned()
        .ok_or_else(|| not_found("caption cue", cue_id))?;
    if split_ms <= orig.start_ms || split_ms >= orig.end_ms {
        return Err(validation_err(
            "time",
            "split timestamp must lie strictly inside the cue interval",
        ));
    }
    let (left_text, right_text) =
        split_unicode_text(&orig.text, orig.start_ms, orig.end_ms, split_ms, policy);
    let second_id = state.alloc_id("cue");
    let left = CaptionCue {
        end_ms: split_ms,
        text: left_text,
        ..orig.clone()
    };
    let right = CaptionCue {
        id: second_id.clone(),
        start_ms: split_ms,
        text: right_text,
        ..orig
    };
    state.captions.insert(left.id.clone(), left.clone());
    state.captions.insert(second_id, right.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "left": left, "right": right}))
}

fn split_unicode_text(
    text: &str,
    start_ms: u64,
    end_ms: u64,
    split_ms: u64,
    policy: &str,
) -> (String, String) {
    if policy == "duplicate" {
        return (text.to_owned(), text.to_owned());
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 1 {
        return (text.to_owned(), String::new());
    }
    let ratio = ((split_ms - start_ms) as f64) / ((end_ms - start_ms) as f64);
    let mut idx = (chars.len() as f64 * ratio).round() as usize;
    idx = idx.clamp(1, chars.len() - 1);
    // Prefer snapping to nearby whitespace to avoid slicing words.
    if let Some(ws) = chars[..=idx].iter().rposition(|c| c.is_whitespace())
        && ws > 0
    {
        idx = ws;
    }
    let left: String = chars[..idx].iter().collect::<String>().trim().to_owned();
    let right: String = chars[idx..].iter().collect::<String>().trim().to_owned();
    (left, right)
}

fn cues_merge(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let ids = opt_str_list(p, &["cue_ids"]);
    if ids.len() < 2 {
        return Err(validation_err(
            "cue_ids",
            "merging requires at least two cue IDs",
        ));
    }
    let mut cues = Vec::with_capacity(ids.len());
    for id in &ids {
        let cue = state
            .captions
            .get(id)
            .cloned()
            .ok_or_else(|| not_found("caption cue", id))?;
        cues.push(cue);
    }
    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    let sep = match opt_str(p, &["join_text_policy"]).unwrap_or("newline") {
        "space" => " ",
        _ => "\n",
    };
    let joined_text = cues
        .iter()
        .map(|c| c.text.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(sep);
    let first = &cues[0];
    let end_ms = cues.iter().map(|c| c.end_ms).max().unwrap_or(first.end_ms);
    let merged = CaptionCue {
        id: first.id.clone(),
        track_id: first.track_id.clone(),
        start_ms: first.start_ms,
        end_ms,
        text: joined_text,
        language: first.language.clone(),
        style: first.style.clone(),
    };
    for c in &cues[1..] {
        state.captions.remove(&c.id);
    }
    state.captions.insert(merged.id.clone(), merged.clone());
    let rev = state.bump_revision();
    Ok(
        json!({"revision": rev, "merged": merged, "gap_policy": opt_str(p, &["gap_policy"]).unwrap_or("span_outer")}),
    )
}

fn styles_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let ids = opt_str_list(p, &["track_or_cue_ids", "cue_ids", "track_ids"]);
    if ids.is_empty() {
        return Err(validation_err(
            "track_or_cue_ids",
            "at least one id is required",
        ));
    }
    let patch = p
        .get("style_patch")
        .ok_or_else(|| validation_err("style_patch", "missing style_patch object"))?;
    let mut updated = 0usize;
    for id in &ids {
        if let Some(track) = state.caption_tracks.get_mut(id) {
            track.style.apply_patch(patch);
            updated += 1;
        }
        if let Some(cue) = state.captions.get_mut(id) {
            cue.style.apply_patch(patch);
            updated += 1;
        }
    }
    if updated == 0 {
        return Err(not_found("caption track or cue", &ids[0]));
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "updated": updated}))
}

fn captions_list(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let track_filter = opt_str_list(p, &["track_ids"]);
    let range = p.get("range");
    let start = range
        .and_then(|r| opt_u64(r, &["start_ms", "start"]))
        .unwrap_or(0);
    let end = range
        .and_then(|r| opt_u64(r, &["end_ms", "end"]))
        .unwrap_or(u64::MAX);
    let mut cues: Vec<&CaptionCue> = state
        .captions
        .values()
        .filter(|c| track_filter.is_empty() || track_filter.contains(&c.track_id))
        .filter(|c| c.end_ms >= start && c.start_ms <= end)
        .collect();
    cues.sort_by_key(|c| (c.start_ms, c.end_ms, &c.id));
    Ok(json!({
        "revision": state.revision,
        "tracks": state.caption_tracks.values().collect::<Vec<_>>(),
        "cues": cues,
    }))
}

fn captions_export(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let format = opt_str(p, &["format"])
        .unwrap_or("srt")
        .to_ascii_lowercase();
    let track_filter = opt_str_list(p, &["track_ids"]);
    let mut cues: Vec<CaptionCue> = state
        .captions
        .values()
        .filter(|c| track_filter.is_empty() || track_filter.contains(&c.track_id))
        .cloned()
        .collect();
    cues.sort_by_key(|c| (c.start_ms, c.end_ms, c.id.clone()));
    let (content, losses) = match format.as_str() {
        "srt" => export_srt(&cues),
        "vtt" | "webvtt" => export_vtt(&cues),
        other => {
            return Err(validation_err(
                "format",
                format!("unsupported caption export format '{other}'"),
            ));
        }
    };
    Ok(json!({
        "format": format,
        "cue_count": cues.len(),
        "content": content,
        "style_loss_report": losses,
        "destination_grant": opt_str(p, &["destination_grant"]),
    }))
}

fn captions_import(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let format = opt_str(p, &["format"])
        .unwrap_or("srt")
        .to_ascii_lowercase();
    let dest_track = opt_str(p, &["destination_track"]).unwrap_or("cap_import");
    let offset_ms = opt_i64(p, &["offset_ms", "offset"]).unwrap_or(0);
    let content = opt_str(p, &["content"]).unwrap_or("");
    let parsed = match format.as_str() {
        "srt" => parse_srt(content)?,
        "vtt" | "webvtt" => parse_vtt(content)?,
        other => {
            return Err(validation_err(
                "format",
                format!("unsupported caption import format '{other}'"),
            ));
        }
    };
    let track = ensure_track(state, dest_track);
    let mut imported_ids = Vec::new();
    for (s, e, text) in parsed {
        let start_ms = ((s as i128) + (offset_ms as i128)).max(0) as u64;
        let end_ms = ((e as i128) + (offset_ms as i128)).max(start_ms as i128 + 1) as u64;
        let cid = state.alloc_id("cue");
        state.captions.insert(
            cid.clone(),
            CaptionCue {
                id: cid.clone(),
                track_id: track.id.clone(),
                start_ms,
                end_ms,
                text,
                language: track.language.clone(),
                style: track.style.clone(),
            },
        );
        imported_ids.push(cid);
    }
    let rev = state.bump_revision();
    Ok(json!({
        "revision": rev,
        "input_asset_id": opt_str(p, &["input_asset_id"]),
        "destination_track": track.id,
        "imported_count": imported_ids.len(),
        "imported_ids": imported_ids,
        "conversion_report": format!("Imported {} cues as UTF-8 from {format}.", imported_ids.len()),
    }))
}

fn import_from_asset(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let asset_id = req_str(p, &["asset_id"])?;
    let stream_id = req_str(p, &["subtitle_stream_id"])?;
    let dest_track = req_str(p, &["destination_track"])?;
    let track = ensure_track(state, dest_track);
    let content = opt_str(p, &["extracted_srt"]).unwrap_or("");
    let parsed = if content.is_empty() {
        Vec::new()
    } else {
        parse_srt(content)?
    };
    let mut count = 0usize;
    for (start_ms, end_ms, text) in parsed {
        let cid = state.alloc_id("cue");
        state.captions.insert(
            cid.clone(),
            CaptionCue {
                id: cid,
                track_id: track.id.clone(),
                start_ms,
                end_ms,
                text,
                language: track.language.clone(),
                style: track.style.clone(),
            },
        );
        count += 1;
    }
    let rev = state.bump_revision();
    Ok(json!({
        "revision": rev,
        "asset_id": asset_id,
        "subtitle_stream_id": stream_id,
        "destination_track": track.id,
        "imported_count": count,
        "limitation": "Embedded broadcast caption decoding (CEA-608/708) is only supported where FFmpeg exposes a qualified decoder.",
    }))
}

fn from_transcript(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let transcript_id = req_str(p, &["transcript_id"])?;
    let dest_track = req_str(p, &["destination_track"])?;
    let max_chars = opt_u64(p, &["max_chars"]).unwrap_or(84).clamp(16, 400) as usize;
    let transcript = state
        .transcripts
        .get(transcript_id)
        .cloned()
        .ok_or_else(|| not_found("transcript", transcript_id))?;
    let track = ensure_track(state, dest_track);
    let mut created = 0usize;
    for seg in &transcript.segments {
        let chars: Vec<char> = seg.text.chars().collect();
        if chars.len() <= max_chars {
            let cid = state.alloc_id("cue");
            state.captions.insert(
                cid.clone(),
                CaptionCue {
                    id: cid,
                    track_id: track.id.clone(),
                    start_ms: seg.start_ms,
                    end_ms: seg.end_ms.max(seg.start_ms + 1),
                    text: seg.text.clone(),
                    language: transcript.language.clone(),
                    style: track.style.clone(),
                },
            );
            created += 1;
        } else {
            let chunks = chars.chunks(max_chars).count() as u64;
            let span = (seg.end_ms.saturating_sub(seg.start_ms)).max(chunks);
            for (i, chunk) in chars.chunks(max_chars).enumerate() {
                let s = seg.start_ms + (span * i as u64) / chunks;
                let e = seg.start_ms + (span * (i as u64 + 1)) / chunks;
                let cid = state.alloc_id("cue");
                state.captions.insert(
                    cid.clone(),
                    CaptionCue {
                        id: cid,
                        track_id: track.id.clone(),
                        start_ms: s,
                        end_ms: e.max(s + 1),
                        text: chunk.iter().collect(),
                        language: transcript.language.clone(),
                        style: track.style.clone(),
                    },
                );
                created += 1;
            }
        }
    }
    let rev = state.bump_revision();
    Ok(json!({
        "revision": rev,
        "transcript_id": transcript_id,
        "destination_track": track.id,
        "created_cues": created,
        "max_chars": max_chars,
    }))
}

/// Format cues as UTF-8 SRT and report any lost style properties honestly.
pub fn export_srt(cues: &[CaptionCue]) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut lost_style = false;
    for (idx, cue) in cues.iter().enumerate() {
        if cue.style.has_visual_styling() {
            lost_style = true;
        }
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            idx + 1,
            fmt_ts(cue.start_ms, ','),
            fmt_ts(cue.end_ms, ','),
            cue.text
        ));
    }
    let losses = if lost_style {
        vec!["SRT dropped font_family, font_size, color, background, alignment, position, bold, and italic styling.".to_owned()]
    } else {
        Vec::new()
    };
    (out, losses)
}

/// Format cues as UTF-8 WebVTT and report unsupported broadcast style properties honestly.
pub fn export_vtt(cues: &[CaptionCue]) -> (String, Vec<String>) {
    let mut out = String::from("WEBVTT\n\n");
    let mut lost_font = false;
    for cue in cues {
        let mut settings = Vec::new();
        if let Some(align) = &cue.style.alignment {
            settings.push(format!("align:{align}"));
        }
        if let Some(y) = cue.style.position_y {
            settings.push(format!("line:{}", y.clamp(0, 100)));
        }
        if cue.style.font_family.is_some()
            || cue.style.font_size.is_some()
            || cue.style.color.is_some()
            || cue.style.background.is_some()
        {
            lost_font = true;
        }
        let header = if settings.is_empty() {
            format!(
                "{} --> {}",
                fmt_ts(cue.start_ms, '.'),
                fmt_ts(cue.end_ms, '.')
            )
        } else {
            format!(
                "{} --> {} {}",
                fmt_ts(cue.start_ms, '.'),
                fmt_ts(cue.end_ms, '.'),
                settings.join(" ")
            )
        };
        let body = if cue.style.bold && cue.style.italic {
            format!("<b><i>{}</i></b>", cue.text)
        } else if cue.style.bold {
            format!("<b>{}</b>", cue.text)
        } else if cue.style.italic {
            format!("<i>{}</i>", cue.text)
        } else {
            cue.text.clone()
        };
        out.push_str(&format!("{header}\n{body}\n\n"));
    }
    let losses = if lost_font {
        vec!["WebVTT inline export omitted explicit font_family, font_size, color, and background CSS blocks.".to_owned()]
    } else {
        Vec::new()
    };
    (out, losses)
}

/// Parse UTF-8 SRT into `(start_ms, end_ms, text)` tuples.
pub fn parse_srt(input: &str) -> Result<Vec<(u64, u64, String)>> {
    parse_timed_blocks(input, false)
}

/// Parse UTF-8 WebVTT into `(start_ms, end_ms, text)` tuples.
pub fn parse_vtt(input: &str) -> Result<Vec<(u64, u64, String)>> {
    parse_timed_blocks(input, true)
}

fn parse_timed_blocks(input: &str, is_vtt: bool) -> Result<Vec<(u64, u64, String)>> {
    let normalized = input.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut cues = Vec::new();
    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim_end).collect();
        if lines.is_empty() || (is_vtt && lines[0].starts_with("WEBVTT")) {
            continue;
        }
        let Some(ts_idx) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let ts_line = lines[ts_idx];
        let Some((lhs, rhs_full)) = ts_line.split_once("-->") else {
            continue;
        };
        let rhs = rhs_full.split_whitespace().next().unwrap_or("");
        let start_ms = parse_ts(lhs.trim())?;
        let end_ms = parse_ts(rhs.trim())?;
        if end_ms <= start_ms {
            return Err(validation_err(
                "captions",
                "cue end timestamp must exceed start",
            ));
        }
        let text = lines[ts_idx + 1..].join("\n").trim().to_owned();
        cues.push((start_ms, end_ms, text));
    }
    Ok(cues)
}

fn fmt_ts(ms: u64, sep: char) -> String {
    let hours = ms / 3_600_000;
    let minutes = (ms % 3_600_000) / 60_000;
    let seconds = (ms % 60_000) / 1_000;
    let millis = ms % 1_000;
    format!("{hours:02}:{minutes:02}:{seconds:02}{sep}{millis:03}")
}

fn parse_ts(raw: &str) -> Result<u64> {
    let cleaned = raw.trim().replace(',', ".");
    let (hms, frac) = cleaned.split_once('.').unwrap_or((cleaned.as_str(), "0"));
    let parts: Vec<&str> = hms.split(':').collect();
    let (h, m, s) = match parts.as_slice() {
        [hh, mm, ss] => (
            hh.parse::<u64>()
                .map_err(|_| validation_err("timestamp", raw))?,
            mm.parse::<u64>()
                .map_err(|_| validation_err("timestamp", raw))?,
            ss.parse::<u64>()
                .map_err(|_| validation_err("timestamp", raw))?,
        ),
        [mm, ss] => (
            0,
            mm.parse::<u64>()
                .map_err(|_| validation_err("timestamp", raw))?,
            ss.parse::<u64>()
                .map_err(|_| validation_err("timestamp", raw))?,
        ),
        _ => {
            return Err(validation_err(
                "timestamp",
                format!("invalid timestamp '{raw}'"),
            ));
        }
    };
    let mut ms_str = frac.chars().take(3).collect::<String>();
    while ms_str.len() < 3 {
        ms_str.push('0');
    }
    let ms = ms_str
        .parse::<u64>()
        .map_err(|_| validation_err("timestamp", raw))?;
    Ok(h * 3_600_000 + m * 60_000 + s * 1_000 + ms)
}

#[cfg(test)]
#[path = "captions_ops_coverage_tests.rs"]
mod captions_ops_coverage_tests;
