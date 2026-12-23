//! Handlers for `transcripts.*` (7), `narration.*` (6), and `components.*` (2).
use super::{
    AudioCaptionsState, NarrationPlan, Speaker, Transcript, TranscriptSegment, TranscriptWord,
    not_found, opt_bool, opt_f64, opt_str, opt_str_list, opt_u64, req_str, validation_err,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn handle(state: &mut AudioCaptionsState, id: &str, p: &Value) -> Option<Result<Value>> {
    match id {
        "transcripts.cleanup_plan" => Some(transcripts_cleanup_plan(state, p)),
        "transcripts.generate_plan" => Some(transcripts_generate_plan(state, p)),
        "transcripts.inspect" => Some(transcripts_inspect(state, p)),
        "transcripts.remove" => Some(transcripts_remove(state, p)),
        "transcripts.search" => Some(transcripts_search(state, p)),
        "transcripts.speakers.update" => Some(transcripts_speakers_update(state, p)),
        "transcripts.update" => Some(transcripts_update(state, p)),
        "narration.create_plan" => Some(narration_create_plan(state, p)),
        "narration.inspect" => Some(narration_inspect(state, p)),
        "narration.preview_plan" => Some(narration_preview_plan(p)),
        "narration.render_plan" => Some(narration_render_plan(state, p)),
        "narration.update_plan" => Some(narration_update_plan(state, p)),
        "narration.voices.list" => Some(narration_voices_list(state, p)),
        "components.list" => Some(components_list(state, p)),
        "components.install" => Some(components_install(state, p)),
        _ => None,
    }
}

fn estimate_speech_ms(text: &str, rate: f64) -> u64 {
    let words = text.split_whitespace().count().max(1) as f64;
    let clamped_rate = rate.clamp(0.5, 2.5);
    ((words / 2.5) * 1_000.0 / clamped_rate).round() as u64
}

fn transcripts_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let id = opt_str(p, &["transcript_id", "transcript_id_or_source_id"])
        .map(str::to_owned)
        .unwrap_or_else(|| state.alloc_id("tr"));
    let allow_overlap = opt_bool(p, &["allow_overlap"]).unwrap_or(false);
    let raw_segments = p
        .get("segments")
        .and_then(Value::as_array)
        .ok_or_else(|| validation_err("segments", "segments must be an array"))?;

    let mut segments = Vec::with_capacity(raw_segments.len());
    let mut prev_end = 0u64;
    for (idx, item) in raw_segments.iter().enumerate() {
        let start_ms = opt_u64(item, &["start_ms", "start"]).unwrap_or(0);
        let end_ms = opt_u64(item, &["end_ms", "end"])
            .ok_or_else(|| validation_err("segments", "each segment needs end_ms"))?;
        if end_ms <= start_ms {
            return Err(validation_err(
                "segments",
                "segment end_ms must exceed start_ms",
            ));
        }
        if !allow_overlap && idx > 0 && start_ms < prev_end {
            return Err(validation_err(
                "segments",
                "overlapping transcript segments require allow_overlap=true",
            ));
        }
        prev_end = prev_end.max(end_ms);
        let words = item
            .get("words")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|w| {
                        let text = w.get("text").and_then(Value::as_str)?.to_owned();
                        Some(TranscriptWord {
                            text,
                            start_ms: opt_u64(w, &["start_ms", "start"]).unwrap_or(start_ms),
                            end_ms: opt_u64(w, &["end_ms", "end"]).unwrap_or(end_ms),
                            confidence: opt_f64(w, &["confidence"]),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        segments.push(TranscriptSegment {
            id: opt_str(item, &["id"])
                .map(str::to_owned)
                .unwrap_or_else(|| format!("seg_{}", idx + 1)),
            start_ms,
            end_ms,
            speaker_id: opt_str(item, &["speaker_id"]).map(str::to_owned),
            text: req_str(item, &["text"])?.to_owned(),
            words,
            confidence: opt_f64(item, &["confidence"]),
        });
    }

    let mut speakers = BTreeMap::new();
    if let Some(arr) = p.get("speakers").and_then(Value::as_array) {
        for s in arr {
            if let (Some(sid), Some(name)) =
                (opt_str(s, &["id", "speaker_id"]), opt_str(s, &["name"]))
            {
                speakers.insert(
                    sid.to_owned(),
                    Speaker {
                        id: sid.to_owned(),
                        name: name.to_owned(),
                    },
                );
            }
        }
    }
    let has_words = segments.iter().any(|s| !s.words.is_empty());
    let transcript = Transcript {
        id: id.clone(),
        source_id: opt_str(p, &["source_id"]).map(str::to_owned),
        language: opt_str(p, &["language"]).unwrap_or("en").to_owned(),
        source_time_mapping: opt_str(p, &["source_time_mapping"])
            .unwrap_or("identity")
            .to_owned(),
        timing_granularity: if has_words { "word" } else { "segment" }.to_owned(),
        allow_overlap,
        segments,
        speakers,
        provenance: opt_str(p, &["provenance"])
            .unwrap_or("imported_manual")
            .to_owned(),
    };
    state.transcripts.insert(id, transcript.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "transcript": transcript}))
}

fn transcripts_inspect(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let tid = req_str(p, &["transcript_id"])?;
    let transcript = state
        .transcripts
        .get(tid)
        .ok_or_else(|| not_found("transcript", tid))?;
    Ok(json!({"revision": state.revision, "transcript": transcript}))
}

fn transcripts_remove(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let tid = req_str(p, &["transcript_id"])?;
    if state.transcripts.remove(tid).is_none() {
        return Err(not_found("transcript", tid));
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "removed_transcript_id": tid}))
}

fn transcripts_search(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let tid = req_str(p, &["transcript_id"])?;
    let query = req_str(p, &["query"])?;
    let case_sensitive = matches!(opt_str(p, &["match_policy"]), Some("exact"));
    let limit = opt_u64(p, &["limit"]).unwrap_or(50).clamp(1, 500) as usize;
    let transcript = state
        .transcripts
        .get(tid)
        .ok_or_else(|| not_found("transcript", tid))?;
    let needle = if case_sensitive {
        query.to_owned()
    } else {
        query.to_lowercase()
    };
    let mut matches = Vec::new();
    for seg in &transcript.segments {
        let hay = if case_sensitive {
            seg.text.clone()
        } else {
            seg.text.to_lowercase()
        };
        if hay.contains(&needle) {
            matches.push(json!({
                "segment_id": seg.id,
                "start_ms": seg.start_ms,
                "end_ms": seg.end_ms,
                "speaker_id": seg.speaker_id,
                "text": seg.text,
            }));
            if matches.len() >= limit {
                break;
            }
        }
    }
    Ok(json!({"transcript_id": tid, "query": query, "matches": matches}))
}

fn transcripts_speakers_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let tid = req_str(p, &["transcript_id"])?;
    let speaker_id = req_str(p, &["speaker_id"])?;
    let name = req_str(p, &["name"])?;
    let transcript = state
        .transcripts
        .get_mut(tid)
        .ok_or_else(|| not_found("transcript", tid))?;
    transcript.speakers.insert(
        speaker_id.to_owned(),
        Speaker {
            id: speaker_id.to_owned(),
            name: name.to_owned(),
        },
    );
    let rev = state.bump_revision();
    Ok(json!({
        "revision": rev,
        "transcript_id": tid,
        "speaker_id": speaker_id,
        "name": name,
        "note": "Metadata rename only; does not imply automatic diarization.",
    }))
}

fn transcripts_cleanup_plan(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let tid = req_str(p, &["transcript_id"])?;
    let threshold_ms = opt_u64(p, &["threshold_ms", "threshold"]).unwrap_or(600);
    let padding_ms = opt_u64(p, &["padding_ms", "padding"]).unwrap_or(100);
    let transcript = state
        .transcripts
        .get(tid)
        .ok_or_else(|| not_found("transcript", tid))?;
    let mut pauses = Vec::new();
    for pair in transcript.segments.windows(2) {
        let gap = pair[1].start_ms.saturating_sub(pair[0].end_ms);
        if gap >= threshold_ms {
            let cut_start = pair[0].end_ms.saturating_add(padding_ms);
            let cut_end = pair[1].start_ms.saturating_sub(padding_ms);
            if cut_end > cut_start {
                pauses.push(json!({
                    "start_ms": cut_start,
                    "end_ms": cut_end,
                    "duration_ms": cut_end - cut_start,
                }));
            }
        }
    }
    Ok(json!({
        "status": "planned",
        "transcript_id": tid,
        "operation": "remove_pauses",
        "threshold_ms": threshold_ms,
        "padding_ms": padding_ms,
        "proposed_cuts": pauses,
    }))
}

fn transcripts_generate_plan(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let whisper_ready = state.components.get("whisper").is_some_and(|c| c.installed);
    Ok(json!({
        "status": if whisper_ready { "ready" } else { "component_missing" },
        "project_id": opt_str(p, &["project_id"]).unwrap_or("default"),
        "sequence_id": opt_str(p, &["sequence_id"]).unwrap_or("default"),
        "audio_source": opt_str(p, &["audio_source"]).unwrap_or("mix"),
        "provider": opt_str(p, &["provider"]).unwrap_or("ffmpeg-whisper"),
        "model_id": opt_str(p, &["model_id"]).unwrap_or("whisper"),
        "language": opt_str(p, &["language"]).unwrap_or("auto"),
        "component_installed": whisper_ready,
        "limitation": "FFmpeg whisper filter does not guarantee word alignment or diarization; manual transcript import remains available.",
    }))
}

fn narration_create_plan(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let text = req_str(p, &["text"])?;
    let provider_id = opt_str(p, &["provider_id"]).unwrap_or("ffmpeg-flite");
    let voice_id = opt_str(p, &["voice_id"]).unwrap_or("kal");
    let rate = opt_f64(p, &["rate"]).unwrap_or(1.0).clamp(0.5, 2.5);
    let id = opt_str(p, &["narration_id"])
        .map(str::to_owned)
        .unwrap_or_else(|| state.alloc_id("narr"));
    let plan = NarrationPlan {
        id: id.clone(),
        project_id: opt_str(p, &["project_id"]).unwrap_or("default").to_owned(),
        sequence_id: opt_str(p, &["sequence_id"]).unwrap_or("default").to_owned(),
        track_id: opt_str(p, &["track_id"]).unwrap_or("a1").to_owned(),
        at_ms: opt_u64(p, &["at_ms", "at"]).unwrap_or(0),
        text: text.to_owned(),
        provider_id: provider_id.to_owned(),
        voice_id: voice_id.to_owned(),
        rate,
        collision_policy: opt_str(p, &["collision_policy"])
            .unwrap_or("reject")
            .to_owned(),
        estimated_duration_ms: estimate_speech_ms(text, rate),
        status: if provider_id == "ffmpeg-flite" {
            "planned".to_owned()
        } else {
            "provider_unavailable".to_owned()
        },
        destination_grant: None,
        output_profile: None,
    };
    state.narration_plans.insert(id, plan.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "plan": plan}))
}

fn narration_inspect(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let nid = req_str(p, &["narration_id"])?;
    let plan = state
        .narration_plans
        .get(nid)
        .ok_or_else(|| not_found("narration plan", nid))?;
    Ok(json!({"revision": state.revision, "plan": plan}))
}

fn narration_update_plan(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let nid = req_str(p, &["narration_id"])?;
    let patch = p.get("patch").unwrap_or(p);
    let plan = state
        .narration_plans
        .get_mut(nid)
        .ok_or_else(|| not_found("narration plan", nid))?;
    if let Some(text) = opt_str(patch, &["text"]) {
        plan.text = text.to_owned();
    }
    if let Some(voice) = opt_str(patch, &["voice_id"]) {
        plan.voice_id = voice.to_owned();
    }
    if let Some(rate) = opt_f64(patch, &["rate"]) {
        plan.rate = rate.clamp(0.5, 2.5);
    }
    if let Some(policy) = opt_str(p, &["collision_policy"]) {
        plan.collision_policy = policy.to_owned();
    }
    plan.estimated_duration_ms = estimate_speech_ms(&plan.text, plan.rate);
    let out = plan.clone();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "plan": out}))
}

fn narration_preview_plan(p: &Value) -> Result<Value> {
    let text = req_str(p, &["text"])?;
    let provider_id = opt_str(p, &["provider_id"]).unwrap_or("ffmpeg-flite");
    let voice_id = opt_str(p, &["voice_id"]).unwrap_or("kal");
    let rate = opt_f64(p, &["rate"]).unwrap_or(1.0).clamp(0.5, 2.5);
    let max_duration = opt_u64(p, &["maximum_duration_ms", "maximum_duration"]).unwrap_or(30_000);
    let est = estimate_speech_ms(text, rate);
    if est > max_duration {
        return Err(validation_err(
            "maximum_duration",
            format!("estimated narration ({est} ms) exceeds maximum_duration ({max_duration} ms)"),
        ));
    }
    Ok(json!({
        "status": "planned",
        "provider_id": provider_id,
        "voice_id": voice_id,
        "rate": rate,
        "estimated_duration_ms": est,
        "output_profile": opt_str(p, &["output_profile"]).unwrap_or("pcm_s16le_24k"),
    }))
}

fn narration_render_plan(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let nid = req_str(p, &["narration_id"])?;
    let output_profile = opt_str(p, &["output_profile"]).unwrap_or("wav_s16le");
    let grant = opt_str(p, &["destination_grant"]);
    let plan = state
        .narration_plans
        .get_mut(nid)
        .ok_or_else(|| not_found("narration plan", nid))?;
    plan.output_profile = Some(output_profile.to_owned());
    plan.destination_grant = grant.map(str::to_owned);
    plan.status = "render_planned".to_owned();
    let out = plan.clone();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "plan": out}))
}

fn narration_voices_list(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let provider_filter = opt_str(p, &["provider_id"]);
    let lang_filter = opt_str(p, &["language"]);
    let flite_ok = state.components.get("flite").is_some_and(|c| c.installed);
    let all = [
        json!({"id": "kal", "provider_id": "ffmpeg-flite", "language": "en-US", "installed": flite_ok, "notes": "Basic built-in FFmpeg flite voice."}),
        json!({"id": "slt", "provider_id": "ffmpeg-flite", "language": "en-US", "installed": flite_ok, "notes": "Basic built-in FFmpeg flite voice."}),
        json!({"id": "kokoro-82m", "provider_id": "optional-neural-tts", "language": "multi", "installed": false, "notes": "Not bundled and never aliased onto FFmpeg flite."}),
    ];
    let voices: Vec<Value> = all
        .into_iter()
        .filter(|v| provider_filter.is_none_or(|f| v["provider_id"] == f))
        .filter(|v| {
            lang_filter.is_none_or(|f| v["language"].as_str().is_some_and(|l| l.starts_with(f)))
        })
        .collect();
    Ok(json!({"voices": voices, "revision": state.revision}))
}

fn components_list(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let category = opt_str(p, &["category"]);
    let provider = opt_str(p, &["provider_id"]);
    let installed_only = opt_bool(p, &["installed_only"]).unwrap_or(false);
    let items: Vec<_> = state
        .components
        .values()
        .filter(|c| category.is_none_or(|cat| c.category == cat))
        .filter(|c| provider.is_none_or(|prov| c.provider_id == prov))
        .filter(|c| !installed_only || c.installed)
        .collect();
    Ok(json!({"components": items, "revision": state.revision}))
}

fn components_install(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let ids = opt_str_list(p, &["component_ids", "component_id"]);
    if ids.is_empty() {
        return Err(validation_err(
            "component_ids",
            "component_ids must be non-empty",
        ));
    }
    let consent = opt_str(p, &["consent_digest"])
        .ok_or_else(|| validation_err("consent_digest", "explicit consent_digest is required"))?;
    let expected_hashes = p
        .get("expected_hashes")
        .and_then(Value::as_object)
        .ok_or_else(|| validation_err("expected_hashes", "expected_hashes object is required"))?;
    let mut queued = Vec::new();
    for id in &ids {
        let entry = state
            .components
            .get(id)
            .ok_or_else(|| not_found("component", id))?;
        let Some(hash) = expected_hashes.get(id).and_then(Value::as_str) else {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("missing expected SHA-256 hash for component '{id}'"),
            ));
        };
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(validation_err(
                "expected_hashes",
                format!("invalid SHA-256 digest for component '{id}'"),
            ));
        }
        queued.push(json!({
            "component_id": entry.id,
            "sha256": hash,
            "license": entry.license,
            "size_bytes": entry.size_bytes,
            "status": if entry.installed { "already_installed" } else { "pending_download_not_performed" },
        }));
    }
    Ok(json!({
        "catalog_version": opt_str(p, &["catalog_version"]).unwrap_or("v1"),
        "consent_digest": consent,
        "components": queued,
        "note": "No silent download performed; explicit external fetch and integrity verification are required.",
        "revision": state.revision,
    }))
}
