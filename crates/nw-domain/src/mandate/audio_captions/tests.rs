//! Comprehensive unit tests covering all 65 Wave 2B canonical commands,
//! SRT/WebVTT Unicode round-trips (including Persian), style-loss reporting,
//! mixer/automation/keyframes, ducking/loudness, remix revert, and narration.
use super::*;
use serde_json::json;
use std::collections::BTreeSet;

fn exec(state: &mut AudioCaptionsState, id: &str, params: Value) -> Value {
    apply_operation(state, id, &params).unwrap_or_else(|e| panic!("command {id} failed: {e}"))
}

#[test]
fn specs_have_65_unique_ids_and_valid_metadata() {
    assert_eq!(SPECS.len(), 65);
    let mut ids = BTreeSet::new();
    for spec in SPECS {
        assert!(ids.insert(spec.id), "duplicate spec id {}", spec.id);
        assert!(
            spec.label.chars().count() <= 64,
            "label too long for {}: {}",
            spec.id,
            spec.label
        );
        assert!(
            !spec.domain_id.is_empty(),
            "empty domain_id for {}",
            spec.id
        );
        assert!(
            !spec.canonical_params.is_empty(),
            "empty canonical_params for {}",
            spec.id
        );
        assert!(!spec.summary.is_empty(), "empty summary for {}", spec.id);
        assert!(
            !spec.id.contains(';') && !spec.id.contains(' '),
            "non-atomic id {}",
            spec.id
        );
    }
}

#[test]
fn mixer_automation_and_keyframe_workflows() {
    let mut st = AudioCaptionsState::new();
    let bus = exec(
        &mut st,
        "mixer.buses.add",
        json!({"name": "Music Bus", "bus_id": "bus_music", "output_id": "master"}),
    );
    assert_eq!(bus["bus"]["id"], "bus_music");

    let strip = exec(
        &mut st,
        "mixer.strips.update",
        json!({"strip_id": "a1", "name": "Dialogue", "routing_output_id": "bus_music", "mode": "touch"}),
    );
    assert_eq!(strip["strip"]["automation_mode"], "touch");

    let send = exec(
        &mut st,
        "mixer.sends.add",
        json!({"source_strip_id": "a1", "target_bus_id": "bus_music", "pre_or_post": "pre", "gain": -6.0}),
    );
    let send_id = send["send"]["id"].as_str().unwrap().to_owned();
    exec(
        &mut st,
        "mixer.sends.update",
        json!({"send_id": send_id, "patch": {"gain_db": -3.0, "enabled": true}}),
    );
    exec(
        &mut st,
        "mixer.controls.update",
        json!({"strip_ids": ["a1", "bus_music"], "control": "gain_db", "value": -2.5}),
    );
    let inspected = exec(&mut st, "mixer.inspect", json!({"strip_ids": ["a1"]}));
    assert_eq!(inspected["strips"].as_array().unwrap().len(), 1);

    // Removing a bus safely reroutes dependent strips and deletes sends targeting it.
    exec(
        &mut st,
        "mixer.buses.remove",
        json!({"bus_id": "bus_music", "replacement_output_id": "master"}),
    );
    assert_eq!(st.strips["a1"].routing_output_id, "master");
    assert!(st.sends.is_empty());

    // Add and remove send directly.
    let send2 = exec(
        &mut st,
        "mixer.sends.add",
        json!({"source_strip_id": "a1", "target_bus_id": "master", "pre_or_post": "post", "gain": -9.0}),
    );
    exec(
        &mut st,
        "mixer.sends.remove",
        json!({"send_id": send2["send"]["id"]}),
    );

    // Automation gestures, mode, points, and recording pass.
    exec(
        &mut st,
        "automation.mode.set",
        json!({"mode": "latch", "clip_ids": ["c1"]}),
    );
    exec(
        &mut st,
        "automation.gestures.begin",
        json!({"gesture_id": "g1", "target": "a1", "parameter": "volume", "time": 100}),
    );
    exec(
        &mut st,
        "automation.gestures.end",
        json!({"gesture_id": "g1", "time": 500, "commit": true}),
    );
    exec(
        &mut st,
        "automation.record.start",
        json!({"pass_id": "p1", "sequence_id": "seq1", "target_ids": ["a1"], "time": 0}),
    );
    assert!(st.recording_active);
    exec(
        &mut st,
        "automation.record.stop",
        json!({"pass_id": "p1", "end_time": 1000, "commit": true}),
    );
    assert!(!st.recording_active);
    exec(
        &mut st,
        "automation.points.write",
        json!({
            "target": "c1",
            "parameter": "volume",
            "points": [{"time_ms": 500, "value": -3.0}, {"time_ms": 100, "value": 0.0}],
            "replace_range": {"start_ms": 0, "end_ms": 1000}
        }),
    );
    assert_eq!(st.automation_points[0].time_ms, 100);
    assert_eq!(st.automation_points[1].time_ms, 500);

    // Keyframe set, update, move, remove, clear.
    let k1 = exec(
        &mut st,
        "keyframes.set",
        json!({"effect_instance_id": "fx1", "parameter": "gain", "time_ms": 200, "value": -4.0, "interpolation": "linear"}),
    );
    let k2 = exec(
        &mut st,
        "keyframes.set",
        json!({"effect_instance_id": "fx1", "parameter": "gain", "time_ms": 100, "value": 0.0, "interpolation": "hold"}),
    );
    assert_eq!(st.keyframes[0].time_ms, 100);
    let k1_id = k1["keyframe_id"].as_str().unwrap().to_owned();
    let k2_id = k2["keyframe_id"].as_str().unwrap().to_owned();
    exec(
        &mut st,
        "keyframes.update",
        json!({"keyframe_ids": [k1_id], "interpolation": "bezier", "in_tangent": 0.2}),
    );
    exec(
        &mut st,
        "keyframes.move",
        json!({"keyframe_ids": [k1_id], "delta_ms": -150}),
    );
    assert_eq!(
        st.keyframes.iter().find(|k| k.id == k1_id).unwrap().time_ms,
        50
    );
    exec(
        &mut st,
        "keyframes.remove",
        json!({"keyframe_ids": [k2_id]}),
    );
    let cleared = exec(
        &mut st,
        "keyframes.clear",
        json!({"target": {"strip_id": "fx1", "parameter": "gain"}}),
    );
    assert_eq!(cleared["removed"], 1);
}

#[test]
fn audio_profiles_ducking_loudness_and_remix_revert() {
    let mut st = AudioCaptionsState::new();
    let duck = exec(
        &mut st,
        "audio.ducking.plan",
        json!({"music_clip_ids": ["m1"], "trigger_clip_ids": ["d1"], "target_gain": -14.0, "attack_ms": 120, "release_ms": 300}),
    );
    assert_eq!(duck["planned_keyframes"].as_array().unwrap().len(), 4);

    let ext = exec(
        &mut st,
        "audio.extract",
        json!({"authorized_asset_ids": ["asset_1"], "selected_streams": ["0:a:0"], "output_format": "flac"}),
    );
    assert_eq!(ext["strategy"], "transcode_explicit_encoder");

    exec(
        &mut st,
        "audio.gain.update",
        json!({"clip_ids": ["c1"], "mode": "set", "value": -2.0}),
    );
    exec(
        &mut st,
        "audio.volume.adjust",
        json!({"clip_ids": ["c1"], "delta_db": 1.5}),
    );
    assert!((st.clip_audio["c1"].gain_db - (-0.5)).abs() < 1e-6);

    let matched = exec(
        &mut st,
        "audio.loudness.match",
        json!({"clip_ids": ["c1"], "target_lufs": -16.0, "measurement_scope": "clip"}),
    );
    assert_eq!(matched["target_lufs"], -16.0);

    let norm = exec(
        &mut st,
        "audio.mix_peak_normalize.plan",
        json!({"target_dbfs": -1.0, "measured_peak_dbfs": -3.5, "output_layout": "stereo"}),
    );
    assert_eq!(norm["target_metric"], "sample_peak_dbfs");

    let saved = exec(
        &mut st,
        "audio.profiles.save",
        json!({"name": "Podcast Warm", "role": "dialogue", "typed_settings": {"high_pass_hz": 90}}),
    );
    let pid = saved["profile"]["id"].as_str().unwrap().to_owned();
    exec(
        &mut st,
        "audio.profiles.assign",
        json!({"clip_ids": ["c1"], "role": "dialogue"}),
    );
    exec(
        &mut st,
        "audio.profiles.apply",
        json!({"clip_ids": ["c1"], "preset_id": pid}),
    );
    exec(
        &mut st,
        "audio.profiles.update",
        json!({"clip_ids": ["c1"], "typed_setting_patch": {"de_ess": true}}),
    );
    st.clip_audio
        .get_mut("c1")
        .unwrap()
        .user_effects
        .push("user_reverb".to_owned());
    let insp = exec(
        &mut st,
        "audio.profiles.inspect",
        json!({"clip_ids": ["c1"]}),
    );
    assert_eq!(insp["clips"][0]["role"], "dialogue");
    exec(&mut st, "audio.profiles.clear", json!({"clip_ids": ["c1"]}));
    assert_eq!(st.clip_audio["c1"].user_effects, vec!["user_reverb"]);
    exec(&mut st, "audio.profiles.remove", json!({"preset_id": pid}));

    // Built-in profile cannot be deleted.
    assert!(
        apply_operation(
            &mut st,
            "audio.profiles.remove",
            &json!({"preset_id": "profile.dialogue.default"})
        )
        .is_err()
    );

    // Remix plan -> inspect -> revert restores original duration.
    let plan = exec(
        &mut st,
        "audio.remix.plan",
        json!({"clip_id": "m1", "current_duration_ms": 12000, "target_duration_ms": 20000, "beat_grid_asset_or_provider": "manual_bpm"}),
    );
    let orig_id = plan["plan"]["original_state_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(st.clip_audio["m1"].duration_ms, 20000);
    let ri = exec(&mut st, "audio.remix.inspect", json!({"clip_id": "m1"}));
    assert_eq!(ri["plan"]["target_duration_ms"], 20000);
    exec(
        &mut st,
        "audio.remix.revert",
        json!({"clip_id": "m1", "original_state_id": orig_id, "collision_policy": "restore"}),
    );
    assert_eq!(st.clip_audio["m1"].duration_ms, 12000);
}

#[test]
fn captions_persian_round_trip_split_merge_and_style_loss() {
    let mut st = AudioCaptionsState::new();
    let trk = exec(
        &mut st,
        "captions.tracks.add",
        json!({"name": "Persian", "language": "fa", "format": "vtt", "style": {"font_family": "Vazirmatn", "color": "#ffffff", "rtl": true}}),
    );
    let tid = trk["track"]["id"].as_str().unwrap().to_owned();
    exec(
        &mut st,
        "captions.tracks.update",
        json!({"track_id": tid, "settings_patch": {"name": "Persian Main"}}),
    );
    let persian = "سلام دنیا این یک زیرنویس فارسی است";
    let cue = exec(
        &mut st,
        "captions.add",
        json!({"track_id": tid, "start_ms": 1000, "end_ms": 5000, "text": persian}),
    );
    let cid = cue["cue"]["id"].as_str().unwrap().to_owned();
    exec(
        &mut st,
        "captions.styles.update",
        json!({"track_or_cue_ids": [cid], "style_patch": {"bold": true, "alignment": "center", "position_y": 90}}),
    );

    // Export SRT and check Persian UTF-8 + honest style-loss warning.
    let srt_res = exec(
        &mut st,
        "captions.export",
        json!({"track_ids": [tid], "format": "srt"}),
    );
    let srt_text = srt_res["content"].as_str().unwrap();
    assert!(srt_text.contains(persian));
    assert!(!srt_res["style_loss_report"].as_array().unwrap().is_empty());
    let parsed_srt = parse_srt(srt_text).unwrap();
    assert_eq!(parsed_srt, vec![(1000, 5000, persian.to_owned())]);

    // Export VTT and check round-trip.
    let vtt_res = exec(
        &mut st,
        "captions.export",
        json!({"track_ids": [tid], "format": "vtt"}),
    );
    let vtt_text = vtt_res["content"].as_str().unwrap();
    assert!(vtt_text.starts_with("WEBVTT"));
    assert!(vtt_text.contains("align:center"));
    assert!(vtt_text.contains(persian));
    assert!(!vtt_res["style_loss_report"].as_array().unwrap().is_empty());
    let parsed_vtt = parse_vtt(vtt_text).unwrap();
    assert_eq!(parsed_vtt.len(), 1);
    assert_eq!(parsed_vtt[0].0, 1000);
    assert_eq!(parsed_vtt[0].1, 5000);

    // Split -> move -> update -> merge -> list -> remove.
    assert!(
        apply_operation(
            &mut st,
            "captions.split",
            &json!({"cue_id": cid, "time_ms": 500})
        )
        .is_err()
    );
    let split = exec(
        &mut st,
        "captions.split",
        json!({"cue_id": cid, "time_ms": 3000, "text_split_policy": "proportional"}),
    );
    let left_id = split["left"]["id"].as_str().unwrap().to_owned();
    let right_id = split["right"]["id"].as_str().unwrap().to_owned();
    exec(
        &mut st,
        "captions.move",
        json!({"cue_ids": [left_id, right_id], "time_delta_ms": 500}),
    );
    assert_eq!(st.captions[&left_id].start_ms, 1500);
    exec(
        &mut st,
        "captions.update",
        json!({"cue_id": right_id, "text": "بخش دوم زیرنویس"}),
    );
    let merged = exec(
        &mut st,
        "captions.merge",
        json!({"cue_ids": [left_id, right_id], "join_text_policy": "space"}),
    );
    assert_eq!(merged["merged"]["start_ms"], 1500);
    assert_eq!(merged["merged"]["end_ms"], 5500);
    let listed = exec(&mut st, "captions.list", json!({"track_ids": [tid]}));
    assert_eq!(listed["cues"].as_array().unwrap().len(), 1);

    exec(
        &mut st,
        "captions.import",
        json!({"format": "srt", "destination_track": tid, "offset_ms": 100, "content": srt_text}),
    );
    exec(
        &mut st,
        "captions.import_from_asset",
        json!({"asset_id": "a1", "subtitle_stream_id": "0:s:0", "destination_track": tid, "extracted_srt": srt_text}),
    );
    let cid_keep = merged["merged"]["id"].as_str().unwrap().to_owned();
    exec(&mut st, "captions.remove", json!({"cue_ids": [cid_keep]}));
    exec(&mut st, "captions.tracks.remove", json!({"track_id": tid}));
    assert!(st.captions.is_empty());
}

#[test]
fn transcripts_narration_and_components_cover_remaining_ids() {
    let mut st = AudioCaptionsState::new();
    let tr = exec(
        &mut st,
        "transcripts.update",
        json!({
            "transcript_id": "tr1",
            "language": "fa",
            "segments": [
                {"id": "s1", "start_ms": 0, "end_ms": 1500, "speaker_id": "sp1", "text": "سلام خوش آمدید"},
                {"id": "s2", "start_ms": 3000, "end_ms": 4500, "speaker_id": "sp1", "text": "این تست فارسی است"}
            ],
            "speakers": [{"id": "sp1", "name": "Speaker 1"}]
        }),
    );
    assert_eq!(tr["transcript"]["timing_granularity"], "segment");
    exec(
        &mut st,
        "transcripts.inspect",
        json!({"transcript_id": "tr1"}),
    );
    let found = exec(
        &mut st,
        "transcripts.search",
        json!({"transcript_id": "tr1", "query": "فارسی"}),
    );
    assert_eq!(found["matches"].as_array().unwrap().len(), 1);
    exec(
        &mut st,
        "transcripts.speakers.update",
        json!({"transcript_id": "tr1", "speaker_id": "sp1", "name": "گوینده"}),
    );
    let cleanup = exec(
        &mut st,
        "transcripts.cleanup_plan",
        json!({"transcript_id": "tr1", "threshold_ms": 600, "padding_ms": 100}),
    );
    assert_eq!(cleanup["proposed_cuts"].as_array().unwrap().len(), 1);
    let from_tr = exec(
        &mut st,
        "captions.from_transcript",
        json!({"transcript_id": "tr1", "destination_track": "cap_tr", "max_chars": 80}),
    );
    assert_eq!(from_tr["created_cues"], 2);
    let gen_plan = exec(
        &mut st,
        "transcripts.generate_plan",
        json!({"sequence_id": "seq1"}),
    );
    assert_eq!(gen_plan["status"], "component_missing");
    exec(
        &mut st,
        "transcripts.remove",
        json!({"transcript_id": "tr1"}),
    );

    // Narration & truthful voices.
    let voices = exec(&mut st, "narration.voices.list", json!({}));
    assert!(
        voices["voices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == "kal" && v["installed"] == true)
    );
    assert!(
        voices["voices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == "kokoro-82m" && v["installed"] == false)
    );
    let n = exec(
        &mut st,
        "narration.create_plan",
        json!({"text": "Hello from Numera Wiz narration.", "provider_id": "ffmpeg-flite", "voice_id": "kal", "rate": 1.0}),
    );
    let nid = n["plan"]["id"].as_str().unwrap().to_owned();
    exec(&mut st, "narration.inspect", json!({"narration_id": nid}));
    exec(
        &mut st,
        "narration.update_plan",
        json!({"narration_id": nid, "patch": {"voice_id": "slt", "rate": 1.2}}),
    );
    exec(
        &mut st,
        "narration.preview_plan",
        json!({"text": "Short preview.", "maximum_duration_ms": 5000}),
    );
    exec(
        &mut st,
        "narration.render_plan",
        json!({"narration_id": nid, "output_profile": "wav_s16le", "destination_grant": "grant_1"}),
    );

    // Components list & install validation.
    let comps = exec(&mut st, "components.list", json!({}));
    assert_eq!(comps["components"].as_array().unwrap().len(), 5);
    let digest = "a".repeat(64);
    let inst = exec(
        &mut st,
        "components.install",
        json!({"component_ids": ["whisper"], "consent_digest": "sha256:consent", "expected_hashes": {"whisper": digest}}),
    );
    assert_eq!(
        inst["components"][0]["status"],
        "pending_download_not_performed"
    );
}
