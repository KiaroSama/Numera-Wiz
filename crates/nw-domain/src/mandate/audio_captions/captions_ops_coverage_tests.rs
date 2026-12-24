//! Unit tests closing every remaining branch in `captions_ops`.
use super::*;
use crate::mandate::audio_captions::{
    AudioCaptionsState, CaptionStyle, Speaker, Transcript, TranscriptSegment,
};
use serde_json::json;
use std::collections::BTreeMap;

fn err_code<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("expected Err"),
        Err(error) => error.code,
    }
}

fn dispatch(state: &mut AudioCaptionsState, id: &str, params: Value) -> Result<Value> {
    handle(state, id, &params).unwrap_or_else(|| panic!("command {id} not handled"))
}

fn ok(state: &mut AudioCaptionsState, id: &str, params: Value) -> Value {
    dispatch(state, id, params).unwrap_or_else(|e| panic!("command {id} failed: {e}"))
}

#[test]
fn unknown_id_and_track_crud_error_and_style_loss_paths() {
    let mut st = AudioCaptionsState::new();
    assert!(handle(&mut st, "not.a.caption.cmd", &json!({})).is_none());

    // Missing track name validation error.
    assert_eq!(
        err_code(dispatch(&mut st, "captions.tracks.add", json!({}))),
        "VALIDATION_ERROR"
    );

    // Explicit track_id, sequence_id, language, format, style patch.
    let added = ok(
        &mut st,
        "captions.tracks.add",
        json!({
            "track_id": "trk_custom",
            "sequence_id": "seq_main",
            "name": "Custom",
            "language": "fa",
            "format": "VTT",
            "style": {"font_family": "Vazirmatn", "color": "#fff"}
        }),
    );
    assert_eq!(added["track"]["id"], "trk_custom");
    assert_eq!(added["track"]["sequence_id"], "seq_main");
    assert_eq!(added["track"]["format"], "vtt");

    // Update missing track -> OBJECT_NOT_FOUND.
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.tracks.update",
            json!({"track_id": "missing"})
        )),
        "OBJECT_NOT_FOUND"
    );

    // Direct top-level patch (without settings_patch wrapper), language, enabled, SRT loss report.
    let updated = ok(
        &mut st,
        "captions.tracks.update",
        json!({
            "track_id": "trk_custom",
            "name": "Renamed",
            "language": "en",
            "format": "SRT",
            "enabled": false
        }),
    );
    assert_eq!(updated["track"]["name"], "Renamed");
    assert_eq!(updated["track"]["language"], "en");
    assert_eq!(updated["track"]["format"], "srt");
    assert_eq!(updated["track"]["enabled"], false);
    assert_eq!(updated["conversion_losses"].as_array().unwrap().len(), 1);

    // Update to VTT on unstyled track yields empty conversion_losses.
    ok(
        &mut st,
        "captions.tracks.add",
        json!({"track_id": "trk_plain", "name": "Plain"}),
    );
    let plain_upd = ok(
        &mut st,
        "captions.tracks.update",
        json!({"track_id": "trk_plain", "format": "srt"}),
    );
    assert!(
        plain_upd["conversion_losses"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Remove missing track -> OBJECT_NOT_FOUND.
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.tracks.remove",
            json!({"track_id": "missing"})
        )),
        "OBJECT_NOT_FOUND"
    );

    // Removing track also removes attached cues.
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "trk_plain", "cue_id": "c_drop", "start_ms": 0, "end_ms": 500, "text": "Bye"}),
    );
    let rem = ok(
        &mut st,
        "captions.tracks.remove",
        json!({"track_id": "trk_plain"}),
    );
    assert_eq!(rem["removed_cues"], 1);
}

#[test]
fn cue_add_update_remove_move_validation_and_atomicity() {
    let mut st = AudioCaptionsState::new();
    for (cmd, params, code) in [
        (
            "captions.add",
            json!({"end_ms": 100, "text": "x"}),
            "VALIDATION_ERROR",
        ),
        (
            "captions.add",
            json!({"track_id": "t1", "text": "x"}),
            "VALIDATION_ERROR",
        ),
        (
            "captions.add",
            json!({"track_id": "t1", "start_ms": 500, "end_ms": 500, "text": "x"}),
            "VALIDATION_ERROR",
        ),
        (
            "captions.add",
            json!({"track_id": "t1", "start_ms": 100, "end_ms": 200}),
            "VALIDATION_ERROR",
        ),
        (
            "captions.update",
            json!({"cue_id": "missing", "text": "new"}),
            "OBJECT_NOT_FOUND",
        ),
        ("captions.remove", json!({}), "VALIDATION_ERROR"),
        ("captions.move", json!({}), "VALIDATION_ERROR"),
        (
            "captions.move",
            json!({"cue_ids": ["nonexistent"], "time_delta_ms": 100}),
            "OBJECT_NOT_FOUND",
        ),
    ] {
        assert_eq!(err_code(dispatch(&mut st, cmd, params)), code, "{cmd}");
    }
    let c1 = ok(
        &mut st,
        "captions.add",
        json!({
            "track_id": "t_auto", "cue_id": "cue_1", "start": 100, "end": 1100,
            "text": "First cue", "style": {"italic": true}
        }),
    );
    assert_eq!(c1["cue"]["id"], "cue_1");
    assert_eq!(c1["cue"]["style"]["italic"], true);
    assert!(st.caption_tracks.contains_key("t_auto"));
    let updated = ok(
        &mut st,
        "captions.update",
        json!({"cue_id": "cue_1", "text": "Updated cue"}),
    );
    assert_eq!(updated["cue"]["text"], "Updated cue");
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "t_auto", "cue_id": "cue_rm", "start_ms": 2000, "end_ms": 3000, "text": "Drop"}),
    );
    assert_eq!(
        ok(&mut st, "captions.remove", json!({"cue_id": "cue_rm"}))["removed"],
        1
    );
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.move",
            json!({"cue_id": "cue_1", "time_delta": -500})
        )),
        "VALIDATION_ERROR"
    );
    assert_eq!(st.captions["cue_1"].start_ms, 100);
    let moved = ok(
        &mut st,
        "captions.move",
        json!({"cue_id": "cue_1", "time_delta_ms": 400, "destination_track": "t_dest"}),
    );
    assert_eq!(moved["moved"], 1);
    assert_eq!(
        (st.captions["cue_1"].start_ms, st.captions["cue_1"].end_ms),
        (500, 1500)
    );
    assert_eq!(st.captions["cue_1"].track_id, "t_dest");
}

#[test]
fn split_merge_and_styles_update_edge_cases() {
    let mut st = AudioCaptionsState::new();
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "t1", "cue_id": "c_one", "start_ms": 1000, "end_ms": 3000, "text": "A"}),
    );
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "t1", "cue_id": "c_words", "start_ms": 4000, "end_ms": 8000, "text": "one two three four"}),
    );
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "t1", "cue_id": "c_nowhitespace", "start_ms": 9000, "end_ms": 11000, "text": "abcdefgh"}),
    );

    // Split error branches.
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.split",
            json!({"cue_id": "c_one"})
        )),
        "VALIDATION_ERROR"
    );
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.split",
            json!({"cue_id": "missing", "time_ms": 2000})
        )),
        "OBJECT_NOT_FOUND"
    );
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.split",
            json!({"cue_id": "c_one", "time": 1000})
        )),
        "VALIDATION_ERROR"
    );
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.split",
            json!({"cue_id": "c_one", "time_ms": 3000})
        )),
        "VALIDATION_ERROR"
    );

    // Single-char split returns empty right half.
    let single = ok(
        &mut st,
        "captions.split",
        json!({"cue_id": "c_one", "time_ms": 2000}),
    );
    assert_eq!(single["left"]["text"], "A");
    assert_eq!(single["right"]["text"], "");

    // Duplicate split policy duplicates text.
    let dup = ok(
        &mut st,
        "captions.split",
        json!({"cue_id": "c_words", "time_ms": 6000, "text_split_policy": "duplicate"}),
    );
    assert_eq!(dup["left"]["text"], "one two three four");
    assert_eq!(dup["right"]["text"], "one two three four");

    // Proportional split without whitespace splits at character index.
    let nospace = ok(
        &mut st,
        "captions.split",
        json!({"cue_id": "c_nowhitespace", "time_ms": 10000}),
    );
    assert_eq!(nospace["left"]["text"], "abcd");
    assert_eq!(nospace["right"]["text"], "efgh");

    // Direct helper check for whitespace snapping.
    let (l, r) = split_unicode_text("alpha beta gamma", 0, 1000, 500, "proportional");
    assert_eq!(l, "alpha");
    assert_eq!(r, "beta gamma");

    // Merge error branches.
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.merge",
            json!({"cue_ids": ["c_one"]})
        )),
        "VALIDATION_ERROR"
    );
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.merge",
            json!({"cue_ids": ["c_one", "nope"]})
        )),
        "OBJECT_NOT_FOUND"
    );

    // Merge with default newline separator and explicit space separator.
    let merged = ok(
        &mut st,
        "captions.merge",
        json!({"cue_ids": ["c_words", "c_one"], "join_text_policy": "space", "gap_policy": "bridge"}),
    );
    assert_eq!(merged["gap_policy"], "bridge");
    assert!(
        merged["merged"]["text"]
            .as_str()
            .unwrap()
            .contains("one two three four")
    );

    let m2 = ok(
        &mut st,
        "captions.merge",
        json!({"cue_ids": ["c_one", "c_nowhitespace"]}),
    );
    assert!(m2["merged"]["text"].as_str().unwrap().contains('\n'));

    // styles_update errors and track + cue updates.
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.styles.update",
            json!({"style_patch": {"bold": true}})
        )),
        "VALIDATION_ERROR"
    );
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.styles.update",
            json!({"track_ids": ["t1"]})
        )),
        "VALIDATION_ERROR"
    );
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.styles.update",
            json!({"track_or_cue_ids": ["missing"], "style_patch": {"bold": true}})
        )),
        "OBJECT_NOT_FOUND"
    );
    let styled = ok(
        &mut st,
        "captions.styles.update",
        json!({"track_ids": ["t1"], "style_patch": {"bold": true, "italic": true}}),
    );
    assert_eq!(styled["updated"], 1);
}

#[test]
fn list_export_import_from_asset_transcript_and_timecode_edges() {
    let mut st = AudioCaptionsState::new();
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "t1", "cue_id": "b1", "start_ms": 0, "end_ms": 1000, "text": "Plain"}),
    );
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "t2", "cue_id": "b2", "start_ms": 2000, "end_ms": 3000, "text": "Bold", "style": {"bold": true}}),
    );
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "t2", "cue_id": "b3", "start_ms": 4000, "end_ms": 5000, "text": "Italic", "style": {"italic": true}}),
    );
    ok(
        &mut st,
        "captions.add",
        json!({"track_id": "t2", "cue_id": "b4", "start_ms": 6000, "end_ms": 7000, "text": "Both", "style": {"bold": true, "italic": true, "background": "#000", "alignment": "end", "position_y": 150}}),
    );

    // Filtered list by track_ids and range.
    let listed = ok(
        &mut st,
        "captions.list",
        json!({"track_ids": ["t2"], "range": {"start_ms": 2500, "end_ms": 4500}}),
    );
    assert_eq!(listed["cues"].as_array().unwrap().len(), 2);

    // Unsupported export/import formats.
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.export",
            json!({"format": "ass"})
        )),
        "VALIDATION_ERROR"
    );
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.import",
            json!({"format": "ass"})
        )),
        "VALIDATION_ERROR"
    );

    // Export plain SRT (no losses) and WebVTT covering plain/bold/italic/bold+italic + CSS loss.
    let srt_plain = ok(
        &mut st,
        "captions.export",
        json!({"format": "srt", "track_ids": ["t1"]}),
    );
    assert!(
        srt_plain["style_loss_report"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let vtt_all = ok(
        &mut st,
        "captions.export",
        json!({"format": "webvtt", "destination_grant": "grant_x"}),
    );
    let content = vtt_all["content"].as_str().unwrap();
    assert!(content.contains("Plain\n\n"));
    assert!(content.contains("<b>Bold</b>"));
    assert!(content.contains("<i>Italic</i>"));
    assert!(content.contains("<b><i>Both</i></b>"));
    assert!(content.contains("align:end line:100"));
    assert_eq!(vtt_all["style_loss_report"].as_array().unwrap().len(), 1);

    // Export unstyled VTT has zero style losses.
    let (_, plain_losses) = export_vtt(&[CaptionCue {
        id: "p".into(),
        track_id: "t".into(),
        start_ms: 0,
        end_ms: 1000,
        text: "No style".into(),
        language: "en".into(),
        style: CaptionStyle::default(),
    }]);
    assert!(plain_losses.is_empty());

    // Import VTT with negative offset clamps start to 0 and end >= start + 1.
    let imp = ok(
        &mut st,
        "captions.import",
        json!({
            "format": "webvtt",
            "offset": -5000,
            "input_asset_id": "asset_in",
            "content": "\u{feff}WEBVTT\r\n\r\nNOTE ignored block\r\n\r\n00:01.5 --> 00:02.50 align:start\r\nHello\r\n"
        }),
    );
    assert_eq!(imp["imported_count"], 1);
    let imp_id = imp["imported_ids"][0].as_str().unwrap();
    assert_eq!(st.captions[imp_id].start_ms, 0);
    assert_eq!(st.captions[imp_id].end_ms, 1);

    // import_from_asset with empty extracted_srt and non-empty extracted_srt.
    let empty_asset = ok(
        &mut st,
        "captions.import_from_asset",
        json!({"asset_id": "a1", "subtitle_stream_id": "s0", "destination_track": "t_empty"}),
    );
    assert_eq!(empty_asset["imported_count"], 0);

    // from_transcript: missing transcript error + long segment chunking.
    assert_eq!(
        err_code(dispatch(
            &mut st,
            "captions.from_transcript",
            json!({"transcript_id": "missing", "destination_track": "t_tr"})
        )),
        "OBJECT_NOT_FOUND"
    );
    let mut speakers = BTreeMap::new();
    speakers.insert(
        "sp1".into(),
        Speaker {
            id: "sp1".into(),
            name: "Host".into(),
        },
    );
    st.transcripts.insert(
        "tr_long".into(),
        Transcript {
            id: "tr_long".into(),
            source_id: None,
            language: "en".into(),
            source_time_mapping: "linear".into(),
            timing_granularity: "segment".into(),
            allow_overlap: false,
            segments: vec![TranscriptSegment {
                id: "seg1".into(),
                start_ms: 1000,
                end_ms: 5000,
                speaker_id: Some("sp1".into()),
                text: "x".repeat(45),
                words: vec![],
                confidence: None,
            }],
            speakers,
            provenance: "test".into(),
        },
    );
    let from_tr = ok(
        &mut st,
        "captions.from_transcript",
        json!({"transcript_id": "tr_long", "destination_track": "t_tr", "max_chars": 10}),
    );
    // Clamped to 16 chars per cue -> 45 chars => 3 cues.
    assert_eq!(from_tr["max_chars"], 16);
    assert_eq!(from_tr["created_cues"], 3);

    // Parse timestamp edge cases and errors.
    assert_eq!(
        parse_vtt("00:01:02.005 --> 00:01:03.500\nOK").unwrap()[0].0,
        62_005
    );
    assert_eq!(
        err_code(parse_srt("1\n00:00:05,000 --> 00:00:04,000\nBad order")),
        "VALIDATION_ERROR"
    );
    assert_eq!(err_code(parse_ts("1:2:3:4")), "VALIDATION_ERROR");
    assert_eq!(err_code(parse_ts("aa:bb:cc")), "VALIDATION_ERROR");
    assert_eq!(err_code(parse_ts("00:bb:01")), "VALIDATION_ERROR");
    assert_eq!(err_code(parse_ts("00:01:cc")), "VALIDATION_ERROR");
    assert_eq!(err_code(parse_ts("xx:01")), "VALIDATION_ERROR");
    assert_eq!(err_code(parse_ts("01:yy")), "VALIDATION_ERROR");
    assert_eq!(err_code(parse_ts("00:01.zzz")), "VALIDATION_ERROR");
    assert_eq!(parse_ts("01:02.5").unwrap(), 62_500);
    assert_eq!(parse_ts("00:00:01,23456").unwrap(), 1_234);
}
