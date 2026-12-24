//! Unit tests for `browser_preview`, `browser_preview::stream`, and `mixed_ffmpeg::held_preview`.
use super::browser_preview::{
    BrowserMp4Part, BrowserSegment, append_browser_audio, append_browser_output, browser_mp4_stream,
};
use super::mixed_ffmpeg::{MixedProcessLimits, NativePreviewOutput};
use super::normalized_pair::presentation::NativePreviewProfile;
use crate::Engine;
use nw_domain::{
    media::{AudioLayout, MediaSettings, MixedCapture},
    mux::{Stream, StreamKind},
    preview::{MAX_SOURCE_SEGMENT_BYTES, MAX_SOURCE_SEGMENT_FRAGMENTS, ProgramPreviewResolution},
    projects::{EntityId, ProjectId, Revision},
    records::{Asset, FileIdentity, MediaProbe},
    time::{Rational, TimeRange},
};
use nw_platform::{
    files::{DirectoryStamp, SourceStamp},
    process::{AsyncChunkSink, SinkFuture},
};
use serde_json::json;
use std::{collections::BTreeMap, time::Duration};
use tokio_util::sync::CancellationToken;

fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let total = u32::try_from(8 + payload.len()).unwrap();
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn mp4_ext_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let total = u64::try_from(16 + payload.len()).unwrap();
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn desc(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag, payload.len() as u8];
    out.extend_from_slice(payload);
    out
}

fn trak_with_stsd(stsd: &[u8]) -> Vec<u8> {
    let stbl = mp4_box(b"stbl", &mp4_box(b"stsd", stsd));
    mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"minf", &stbl)))
}

fn avc_track(width: u16, height: u16, profile: u8, level: u8) -> Vec<u8> {
    let avcc = [1u8, profile, 0xC0, level, 0xFF, 0xE0, 0x00];
    let mut entry = vec![0u8; 78];
    entry[24..26].copy_from_slice(&width.to_be_bytes());
    entry[26..28].copy_from_slice(&height.to_be_bytes());
    entry.extend_from_slice(&mp4_box(b"avcC", &avcc));
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend_from_slice(&mp4_box(b"avc1", &entry));
    trak_with_stsd(&stsd)
}

fn aac_track(elst_payload: &[u8], object_type: &[u8; 2], asc: &[u8; 2]) -> Vec<u8> {
    let asc_desc = desc(0x05, asc);
    let mut dcd = vec![object_type[0], object_type[1]];
    dcd.extend_from_slice(&[0u8; 11]);
    dcd.extend_from_slice(&asc_desc);
    let mut es = vec![0x00, 0x02, 0x00];
    es.extend_from_slice(&desc(0x04, &dcd));
    let mut esds = vec![0, 0, 0, 0];
    esds.extend_from_slice(&desc(0x03, &es));
    let mut entry = vec![0u8; 28];
    entry.extend_from_slice(&mp4_box(b"esds", &esds));
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend_from_slice(&mp4_box(b"mp4a", &entry));
    let mut body = mp4_box(
        b"mdia",
        &mp4_box(b"minf", &mp4_box(b"stbl", &mp4_box(b"stsd", &stsd))),
    );
    body.extend_from_slice(&mp4_box(b"edts", &mp4_box(b"elst", elst_payload)));
    mp4_box(b"trak", &body)
}

const VALID_ELST: [u8; 20] = [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 4, 0, 0, 1, 0, 0];

fn valid_init(width: u16, height: u16, with_audio: bool) -> (Vec<u8>, Vec<u8>) {
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isomiso6");
    let mut moov_body = mp4_box(b"mvex", &[]);
    moov_body.extend_from_slice(&avc_track(width, height, 66, 30));
    if with_audio {
        moov_body.extend_from_slice(&aac_track(&VALID_ELST, &[0x40, 0x15], &[0x11, 0x90]));
    }
    let moov = mp4_box(b"moov", &moov_body);
    (ftyp, moov)
}

fn valid_fragment(ordinal: u32, payload: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut mfhd = vec![0u8; 8];
    mfhd[4..8].copy_from_slice(&ordinal.to_be_bytes());
    (
        mp4_box(b"moof", &mp4_box(b"mfhd", &mfhd)),
        mp4_box(b"mdat", payload),
    )
}

fn build_segment(width: u16, height: u16, with_audio: bool, count: u32) -> Vec<u8> {
    let (ftyp, moov) = valid_init(width, height, with_audio);
    let mut out = ftyp;
    out.extend_from_slice(&moov);
    for ordinal in 1..=count {
        let (moof, mdat) = valid_fragment(ordinal, b"frame-data");
        out.extend_from_slice(&moof);
        out.extend_from_slice(&mdat);
    }
    out
}

fn test_engine() -> Engine {
    let unused = FileIdentity {
        path: "/nonexistent/ffmpeg".into(),
        bytes: "1".into(),
        sha256: "bb".repeat(32),
    };
    Engine {
        ffmpeg: unused.clone(),
        ffprobe: unused,
        process_budget: Default::default(),
        component_capabilities: Default::default(),
        gpu: Default::default(),
    }
}

fn sample_asset(
    video_detail: serde_json::Value,
    audio_detail: Option<(StreamKind, serde_json::Value)>,
) -> Asset {
    let mut streams = vec![Stream {
        index: 0,
        kind: StreamKind::Video,
        codec: "h264".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    }];
    let mut stream_details = BTreeMap::new();
    stream_details.insert(0, video_detail);
    if let Some((kind, detail)) = audio_detail {
        streams.push(Stream {
            index: 1,
            kind,
            codec: "aac".into(),
            tags: Default::default(),
            dispositions: Default::default(),
        });
        stream_details.insert(1, detail);
    }
    Asset {
        source_object: None,
        display_name: "clip.mp4".into(),
        id: "asset-1".into(),
        creator: "test".into(),
        identity: FileIdentity {
            path: "/nonexistent/clip.mp4".into(),
            bytes: "10".into(),
            sha256: "aa".repeat(32),
        },
        probe: MediaProbe {
            probe_timeout: None,
            streams,
            stream_details,
            format: "mov,mp4".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: "unit".into(),
        },
    }
}

fn sample_capture(start_s: i64, end_s: i64, width: u32, height: u32, fps: i64) -> MixedCapture {
    MixedCapture {
        project_id: ProjectId::parse("11111111-1111-4111-8111-111111111111").unwrap(),
        project_revision: Revision(1),
        sequence_id: EntityId::parse("22222222-2222-4222-8222-222222222222").unwrap(),
        range: TimeRange {
            start: Rational::new(start_s, 1).unwrap(),
            end: Rational::new(end_s, 1).unwrap(),
        },
        settings: MediaSettings {
            width,
            height,
            frame_rate: Rational::new(fps, 1).unwrap(),
            sample_rate: 48_000,
            audio_layout: AudioLayout::Stereo,
        },
        header_sha256: "00".repeat(32),
        header_bytes: 0,
        facts: vec![],
        tracks: vec![],
        composition: None,
    }
}

struct DiscardSink;

impl AsyncChunkSink for DiscardSink {
    fn write<'a>(&'a mut self, _bytes: &'a [u8]) -> SinkFuture<'a> {
        Box::pin(async { Ok(()) })
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(async { Ok(()) })
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn browser_segment_verifies_video_only_audio_and_program_rasters() {
    let video_only = BrowserSegment::verify(build_segment(320, 180, false, 2), false).unwrap();
    assert_eq!(video_only.mime_type, "video/mp4; codecs=\"avc1.42C01E\"");
    assert_eq!(video_only.fragments.len(), 2);
    assert!(video_only.initialization.start == 0 && !video_only.initialization.is_empty());

    let compact = BrowserSegment::verify_program(
        build_segment(320, 180, true, 1),
        ProgramPreviewResolution::Compact,
    )
    .unwrap();
    assert_eq!(
        compact.mime_type,
        "video/mp4; codecs=\"avc1.42C01E, mp4a.40.2\""
    );

    let hd = BrowserSegment::verify_program(
        build_segment(1280, 720, true, 1),
        ProgramPreviewResolution::Hd720p,
    )
    .unwrap();
    assert_eq!(hd.fragments.len(), 1);

    // Extended 64-bit box header works inside take_box.
    let mut ext = mp4_ext_box(b"ftyp", b"isom\0\0\x02\0isomiso6");
    let (_, moov) = valid_init(320, 180, false);
    let (moof, mdat) = valid_fragment(1, b"ok");
    ext.extend_from_slice(&moov);
    ext.extend_from_slice(&moof);
    ext.extend_from_slice(&mdat);
    assert!(BrowserSegment::verify(ext, false).is_ok());
}

#[test]
fn browser_segment_rejects_box_header_and_fragment_errors() {
    assert_eq!(
        BrowserSegment::verify(vec![0; MAX_SOURCE_SEGMENT_BYTES + 1], false)
            .err()
            .expect("expected error")
            .code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(
        BrowserSegment::verify(vec![1, 2, 3], false)
            .err()
            .expect("expected error")
            .code,
        "INVALID_BROWSER_PREVIEW"
    );
    assert!(BrowserSegment::verify(vec![0, 0, 0, 0, b'f', b't', b'y', b'p'], false).is_err());
    assert!(BrowserSegment::verify(vec![0, 0, 0, 1, b'f', b't', b'y', b'p', 0, 0], false).is_err());
    assert!(BrowserSegment::verify(vec![0, 0, 0, 4, b'f', b't', b'y', b'p'], false).is_err());
    assert!(BrowserSegment::verify(vec![0, 0, 0, 99, b'f', b't', b'y', b'p'], false).is_err());

    let (ftyp, moov) = valid_init(320, 180, false);
    assert!(BrowserSegment::verify(ftyp.clone(), false).is_err());
    let mut no_frags = ftyp.clone();
    no_frags.extend_from_slice(&moov);
    assert!(BrowserSegment::verify(no_frags, false).is_err());

    // Wrong init order / short ftyp / missing mvex / oversized init.
    let mut wrong_init = moov.clone();
    wrong_init.extend_from_slice(&ftyp);
    assert!(BrowserSegment::verify(wrong_init, false).is_err());
    let mut short_ftyp = mp4_box(b"ftyp", b"isom");
    short_ftyp.extend_from_slice(&moov);
    assert!(BrowserSegment::verify(short_ftyp, false).is_err());
    let mut no_mvex = ftyp.clone();
    no_mvex.extend_from_slice(&mp4_box(b"moov", &avc_track(320, 180, 66, 30)));
    assert!(BrowserSegment::verify(no_mvex, false).is_err());
    let mut huge_init = mp4_box(b"ftyp", &vec![0u8; 64 * 1024 + 16]);
    huge_init.extend_from_slice(&moov);
    assert!(BrowserSegment::verify(huge_init, false).is_err());

    // Too many fragments.
    let too_many = build_segment(320, 180, false, (MAX_SOURCE_SEGMENT_FRAGMENTS + 1) as u32);
    assert!(BrowserSegment::verify(too_many, false).is_err());

    // Fragment payload missing, empty mdat, bad mfhd ordinal.
    let mut missing_mdat = ftyp.clone();
    missing_mdat.extend_from_slice(&moov);
    missing_mdat.extend_from_slice(&valid_fragment(1, b"x").0);
    assert!(BrowserSegment::verify(missing_mdat, false).is_err());
    let mut empty_mdat = ftyp.clone();
    empty_mdat.extend_from_slice(&moov);
    let (m1, d1) = valid_fragment(1, b"");
    empty_mdat.extend_from_slice(&m1);
    empty_mdat.extend_from_slice(&d1);
    assert!(BrowserSegment::verify(empty_mdat, false).is_err());
    let mut bad_ord = ftyp;
    bad_ord.extend_from_slice(&moov);
    let (m2, d2) = valid_fragment(2, b"x");
    bad_ord.extend_from_slice(&m2);
    bad_ord.extend_from_slice(&d2);
    assert!(BrowserSegment::verify(bad_ord, false).is_err());
}

#[test]
fn browser_segment_rejects_codec_raster_and_aac_descriptor_violations() {
    // Wrong raster for verify_program.
    assert!(
        BrowserSegment::verify_program(
            build_segment(640, 360, true, 1),
            ProgramPreviewResolution::Compact,
        )
        .is_err()
    );
    // Unexpected audio when sound_expected = false.
    assert!(BrowserSegment::verify(build_segment(320, 180, true, 1), false).is_err());
    // Missing expected audio.
    assert!(BrowserSegment::verify(build_segment(320, 180, false, 1), true).is_err());

    let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isomiso6");
    let (moof, mdat) = valid_fragment(1, b"x");
    let wrap = |moov_body: Vec<u8>, sound: bool| {
        let mut buf = ftyp.clone();
        buf.extend_from_slice(&mp4_box(b"moov", &moov_body));
        buf.extend_from_slice(&moof);
        buf.extend_from_slice(&mdat);
        BrowserSegment::verify(buf, sound)
    };

    // No video track.
    assert!(wrap(mp4_box(b"mvex", &[]), false).is_err());
    // Disallowed AVC profile (High=100) and level (>31).
    let mut bad_prof = mp4_box(b"mvex", &[]);
    bad_prof.extend_from_slice(&avc_track(320, 180, 100, 30));
    assert!(wrap(bad_prof, false).is_err());
    let mut bad_lvl = mp4_box(b"mvex", &[]);
    bad_lvl.extend_from_slice(&avc_track(320, 180, 66, 40));
    assert!(wrap(bad_lvl, false).is_err());
    // Duplicate mvex child box.
    let mut dup_mvex = mp4_box(b"mvex", &[]);
    dup_mvex.extend_from_slice(&mp4_box(b"mvex", &[]));
    dup_mvex.extend_from_slice(&avc_track(320, 180, 66, 30));
    assert!(wrap(dup_mvex, false).is_err());
    // Duplicate video track.
    let mut dup_vid = mp4_box(b"mvex", &[]);
    dup_vid.extend_from_slice(&avc_track(320, 180, 66, 30));
    dup_vid.extend_from_slice(&avc_track(320, 180, 66, 30));
    assert!(wrap(dup_vid, false).is_err());

    // Bad AAC object type, bad AudioSpecificConfig, bad priming edit.
    for bad_aac in [
        aac_track(&VALID_ELST, &[0x6B, 0x15], &[0x11, 0x90]),
        aac_track(&VALID_ELST, &[0x40, 0x15], &[0x12, 0x10]),
        aac_track(&[0u8; 20], &[0x40, 0x15], &[0x11, 0x90]),
    ] {
        let mut body = mp4_box(b"mvex", &[]);
        body.extend_from_slice(&avc_track(320, 180, 66, 30));
        body.extend_from_slice(&bad_aac);
        assert!(wrap(body, true).is_err());
    }
    // Truncated descriptor and >4 continuation bytes.
    let esds_bad = vec![0, 0, 0, 0, 0x03, 0x80, 0x80, 0x80, 0x80, 0x01];
    let mut entry = vec![0u8; 28];
    entry.extend_from_slice(&mp4_box(b"esds", &esds_bad));
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend_from_slice(&mp4_box(b"mp4a", &entry));
    let bad_trak = trak_with_stsd(&stsd);
    let mut body = mp4_box(b"mvex", &[]);
    body.extend_from_slice(&avc_track(320, 180, 66, 30));
    body.extend_from_slice(&bad_trak);
    assert!(wrap(body, true).is_err());
    // Trailing bytes after sample entry.
    let mut bad_stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    bad_stsd.extend_from_slice(&mp4_box(b"avc1", &[0u8; 80]));
    bad_stsd.push(0xFF);
    let bad_vtrak = trak_with_stsd(&bad_stsd);
    let mut body2 = mp4_box(b"mvex", &[]);
    body2.extend_from_slice(&bad_vtrak);
    assert!(wrap(body2, false).is_err());
}

#[test]
fn browser_mp4_stream_splits_chunks_and_rejects_malformed_ingress() {
    block_on(async {
        let data = build_segment(320, 180, true, 1);
        let (mut sink, mut rx) = browser_mp4_stream(ProgramPreviewResolution::Compact);
        let writer = tokio::spawn(async move {
            for chunk in data.chunks(17) {
                sink.write(chunk).await.unwrap();
            }
            sink.finish().await.unwrap();
        });
        match rx.recv().await.unwrap() {
            BrowserMp4Part::Initialization { mime_type, bytes } => {
                assert_eq!(mime_type, "video/mp4; codecs=\"avc1.42C01E, mp4a.40.2\"");
                assert!(!bytes.is_empty());
            }
            _ => panic!("expected initialization part"),
        }
        match rx.recv().await.unwrap() {
            BrowserMp4Part::Fragment(bytes) => assert!(!bytes.is_empty()),
            _ => panic!("expected fragment part"),
        }
        writer.await.unwrap();

        // Finish before any data.
        let (mut sink, _rx) = browser_mp4_stream(ProgramPreviewResolution::Compact);
        assert!(sink.finish().await.is_err());
        // Chunk over 8192 bytes.
        assert!(sink.write(&vec![0u8; 8193]).await.is_err());
        // Open-ended box.
        assert!(
            sink.write(&[0, 0, 0, 0, b'f', b't', b'y', b'p'])
                .await
                .is_err()
        );
        // Unexpected box kind.
        assert!(sink.write(&mp4_box(b"free", b"abcd")).await.is_err());
        // Wrong box order (moov first).
        let (ftyp, moov) = valid_init(320, 180, true);
        assert!(sink.write(&moov).await.is_err());
        // Box exceeds limit (moof > 64 KiB).
        let mut oversized = (64 * 1024 + 16u32).to_be_bytes().to_vec();
        oversized.extend_from_slice(b"moof");
        assert!(sink.write(&oversized).await.is_err());

        // Receiver dropped triggers CANCELLED when init finishes.
        let (mut sink, rx) = browser_mp4_stream(ProgramPreviewResolution::Compact);
        drop(rx);
        sink.write(&ftyp).await.unwrap();
        assert_eq!(sink.write(&moov).await.unwrap_err().code, "CANCELLED");

        // Extended box waits until 16 bytes arrive.
        let (mut sink, _rx) = browser_mp4_stream(ProgramPreviewResolution::Compact);
        let ext = mp4_ext_box(b"ftyp", b"isom\0\0\x02\0isomiso6");
        sink.write(&ext[..10]).await.unwrap();
        sink.write(&ext[10..]).await.unwrap();
        assert!(sink.finish().await.is_err());
    });
}

#[test]
fn append_browser_flags_match_expected_profile() {
    let mut audio = Vec::new();
    append_browser_audio(&mut audio);
    assert_eq!(
        audio,
        [
            "-c:a",
            "aac",
            "-profile:a",
            "aac_low",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-b:a",
            "128k"
        ]
    );
    let mut video = Vec::new();
    append_browser_output(&mut video);
    assert!(video.contains(&"libx264".to_owned()));
    assert!(video.contains(&"baseline".to_owned()));
    assert!(video.contains(&"3.1".to_owned()));
    assert!(video.contains(&"zerolatency".to_owned()));
    assert!(video.contains(&"+frag_keyframe+delay_moov+default_base_moof+skip_trailer".to_owned()));
    assert_eq!(video.last().map(String::as_str), Some("pipe:1"));
}

#[test]
fn browser_source_segment_validates_color_and_audio_prerequisites() {
    let engine = test_engine();
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let tmp_path = tmp.path().canonicalize().unwrap();
    let stamp = || SourceStamp::capture_resolved(&tmp_path).unwrap();
    let good_video = json!({
        "color_space": "bt709",
        "color_transfer": "bt709",
        "color_primaries": "bt709",
        "color_range": "tv",
        "start_pts": 0
    });
    let cancel = CancellationToken::new();

    fn must_err<T>(result: nw_domain::Result<T>) -> nw_domain::DomainError {
        match result {
            Ok(_) => panic!("expected error"),
            Err(err) => err,
        }
    }

    // Missing video stream detail.
    let no_detail = sample_asset(good_video.clone(), None);
    let err = must_err(block_on(engine.browser_source_segment(
        &no_detail,
        stamp(),
        9,
        None,
        cancel.clone(),
    )));
    assert_eq!(err.code, "BROWSER_PREVIEW_UNAVAILABLE");

    // Wrong color primaries / full range / nonzero start_pts.
    for bad in [
        json!({"color_space": "bt2020nc", "color_transfer": "bt709", "color_primaries": "bt709", "color_range": "tv", "start_pts": 0}),
        json!({"color_space": "bt709", "color_transfer": "bt709", "color_primaries": "bt709", "color_range": "pc", "start_pts": 0}),
        json!({"color_space": "bt709", "color_transfer": "bt709", "color_primaries": "bt709", "color_range": "tv", "start_pts": 10}),
    ] {
        let asset = sample_asset(bad, None);
        let err = block_on(engine.browser_source_segment(&asset, stamp(), 0, None, cancel.clone()))
            .err()
            .expect("expected error");
        assert_eq!(err.code, "BROWSER_PREVIEW_UNAVAILABLE");
    }

    // Missing audio detail.
    let asset = sample_asset(good_video.clone(), None);
    assert_eq!(
        block_on(engine.browser_source_segment(&asset, stamp(), 0, Some(1), cancel.clone()))
            .err()
            .expect("expected error")
            .code,
        "BROWSER_PREVIEW_UNAVAILABLE"
    );
    // Audio wrong kind, wrong sample_rate, wrong channels, wrong layout, nonzero start_pts.
    for (kind, detail) in [
        (
            StreamKind::Subtitle,
            json!({"sample_rate": 48000, "channels": 2, "channel_layout": "stereo", "start_pts": 0}),
        ),
        (
            StreamKind::Audio,
            json!({"sample_rate": 44100, "channels": 2, "channel_layout": "stereo", "start_pts": 0}),
        ),
        (
            StreamKind::Audio,
            json!({"sample_rate": 48000, "channels": 1, "channel_layout": "mono", "start_pts": 0}),
        ),
        (
            StreamKind::Audio,
            json!({"sample_rate": 48000, "channels": 2, "channel_layout": "stereo", "start_pts": 5}),
        ),
    ] {
        let asset = sample_asset(good_video.clone(), Some((kind, detail)));
        let err =
            block_on(engine.browser_source_segment(&asset, stamp(), 0, Some(1), cancel.clone()))
                .err()
                .expect("expected error");
        assert_eq!(err.code, "BROWSER_PREVIEW_UNAVAILABLE");
    }
}

#[test]
fn held_preview_methods_enforce_budget_resolution_and_profile_limits() {
    let engine = test_engine();
    let dir = tempfile::tempdir().unwrap();
    let ws = DirectoryStamp::capture_resolved(&dir.path().canonicalize().unwrap()).unwrap();
    let cancel = CancellationToken::new();

    let limits = |max_bytes, deadline| MixedProcessLimits {
        workspace: &ws,
        max_bytes,
        deadline,
        cancel: cancel.clone(),
    };

    // browser_program_segment: max_bytes == 0, duration > 2s, width > 1920, hd720p > 30fps.
    let cap_ok = sample_capture(0, 1, 320, 180, 30);
    fn must_err<T>(result: nw_domain::Result<T>) -> nw_domain::DomainError {
        match result {
            Ok(_) => panic!("expected error"),
            Err(err) => err,
        }
    }
    assert_eq!(
        must_err(block_on(engine.browser_program_segment(
            (&cap_ok, ProgramPreviewResolution::Compact),
            &[],
            &[],
            vec![],
            limits(0, Duration::from_secs(5)),
        )))
        .code,
        "RESOURCE_LIMIT"
    );
    let cap_long = sample_capture(0, 3, 320, 180, 30);
    assert_eq!(
        must_err(block_on(engine.browser_program_segment(
            (&cap_long, ProgramPreviewResolution::Compact),
            &[],
            &[],
            vec![],
            limits(1024, Duration::from_secs(5)),
        )))
        .code,
        "RESOURCE_LIMIT"
    );
    let cap_wide = sample_capture(0, 1, 2000, 180, 30);
    assert_eq!(
        must_err(block_on(engine.browser_program_segment(
            (&cap_wide, ProgramPreviewResolution::Compact),
            &[],
            &[],
            vec![],
            limits(1024, Duration::from_secs(5)),
        )))
        .code,
        "RESOURCE_LIMIT"
    );
    let cap_60 = sample_capture(0, 1, 1280, 720, 60);
    assert_eq!(
        must_err(block_on(engine.browser_program_segment(
            (&cap_60, ProgramPreviewResolution::Hd720p),
            &[],
            &[],
            vec![],
            limits(1024, Duration::from_secs(5)),
        )))
        .code,
        "RESOURCE_LIMIT"
    );

    // stream_browser_program: duration > 600s and height > 1080.
    let cap_huge = sample_capture(0, 601, 320, 180, 30);
    assert_eq!(
        block_on(engine.stream_browser_program(
            (&cap_huge, ProgramPreviewResolution::Compact),
            &[],
            &[],
            vec![],
            Box::new(DiscardSink),
            limits(1024, Duration::from_secs(5)),
        ))
        .expect_err("expected error")
        .code,
        "RESOURCE_LIMIT"
    );
    let cap_tall = sample_capture(0, 1, 320, 1200, 30);
    assert_eq!(
        block_on(engine.stream_browser_program(
            (&cap_tall, ProgramPreviewResolution::Compact),
            &[],
            &[],
            vec![],
            Box::new(DiscardSink),
            limits(1024, Duration::from_secs(5)),
        ))
        .expect_err("expected error")
        .code,
        "RESOURCE_LIMIT"
    );

    // stream_native_program: invalid profile, range mismatch, stdout budget exceeded.
    let bad_profile = NativePreviewProfile {
        generation: 0,
        range: cap_ok.range,
        frame_rate: cap_ok.settings.frame_rate,
        width: 320,
        height: 180,
        audio: false,
    };
    assert!(
        block_on(engine.stream_native_program(
            &cap_ok,
            &[],
            &[],
            vec![],
            NativePreviewOutput {
                profile: bad_profile,
                sink: Box::new(DiscardSink),
                limits: limits(1024 * 1024, Duration::from_secs(5)),
            },
        ))
        .is_err()
    );
    let mismatch_profile = NativePreviewProfile {
        generation: 1,
        range: cap_long.range,
        frame_rate: cap_ok.settings.frame_rate,
        width: 320,
        height: 180,
        audio: true,
    };
    assert_eq!(
        block_on(engine.stream_native_program(
            &cap_ok,
            &[],
            &[],
            vec![],
            NativePreviewOutput {
                profile: mismatch_profile,
                sink: Box::new(DiscardSink),
                limits: limits(1024 * 1024, Duration::from_secs(5)),
            },
        ))
        .unwrap_err()
        .code,
        "INVALID_PLAN"
    );
    let exact_profile = NativePreviewProfile {
        generation: 1,
        range: cap_ok.range,
        frame_rate: cap_ok.settings.frame_rate,
        width: 320,
        height: 180,
        audio: true,
    };
    assert_eq!(
        block_on(engine.stream_native_program(
            &cap_ok,
            &[],
            &[],
            vec![],
            NativePreviewOutput {
                profile: exact_profile,
                sink: Box::new(DiscardSink),
                limits: limits(1024, Duration::from_secs(5)),
            },
        ))
        .unwrap_err()
        .code,
        "RESOURCE_LIMIT"
    );
}
