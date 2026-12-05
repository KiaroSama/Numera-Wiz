//! Exercise exact packet framing and caption-clock proof.
use super::*;

fn ledger() -> Ledger {
    Ledger {
        records: ProbeRecords::new(b"{\"packets\":["),
        clocks: [(0, Rational::new(1, 1000).unwrap())].into(),
        normalized_pcm: BTreeMap::new(),
        streams: BTreeMap::new(),
        window: None,
        shift: Rational::ZERO,
    }
}
pub(super) fn records_are_bounded_and_complete() {
    let text = format!(
        r#"{{"packets":[{{"stream_index":0,"pts":-1,"dts":-2,"duration":10,"size":"12","flags":"K__","data_hash":"SHA256:{}","side_data_list":[{{"side_data_type":"a}}b\\\"c"}}]}}]}}"#,
        "a".repeat(64)
    );
    for width in [1, 2, 7, 8192] {
        let mut parser = ledger();
        for chunk in text.as_bytes().chunks(width) {
            parser.feed(chunk).unwrap();
        }
        parser.finish().unwrap();
        assert_eq!(parser.streams[&0].packets, 1);
    }
    let mut parser = ledger();
    parser.feed(b"{\"packets\":[{").unwrap();
    assert!(parser.finish().is_err());
    assert_eq!(
        parser.feed(&vec![b' '; 65536]).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
    let mut parser = ProbeRecords::new(b"{\"packets\":[");
    parser.feed(b"{\"packets\":[{}]}", |_| Ok(())).unwrap();
    parser.finish().unwrap();
    let mut parser = ProbeRecords::new(b"{\"packets\":[");
    assert!(parser.feed(b"{\"packets\":[{},]}", |_| Ok(())).is_err());
    check_complete_presentation();
    let mut parser = ProbeRecords::new(b"{\"frames\":[");
    let recording = br#"{"frames":[{"stream_index":0,"pts":503,"side_data_list":[{"timecodes":[{"value":"01:02:03:04"}]}]}]}"#;
    let mut frames = Vec::new();
    for chunk in recording.chunks(3) {
        parser
            .feed(chunk, |frame| {
                frames.push(frame);
                Ok(())
            })
            .unwrap();
    }
    parser.finish().unwrap();
    assert_eq!(frames[0]["pts"], 503);

    let reviewed = json!({
        "width":1920, "height":1080, "sample_aspect_ratio":"1:1",
        "pix_fmt":"yuv420p", "interlaced_frame":0, "color_range":"tv",
        "color_space":"bt709", "color_primaries":"bt709", "color_transfer":"bt709"
    });
    let layout = crate::avc_export::NvencFrameLayout::from_reviewed(&reviewed).unwrap();
    assert!(layout.matches(&reviewed));
    crate::avc_export::exercise_h264_nvenc_readback();
    crate::avc_export::exercise_cpu_hevc_raster();
    for (field, changed) in [
        ("width", json!(1280)),
        ("height", json!(720)),
        ("sample_aspect_ratio", json!("2:1")),
        ("pix_fmt", json!("yuv420p10le")),
        ("interlaced_frame", json!(1)),
        ("color_range", json!("pc")),
        ("color_space", json!("bt2020nc")),
        ("color_primaries", json!("bt2020")),
        ("color_transfer", json!("smpte2084")),
        ("color_transfer", Value::Null),
    ] {
        let mut altered = reviewed.clone();
        altered[field] = changed;
        assert!(
            !layout.matches(&altered),
            "Changed NVENC frame field {field}"
        );
    }
}

fn check_complete_presentation() {
    let first = packet_clock([Some(0), Some(1), Some(2)]);
    let same = packet_clock([Some(0), Some(1), Some(2)]);
    let shifted = packet_clock([Some(0), Some(1), Some(3)]);
    let missing = packet_clock([Some(0), None, Some(2)]);
    let moved_missing = packet_clock([Some(0), Some(2), None]);
    assert!(first.same_complete_presentation(&same));
    assert!(!first.same_complete_presentation(&shifted));
    assert!(!missing.same_complete_presentation(&moved_missing));
    assert!(!missing.same_complete_presentation(&missing));
    assert!(!first.same_complete_presentation(&moved_missing));
}

fn packet_clock(times: [Option<i64>; 3]) -> StreamDigest {
    let mut ledger = ledger();
    let hash = format!("SHA256:{}", "a".repeat(64));
    for pts in times {
        Ledger::packet(
            &ledger.clocks,
            &ledger.normalized_pcm,
            &mut ledger.streams,
            None,
            Rational::ZERO,
            &json!({
                "stream_index": 0, "pts": pts, "dts": pts, "duration": 1,
                "size": 3, "flags": "K__", "data_hash": hash
            }),
        )
        .unwrap();
    }
    ledger.streams.remove(&0).unwrap()
}

pub(super) fn normalized_pcm_extent_requires_exact_end() {
    let mut source = StreamDigest {
        bytes: 4,
        ..Default::default()
    };
    let mut output = StreamDigest {
        bytes: 4,
        ..Default::default()
    };
    assert!(!source.same_normalized_pcm_extent(&output));
    source.first = Some((Rational::ZERO, false));
    assert!(!source.same_normalized_pcm_extent(&output));
    output.first = Some((Rational::ZERO, true));
    assert!(!source.same_normalized_pcm_extent(&output));
    source.last_end = Some(Rational::new(1, 1000).unwrap());
    output.last_end = Some(Rational::new(1, 500).unwrap());
    assert!(!source.same_normalized_pcm_extent(&output));
    output.last_end = source.last_end;
    assert!(source.same_normalized_pcm_extent(&output));
}
