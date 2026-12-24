//! Unit tests for SubRip/WebVTT caption parsing, formatting, edits, and verification.
use super::*;

const PROJECT_ID: &str = "11111111-1111-4111-8111-111111111111";
const SEQ_ID: &str = "22222222-2222-4222-8222-222222222222";

fn sample_export_input() -> ExportInput {
    ExportInput {
        sequence_id: EntityId::parse(SEQ_ID).unwrap(),
        revision: Revision(3),
    }
}

fn target(number: u16, start_ms: u32, end_ms: u32) -> CueTarget {
    CueTarget {
        number,
        start_ms,
        end_ms,
    }
}

#[test]
fn language_tag_validation_accepts_bcp47_subset_and_rejects_malformed() {
    for valid in ["en", "fa-IR", "und", "zh-Hant-HK", "abcdefgh-12345678"] {
        validate_language(valid).unwrap_or_else(|err| panic!("{valid} failed: {err:?}"));
    }
    for invalid_tag in [
        "",
        "e",
        "abcdefghi",
        "1en",
        "en-",
        "en-123456789",
        "en-US!",
        "en_US",
        "aa-bbbbbbbb-cccccccc-dddddddd-eeeeeeee",
    ] {
        assert_eq!(
            validate_language(invalid_tag).unwrap_err().code,
            "VALIDATION_ERROR",
            "expected error for {invalid_tag:?}"
        );
    }
}

#[test]
fn clock_parsing_and_formatting_roundtrip_and_reject_invalid() {
    for (text, ms) in [
        ("00:00:00,000", 0),
        ("00:01:02,003", 62_003),
        ("99:59:59,999", MAX_TIME_MS),
        ("  01:02:03,456  ", 3_723_456),
    ] {
        assert_eq!(parse_clock(text).unwrap(), ms);
    }
    assert_eq!(format_clock(0), "00:00:00,000");
    assert_eq!(format_clock(3_723_456), "01:02:03,456");
    assert_eq!(format_clock(MAX_TIME_MS), "99:59:59,999");

    for bad in [
        "",
        "0:00:00,000",
        "00:0:00,000",
        "00:00:0,000",
        "00:00:00,00",
        "00:00:00,0000",
        "00:00:00.000",
        "00:60:00,000",
        "00:00:60,000",
        "00:00:00,000:00",
        "aa:00:00,000",
    ] {
        assert_eq!(
            parse_clock(bad).unwrap_err().code,
            "VALIDATION_ERROR",
            "bad: {bad:?}"
        );
    }
}

#[test]
fn parse_srt_handles_bom_crlf_persian_unicode_and_renumbering() {
    let raw = "\u{feff}5\r\n00:00:01,000 --> 00:00:02,500\r\nسلام دنیا\r\nخط دوم با\tتب\r\n\r\n99\r\n00:00:03,000 --> 00:00:04,250\r\n۱۲۳۴۵ — «تست»\r\n";
    let track = parse_srt("fa-IR", raw).unwrap();
    assert_eq!(track.language, "fa-IR");
    assert_eq!(track.cues.len(), 2);
    assert_eq!(track.cues[0].start_ms, 1000);
    assert_eq!(track.cues[0].end_ms, 2500);
    assert_eq!(track.cues[0].text, "سلام دنیا\nخط دوم با\tتب");
    assert_eq!(track.cues[1].text, "۱۲۳۴۵ — «تست»");

    let canonical = track.document().unwrap();
    assert!(canonical.starts_with("1\n00:00:01,000 --> 00:00:02,500\n"));
    assert!(canonical.contains("\n\n2\n00:00:03,000 --> 00:00:04,250\n"));
    assert_eq!(parse_srt("fa-IR", &canonical).unwrap(), track);

    // Empty track is valid and produces an empty canonical document.
    let empty = parse_srt("und", "  \n\n").unwrap_err();
    assert_eq!(empty.code, "VALIDATION_ERROR");
    let blank = parse_srt("und", "\n\n").unwrap();
    assert!(blank.cues.is_empty());
    assert_eq!(blank.document().unwrap(), "");
}

#[test]
fn parse_srt_and_validate_reject_bounds_and_malformed_cues() {
    // Bare CR rejected.
    assert_eq!(
        parse_srt("en", "1\r00:00:00,000 --> 00:00:01,000\rHi\r")
            .unwrap_err()
            .code,
        "VALIDATION_ERROR"
    );
    // Input > MAX_BYTES rejected.
    assert_eq!(
        parse_srt("en", &"a".repeat(MAX_BYTES + 1))
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    // Invalid cue numbers, missing arrow, unordered starts, zero duration, empty/control text.
    for doc in [
        "0\n00:00:00,000 --> 00:00:01,000\nZero\n",
        "abc\n00:00:00,000 --> 00:00:01,000\nAlpha\n",
        "1\n00:00:00,000 00:00:01,000\nNo arrow\n",
        "1\n00:00:02,000 --> 00:00:03,000\nFirst\n\n2\n00:00:01,000 --> 00:00:02,000\nBackwards\n",
        "1\n00:00:01,000 --> 00:00:01,000\nEqual\n",
        "1\n00:00:01,000 --> 00:00:02,000\n   \n",
        "1\n00:00:01,000 --> 00:00:02,000\nBad\x07ctrl\n",
    ] {
        assert_eq!(
            parse_srt("en", doc).unwrap_err().code,
            "VALIDATION_ERROR",
            "doc: {doc:?}"
        );
    }

    // More than MAX_CUES rejected.
    let mut too_many = String::new();
    for i in 0..=MAX_CUES {
        let s = i as u32;
        too_many.push_str(&format!(
            "{}\n{} --> {}\nx\n\n",
            i + 1,
            format_clock(s * 100),
            format_clock(s * 100 + 50)
        ));
    }
    assert_eq!(
        parse_srt("en", &too_many).unwrap_err().code,
        "RESOURCE_LIMIT"
    );

    // Direct track validation: blank internal line, trailing newline, over MAX_TIME_MS, text_bytes > MAX_BYTES.
    let blank_line = CaptionTrack {
        language: "en".into(),
        cues: vec![Cue {
            start_ms: 0,
            end_ms: 1000,
            text: "a\n\nb".into(),
        }],
    };
    assert_eq!(blank_line.validate().unwrap_err().code, "VALIDATION_ERROR");

    let trailing_nl = CaptionTrack {
        language: "en".into(),
        cues: vec![Cue {
            start_ms: 0,
            end_ms: 1000,
            text: "hello\n".into(),
        }],
    };
    assert_eq!(trailing_nl.validate().unwrap_err().code, "VALIDATION_ERROR");

    let over_time = CaptionTrack {
        language: "en".into(),
        cues: vec![Cue {
            start_ms: 0,
            end_ms: MAX_TIME_MS + 1,
            text: "late".into(),
        }],
    };
    assert_eq!(over_time.validate().unwrap_err().code, "VALIDATION_ERROR");

    let over_text = CaptionTrack {
        language: "en".into(),
        cues: vec![Cue {
            start_ms: 0,
            end_ms: 1000,
            text: "x".repeat(MAX_BYTES + 1),
        }],
    };
    assert_eq!(over_text.validate().unwrap_err().code, "RESOURCE_LIMIT");

    // Text fits under MAX_BYTES, but canonical SRT header/timestamps push document() past MAX_BYTES.
    let header_overflow = CaptionTrack {
        language: "en".into(),
        cues: vec![Cue {
            start_ms: 0,
            end_ms: 1000,
            text: "x".repeat(MAX_BYTES - 10),
        }],
    };
    assert!(header_overflow.validate().is_ok());
    assert_eq!(
        header_overflow.document().unwrap_err().code,
        "RESOURCE_LIMIT"
    );
}

#[test]
fn caption_edits_cover_split_retime_merge_remove_and_move() {
    let base = parse_srt(
        "en",
        "1\n00:00:01,000 --> 00:00:03,000\nOne\n\n2\n00:00:03,000 --> 00:00:05,000\nTwo\n\n3\n00:00:06,000 --> 00:00:08,000\nThree\n",
    )
    .unwrap();

    // Split valid and boundary errors.
    let mut split_track = base.clone();
    split_track
        .split(&target(1, 1000, 3000), 2000, TextSplitPolicy::Duplicate)
        .unwrap();
    assert_eq!(split_track.cues.len(), 4);
    assert_eq!(
        (split_track.cues[0].end_ms, split_track.cues[1].start_ms),
        (2000, 2000)
    );
    assert_eq!(split_track.cues[1].text, "One");
    assert_eq!(
        split_track
            .split(&target(1, 1000, 2000), 1000, TextSplitPolicy::Duplicate)
            .unwrap_err()
            .code,
        "VALIDATION_ERROR"
    );
    assert_eq!(
        split_track
            .split(&target(1, 1000, 2000), 2000, TextSplitPolicy::Duplicate)
            .unwrap_err()
            .code,
        "VALIDATION_ERROR"
    );
    assert_eq!(
        split_track
            .split(&target(0, 1000, 2000), 1500, TextSplitPolicy::Duplicate)
            .unwrap_err()
            .code,
        "VALIDATION_ERROR"
    );
    assert_eq!(
        split_track
            .split(&target(1, 1000, 9999), 1500, TextSplitPolicy::Duplicate)
            .unwrap_err()
            .code,
        "STALE_CAPTION_CUE"
    );

    // Retime resorts cues and rejects invalid intervals.
    let mut retime_track = base.clone();
    retime_track
        .retime(&target(1, 1000, 3000), 9000, 9500)
        .unwrap();
    assert_eq!(retime_track.cues[2].text, "One");
    assert_eq!(
        retime_track
            .retime(&target(3, 9000, 9500), 9500, 9500)
            .unwrap_err()
            .code,
        "VALIDATION_ERROR"
    );
    assert_eq!(
        retime_track
            .retime(&target(3, 9000, 9500), 9000, MAX_TIME_MS + 1)
            .unwrap_err()
            .code,
        "VALIDATION_ERROR"
    );

    // Merge contiguous (Newline + Space), gap rejection vs IncludeGaps, overlap & bad selection.
    let mut merge_nl = base.clone();
    merge_nl
        .merge(&MergeInput {
            sequence_id: EntityId::parse(SEQ_ID).unwrap(),
            cues: vec![target(1, 1000, 3000), target(2, 3000, 5000)],
            join_text_policy: JoinTextPolicy::Newline,
            gap_policy: GapPolicy::RequireContiguous,
        })
        .unwrap();
    assert_eq!(merge_nl.cues[0].text, "One\nTwo");
    assert_eq!(merge_nl.cues[0].end_ms, 5000);

    let gap_err = merge_nl
        .merge(&MergeInput {
            sequence_id: EntityId::parse(SEQ_ID).unwrap(),
            cues: vec![target(1, 1000, 5000), target(2, 6000, 8000)],
            join_text_policy: JoinTextPolicy::Space,
            gap_policy: GapPolicy::RequireContiguous,
        })
        .unwrap_err();
    assert_eq!(gap_err.code, "CAPTION_GAP_REQUIRES_POLICY");

    merge_nl
        .merge(&MergeInput {
            sequence_id: EntityId::parse(SEQ_ID).unwrap(),
            cues: vec![target(1, 1000, 5000), target(2, 6000, 8000)],
            join_text_policy: JoinTextPolicy::Space,
            gap_policy: GapPolicy::IncludeGaps,
        })
        .unwrap();
    assert_eq!(merge_nl.cues[0].text, "One\nTwo Three");

    // Non-consecutive, < 2 cues, and overlapping merge rejected.
    let seq = EntityId::parse(SEQ_ID).unwrap();
    assert!(
        base.clone()
            .merge(&MergeInput {
                sequence_id: seq.clone(),
                cues: vec![target(1, 1000, 3000)],
                join_text_policy: JoinTextPolicy::Space,
                gap_policy: GapPolicy::IncludeGaps,
            })
            .is_err()
    );
    assert!(
        base.clone()
            .merge(&MergeInput {
                sequence_id: seq.clone(),
                cues: vec![target(1, 1000, 3000), target(3, 6000, 8000)],
                join_text_policy: JoinTextPolicy::Space,
                gap_policy: GapPolicy::IncludeGaps,
            })
            .is_err()
    );
    let mut overlap = CaptionTrack {
        language: "en".into(),
        cues: vec![
            Cue {
                start_ms: 0,
                end_ms: 2000,
                text: "A".into(),
            },
            Cue {
                start_ms: 1500,
                end_ms: 3000,
                text: "B".into(),
            },
        ],
    };
    assert!(
        overlap
            .merge(&MergeInput {
                sequence_id: seq,
                cues: vec![target(1, 0, 2000), target(2, 1500, 3000)],
                join_text_policy: JoinTextPolicy::Space,
                gap_policy: GapPolicy::IncludeGaps,
            })
            .is_err()
    );

    // Remove multiple cues + reject empty and duplicate targets.
    let mut rem = base.clone();
    rem.remove(&[target(1, 1000, 3000), target(3, 6000, 8000)])
        .unwrap();
    assert_eq!(rem.cues.len(), 1);
    assert_eq!(rem.cues[0].text, "Two");
    assert!(rem.remove(&[]).is_err());
    assert!(
        rem.remove(&[target(1, 3000, 5000), target(1, 3000, 5000)])
            .is_err()
    );

    // Move positive/negative + zero/underflow/overflow rejection.
    let mut mov = base.clone();
    mov.move_cues(&[target(3, 6000, 8000)], -5500).unwrap();
    assert_eq!(mov.cues[0].text, "Three");
    assert_eq!((mov.cues[0].start_ms, mov.cues[0].end_ms), (500, 2500));
    assert_eq!(
        mov.move_cues(&[target(1, 500, 2500)], 0).unwrap_err().code,
        "VALIDATION_ERROR"
    );
    assert_eq!(
        mov.move_cues(&[target(1, 500, 2500)], -600)
            .unwrap_err()
            .code,
        "VALIDATION_ERROR"
    );
    assert_eq!(
        mov.move_cues(&[target(1, 500, 2500)], MAX_TIME_MS as i32)
            .unwrap_err()
            .code,
        "VALIDATION_ERROR"
    );
}

#[test]
fn sidecar_srt_and_webvtt_verify_and_detect_tampering() {
    let track = CaptionTrack {
        language: "fa-IR".into(),
        cues: vec![
            Cue {
                start_ms: 0,
                end_ms: 1500,
                text: "a < b & c > d".into(),
            },
            Cue {
                start_ms: 2000,
                end_ms: 3250,
                text: "زیرنویس فارسی".into(),
            },
        ],
    };
    let pid = ProjectId::parse(PROJECT_ID).unwrap();

    // SRT sidecar ok + tampering detections.
    let srt = Sidecar::from_track(pid.clone(), sample_export_input(), &track).unwrap();
    srt.verify().unwrap();
    let mut bad_count = srt.clone();
    bad_count.cue_count += 1;
    assert_eq!(bad_count.verify().unwrap_err().code, "ARTIFACT_CHANGED");
    let mut bad_hash = srt.clone();
    bad_hash.document_sha256 = "00".repeat(32);
    assert_eq!(bad_hash.verify().unwrap_err().code, "ARTIFACT_CHANGED");
    let mut non_canonical = srt;
    non_canonical.document = non_canonical.document.replace("\n", "\r\n");
    non_canonical.document_sha256 = hash(non_canonical.document.as_bytes());
    assert_eq!(non_canonical.verify().unwrap_err().code, "ARTIFACT_CHANGED");

    // WebVTT escaping, empty track, verify_vtt ok, and tamper/malformed detections.
    let empty_vtt =
        Sidecar::from_vtt_track(pid.clone(), sample_export_input(), &CaptionTrack::default())
            .unwrap();
    assert_eq!(empty_vtt.document, "WEBVTT\n\n");
    empty_vtt.verify_vtt().unwrap();

    let vtt = Sidecar::from_vtt_track(pid, sample_export_input(), &track).unwrap();
    assert!(
        vtt.document
            .starts_with("WEBVTT\n\n00:00:00.000 --> 00:00:01.500\n")
    );
    assert!(vtt.document.contains("a &lt; b &amp; c &gt; d"));
    assert!(vtt.document.contains("زیرنویس فارسی"));
    vtt.verify_vtt().unwrap();

    for tampered_doc in [
        "WRONG\n\n".to_owned(),
        "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nNoDoubleNewline\n".to_owned(),
        "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\n\n".to_owned(),
        "WEBVTT\n\n00:00:00.000 00:00:01.000\nNoArrow\n\n".to_owned(),
        "WEBVTT\n\n99:99:99.000 --> 99:99:99.500\nBadClock\n\n".to_owned(),
        "a".repeat(65 * 1024),
    ] {
        let mut bad = vtt.clone();
        bad.document = tampered_doc;
        bad.document_sha256 = hash(bad.document.as_bytes());
        assert_eq!(bad.verify_vtt().unwrap_err().code, "ARTIFACT_CHANGED");
    }

    let mut bad_vtt_count = vtt.clone();
    bad_vtt_count.cue_count = 99;
    assert_eq!(
        bad_vtt_count.verify_vtt().unwrap_err().code,
        "ARTIFACT_CHANGED"
    );
    let mut bad_vtt_sha = vtt;
    bad_vtt_sha.document_sha256 = "ff".repeat(32);
    assert_eq!(
        bad_vtt_sha.verify_vtt().unwrap_err().code,
        "ARTIFACT_CHANGED"
    );
}
