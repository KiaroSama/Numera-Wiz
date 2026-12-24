//! Pure unit tests covering `retained_program`, `browser_preview`, and `held_preview` edges.
use super::browser_preview::{BrowserMp4Part, BrowserSegment, browser_mp4_stream};
use super::mixed_ffmpeg::{MixedProcessLimits, NativePreviewOutput};
use super::normalized_pair::presentation::NativePreviewProfile;
use crate::Engine;
use nw_domain::{
    download::SaveControl,
    media::{AudioLayout, MediaSettings, MixedCapture, RawFact},
    mux::{Stream, StreamKind},
    preview::{MAX_SOURCE_SEGMENT_BYTES, MAX_SOURCE_SEGMENT_FRAGMENTS, ProgramPreviewResolution},
    projects::{EntityId, ProjectId, Revision},
    records::{Asset, FileIdentity, MediaProbe},
    time::{Rational, TimeRange},
};
use nw_platform::{
    download::{ProgramPreviewCopy, VerifiedProgramInput},
    files::{DirectoryStamp, SourceStamp},
    process::{AsyncChunkSink, SinkFuture},
};
use serde_json::json;
use std::{collections::BTreeMap, time::Duration};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&u32::try_from(8 + payload.len()).unwrap().to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn mp4_ext_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + payload.len());
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(&u64::try_from(16 + payload.len()).unwrap().to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn desc(tag: u8, payload: &[u8]) -> Vec<u8> {
    [&[tag, payload.len() as u8], payload].concat()
}

fn trak_with_stsd(stsd: &[u8]) -> Vec<u8> {
    mp4_box(
        b"trak",
        &mp4_box(
            b"mdia",
            &mp4_box(b"minf", &mp4_box(b"stbl", &mp4_box(b"stsd", stsd))),
        ),
    )
}

fn avc_track(w: u16, h: u16, profile: u8, level: u8) -> Vec<u8> {
    let mut entry = vec![0u8; 78];
    entry[24..26].copy_from_slice(&w.to_be_bytes());
    entry[26..28].copy_from_slice(&h.to_be_bytes());
    entry.extend_from_slice(&mp4_box(b"avcC", &[1, profile, 0xC0, level, 0xFF, 0xE0, 0]));
    trak_with_stsd(&[&[0, 0, 0, 0, 0, 0, 0, 1][..], &mp4_box(b"avc1", &entry)].concat())
}

fn aac_track(elst: &[u8]) -> Vec<u8> {
    let mut dcd = vec![0x40, 0x15];
    dcd.extend_from_slice(&[0u8; 11]);
    dcd.extend_from_slice(&desc(0x05, &[0x11, 0x90]));
    let mut es = vec![0, 2, 0];
    es.extend_from_slice(&desc(0x04, &dcd));
    let esds = [&[0, 0, 0, 0][..], &desc(0x03, &es)].concat();
    let entry = [&vec![0u8; 28][..], &mp4_box(b"esds", &esds)].concat();
    let stsd = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &mp4_box(b"mp4a", &entry)].concat();
    let mut body = mp4_box(
        b"mdia",
        &mp4_box(b"minf", &mp4_box(b"stbl", &mp4_box(b"stsd", &stsd))),
    );
    body.extend_from_slice(&mp4_box(b"edts", &mp4_box(b"elst", elst)));
    mp4_box(b"trak", &body)
}

fn valid_elst() -> [u8; 20] {
    [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 4, 0, 0, 1, 0, 0]
}

fn valid_init(w: u16, h: u16, audio: bool) -> (Vec<u8>, Vec<u8>) {
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isom");
    let mut moov = mp4_box(b"mvex", &[]);
    moov.extend_from_slice(&mp4_box(b"free", b"skip"));
    moov.extend_from_slice(&avc_track(w, h, 66, 31));
    if audio {
        moov.extend_from_slice(&aac_track(&valid_elst()));
    }
    (ftyp, mp4_box(b"moov", &moov))
}

fn valid_frag(ord: u32, payload: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut mfhd = vec![0u8; 8];
    mfhd[4..8].copy_from_slice(&ord.to_be_bytes());
    (
        mp4_box(b"moof", &mp4_box(b"mfhd", &mfhd)),
        mp4_box(b"mdat", payload),
    )
}

fn test_engine() -> Engine {
    let unused = FileIdentity {
        path: "/nonexistent/ffmpeg-retained".into(),
        bytes: "1".into(),
        sha256: "cc".repeat(32),
    };
    Engine {
        ffmpeg: unused.clone(),
        ffprobe: unused,
        process_budget: Default::default(),
        component_capabilities: Default::default(),
        gpu: Default::default(),
    }
}

fn verified_input(dir: &std::path::Path) -> VerifiedProgramInput {
    let playback = nw_platform::security::private_directory(&dir.join("playback")).unwrap();
    let mut copy = ProgramPreviewCopy::create_playback(&playback).unwrap();
    copy.write(b"synthetic-mov-placeholder").unwrap();
    copy.finish_playback(&SaveControl::default()).unwrap()
}

fn profile(
    generation: u64,
    start: i64,
    end: i64,
    width: u32,
    height: u32,
    fps: i64,
    audio: bool,
) -> NativePreviewProfile {
    NativePreviewProfile {
        generation,
        range: TimeRange {
            start: Rational::new(start, 1).unwrap(),
            end: Rational::new(end, 1).unwrap(),
        },
        frame_rate: Rational::new(fps, 1).unwrap(),
        width,
        height,
        audio,
    }
}

fn capture(start: i64, end: i64, width: u32, height: u32, fps: i64) -> MixedCapture {
    let sequence_id = EntityId::parse("22222222-2222-4222-8222-222222222222").unwrap();
    MixedCapture {
        project_id: ProjectId::parse("11111111-1111-4111-8111-111111111111").unwrap(),
        project_revision: Revision(1),
        facts: vec![RawFact {
            id: sequence_id.clone(),
            sha256: "00".repeat(32),
            bytes: 16,
        }],
        sequence_id,
        range: TimeRange {
            start: Rational::new(start, 1).unwrap(),
            end: Rational::new(end, 1).unwrap(),
        },
        settings: MediaSettings {
            width,
            height,
            frame_rate: Rational::new(fps, 1).unwrap(),
            sample_rate: 48_000,
            audio_layout: AudioLayout::Stereo,
        },
        header_sha256: "00".repeat(32),
        header_bytes: 16,
        tracks: vec![],
        composition: None,
    }
}

fn asset(video: serde_json::Value, audio: Option<(StreamKind, serde_json::Value)>) -> Asset {
    let mut streams = vec![Stream {
        index: 0,
        kind: StreamKind::Video,
        codec: "h264".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    }];
    let mut stream_details = BTreeMap::from([(0, video)]);
    if let Some((kind, detail)) = audio {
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
        id: "asset-retained".into(),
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
fn decode_verified_program_rejects_invalid_profiles_and_budget_overflow() {
    let engine = test_engine();
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();

    for p in [
        profile(0, 0, 1, 320, 180, 30, false),
        profile(1, 0, 1, 0, 180, 30, false),
        profile(1, 0, 1, 1281, 720, 30, false),
        profile(1, 0, 1, 1280, 721, 30, false),
        profile(1, 0, 1, 320, 180, 61, false),
        profile(1, 0, 601, 320, 180, 30, false),
        profile(1, 2, 1, 320, 180, 30, false),
    ] {
        let err = block_on(engine.decode_verified_program(
            verified_input(dir.path()),
            p,
            Box::new(DiscardSink),
            cancel.clone(),
        ))
        .unwrap_err();
        assert!(
            matches!(
                err.code.as_str(),
                "INVALID_NATIVE_PREVIEW" | "INVALID_RANGE" | "INVALID_TIME" | "VALIDATION_ERROR"
            ),
            "{}",
            err.code
        );
    }

    let off_grid = NativePreviewProfile {
        range: TimeRange {
            start: Rational::new(1, 7).unwrap(),
            end: Rational::new(1, 1).unwrap(),
        },
        ..profile(1, 0, 1, 320, 180, 30, false)
    };
    assert!(
        block_on(engine.decode_verified_program(
            verified_input(dir.path()),
            off_grid,
            Box::new(DiscardSink),
            cancel.clone()
        ))
        .is_err()
    );

    for audio in [false, true] {
        // 1280x720 RGBA @ 60fps for 600s exceeds MAX_VERIFIED_STREAM_BYTES (64 GiB).
        let oversized = profile(1, 0, 600, 1280, 720, 60, audio);
        assert_eq!(
            block_on(engine.decode_verified_program(
                verified_input(dir.path()),
                oversized,
                Box::new(DiscardSink),
                cancel.clone()
            ))
            .unwrap_err()
            .code,
            "RESOURCE_LIMIT"
        );
    }
}

#[test]
fn decode_verified_program_checks_identities_and_cancellation() {
    let engine = test_engine();
    let dir = tempfile::tempdir().unwrap();
    for audio in [false, true] {
        assert_eq!(
            block_on(engine.decode_verified_program(
                verified_input(dir.path()),
                profile(1, 0, 1, 320, 180, 30, audio),
                Box::new(DiscardSink),
                CancellationToken::new()
            ))
            .unwrap_err()
            .code,
            "COMPONENT_CHANGED"
        );
    }
    // Provide a real regular file with matching canonical path and byte length so
    // files::revalidate reaches identity_opened_observed and returns CANCELLED.
    let dummy_bin = dir.path().join("dummy-tool.bin");
    std::fs::write(&dummy_bin, b"placeholder").unwrap();
    let dummy_id = FileIdentity {
        path: dummy_bin
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        bytes: "11".into(),
        sha256: "cc".repeat(32),
    };
    let cancel_engine = Engine {
        ffmpeg: dummy_id.clone(),
        ffprobe: dummy_id,
        process_budget: Default::default(),
        component_capabilities: Default::default(),
        gpu: Default::default(),
    };
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(
        block_on(cancel_engine.decode_verified_program(
            verified_input(dir.path()),
            profile(1, 0, 1, 320, 180, 30, true),
            Box::new(DiscardSink),
            cancelled
        ))
        .unwrap_err()
        .code,
        "CANCELLED"
    );
}

#[test]
fn browser_segment_rejects_malformed_boxes_stsd_and_descriptors() {
    let (ftyp, moov) = valid_init(320, 180, false);
    let (moof, mdat) = valid_frag(1, b"x");
    let seg = |f: &[u8], m: &[u8], g: &[u8], d: &[u8]| [f, m, g, d].concat();

    assert_eq!(
        BrowserSegment::verify(seg(&mp4_box(b"ftyp", b"isom"), &moov, &moof, &mdat), false)
            .err()
            .unwrap()
            .code,
        "INVALID_BROWSER_PREVIEW"
    );
    let dup = [
        &mp4_box(b"mvex", &[])[..],
        &mp4_box(b"mvex", &[]),
        &avc_track(320, 180, 66, 31),
    ]
    .concat();
    assert_eq!(
        BrowserSegment::verify(seg(&ftyp, &mp4_box(b"moov", &dup), &moof, &mdat), false)
            .err()
            .unwrap()
            .code,
        "INVALID_BROWSER_PREVIEW"
    );

    let one = [0u8, 0, 0, 0, 0, 0, 0, 1];
    let bad_stsds = [
        vec![0u8; 4],
        vec![0, 0, 0, 0, 0, 0, 0, 2],
        one.to_vec(),
        [&one[..], &mp4_box(b"avc1", &[0u8; 78]), b"extra"].concat(),
        [&one[..], &mp4_box(b"mp4v", &[0u8; 78])].concat(),
        [&one[..], &mp4_box(b"avc1", &[0u8; 10])].concat(),
        [
            &one[..],
            &mp4_box(
                b"avc1",
                &[&vec![0u8; 78][..], &mp4_box(b"avcC", &[1, 66, 0xC0])].concat(),
            ),
        ]
        .concat(),
    ];
    for stsd in bad_stsds {
        let body = [&mp4_box(b"mvex", &[])[..], &trak_with_stsd(&stsd)].concat();
        assert!(
            BrowserSegment::verify(seg(&ftyp, &mp4_box(b"moov", &body), &moof, &mdat), false)
                .is_err()
        );
    }

    for esds in [
        vec![1, 0, 0, 0],
        vec![0, 0, 0, 0],
        vec![0, 0, 0, 0, 9, 0],
        vec![0, 0, 0, 0, 3, 0x80],
        vec![0, 0, 0, 0, 3, 0x80, 0x80, 0x80, 0x80],
        vec![0, 0, 0, 0, 3, 5, 0],
        vec![0, 0, 0, 0, 3, 3, 0, 2, 1],
    ] {
        let entry = [&vec![0u8; 28][..], &mp4_box(b"esds", &esds)].concat();
        let stsd = [&one[..], &mp4_box(b"mp4a", &entry)].concat();
        let mut ab = mp4_box(
            b"mdia",
            &mp4_box(b"minf", &mp4_box(b"stbl", &mp4_box(b"stsd", &stsd))),
        );
        ab.extend_from_slice(&mp4_box(b"edts", &mp4_box(b"elst", &valid_elst())));
        let mb = [
            &mp4_box(b"mvex", &[])[..],
            &avc_track(320, 180, 66, 31),
            &mp4_box(b"trak", &ab),
        ]
        .concat();
        assert!(
            BrowserSegment::verify(seg(&ftyp, &mp4_box(b"moov", &mb), &moof, &mdat), true).is_err()
        );
    }

    for bad_moof in [
        mp4_box(b"moof", &mp4_box(b"mfhd", &[0, 0, 0, 0])),
        mp4_box(b"moof", &mp4_box(b"mfhd", &[1, 0, 0, 0, 0, 0, 0, 1])),
        mp4_box(b"moof", &[]),
    ] {
        assert!(BrowserSegment::verify(seg(&ftyp, &moov, &bad_moof, &mdat), false).is_err());
    }
    assert!(BrowserSegment::verify(seg(&ftyp, &moov, &moof, &[]), false).is_err());

    let mut too_many = [&ftyp[..], &moov[..]].concat();
    for i in 1..=(MAX_SOURCE_SEGMENT_FRAGMENTS as u32 + 1) {
        let (f, d) = valid_frag(i, b"z");
        too_many.extend_from_slice(&f);
        too_many.extend_from_slice(&d);
    }
    assert!(BrowserSegment::verify(too_many, false).is_err());
}

#[test]
fn browser_segment_and_stream_handle_extended_boxes_and_errors() {
    let (ftyp, moov) = valid_init(320, 180, true);
    let (moof, _) = valid_frag(1, b"x");
    let mdat_ext = mp4_ext_box(b"mdat", b"ext-payload");
    let full = [ftyp.clone(), moov.clone(), moof.clone(), mdat_ext].concat();
    let parsed =
        BrowserSegment::verify_program(full.clone(), ProgramPreviewResolution::Compact).unwrap();
    assert_eq!(parsed.fragments.len(), 1);
    assert_eq!(
        parsed.mime_type,
        "video/mp4; codecs=\"avc1.42C01F, mp4a.40.2\""
    );
    assert_eq!(
        BrowserSegment::verify(vec![0u8; MAX_SOURCE_SEGMENT_BYTES + 1], false)
            .err()
            .unwrap()
            .code,
        "RESOURCE_LIMIT"
    );

    block_on(async {
        let (mut sink, mut rx): (Box<dyn AsyncChunkSink>, mpsc::Receiver<BrowserMp4Part>) =
            browser_mp4_stream(ProgramPreviewResolution::Compact);
        for chunk in full.chunks(3) {
            sink.write(chunk).await.unwrap();
        }
        sink.finish().await.unwrap();
        drop(sink);
        assert!(matches!(
            rx.recv().await.unwrap(),
            BrowserMp4Part::Initialization { .. }
        ));
        assert!(matches!(
            rx.recv().await.unwrap(),
            BrowserMp4Part::Fragment(_)
        ));
        assert!(rx.recv().await.is_none());

        for bad in [
            vec![0u8; 8193],
            vec![0, 0, 0, 0, b'f', b't', b'y', b'p'],
            mp4_box(b"free", b"1234"),
            vec![0, 0, 0, 4, b'f', b't', b'y', b'p'],
            moof.clone(),
        ] {
            let (mut s, _r) = browser_mp4_stream(ProgramPreviewResolution::Compact);
            assert!(s.write(&bad).await.is_err());
        }
        let (mut s, _r) = browser_mp4_stream(ProgramPreviewResolution::Compact);
        s.write(&ftyp).await.unwrap();
        assert!(s.finish().await.is_err());
        let (mut s, _r) = browser_mp4_stream(ProgramPreviewResolution::Compact);
        s.write(&[0, 0]).await.unwrap();
        assert!(s.finish().await.is_err());
        let (mut s, rx) = browser_mp4_stream(ProgramPreviewResolution::Compact);
        drop(rx);
        s.write(&ftyp).await.unwrap();
        assert_eq!(s.write(&moov).await.unwrap_err().code, "CANCELLED");
    });
}

#[test]
fn browser_source_and_held_preview_validate_remaining_edges() {
    let engine = test_engine();
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("source.mp4");
    std::fs::write(&file_path, b"placeholder").unwrap();
    let resolved = file_path.canonicalize().unwrap();
    let stamp = || SourceStamp::capture_resolved(&resolved).unwrap();
    let ws = DirectoryStamp::capture_resolved(&dir.path().canonicalize().unwrap()).unwrap();
    let cancel = CancellationToken::new();

    for detail in [
        json!({"color_space":"bt709","color_primaries":"bt709","color_range":"tv","start_pts":0}),
        json!({"color_space":"bt709","color_transfer":"bt709","color_range":"tv","start_pts":0}),
    ] {
        assert_eq!(
            block_on(engine.browser_source_segment(
                &asset(detail, None),
                stamp(),
                0,
                None,
                cancel.clone()
            ))
            .err()
            .unwrap()
            .code,
            "BROWSER_PREVIEW_UNAVAILABLE"
        );
    }
    let good_v = json!({"color_space":"bt709","color_transfer":"bt709","color_primaries":"bt709","color_range":"tv","start_pts":0});
    let bad_a = asset(
        good_v.clone(),
        Some((
            StreamKind::Audio,
            json!({"sample_rate":48000,"channels":2,"start_pts":0}),
        )),
    );
    assert_eq!(
        block_on(engine.browser_source_segment(&bad_a, stamp(), 0, Some(1), cancel.clone()))
            .err()
            .unwrap()
            .code,
        "BROWSER_PREVIEW_UNAVAILABLE"
    );
    let good_a = asset(
        good_v,
        Some((
            StreamKind::Audio,
            json!({"sample_rate":48000,"channels":2,"channel_layout":"stereo","start_pts":0}),
        )),
    );
    assert!(
        block_on(engine.browser_source_segment(&good_a, stamp(), 0, Some(1), cancel.clone()))
            .is_err()
    );

    let limits = |max_bytes, deadline| MixedProcessLimits {
        workspace: &ws,
        max_bytes,
        deadline,
        cancel: cancel.clone(),
    };
    let cap_ok = capture(0, 1, 320, 180, 30);
    assert_eq!(
        block_on(engine.browser_program_segment(
            (
                &capture(0, 1, 320, 1081, 30),
                ProgramPreviewResolution::Compact
            ),
            &[],
            &[],
            vec![],
            limits(1024, Duration::from_secs(5))
        ))
        .err()
        .unwrap()
        .code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(
        block_on(engine.stream_browser_program(
            (
                &capture(0, 1, 1921, 1080, 30),
                ProgramPreviewResolution::Compact
            ),
            &[],
            &[],
            vec![],
            Box::new(DiscardSink),
            limits(1024, Duration::from_secs(5))
        ))
        .err()
        .unwrap()
        .code,
        "RESOURCE_LIMIT"
    );

    let exact_bytes = 30u64 * 320 * 180 * 4;
    for (cap, prof, budget, expected) in [
        (
            cap_ok.clone(),
            profile(1, 0, 1, 320, 180, 24, false),
            10 * 1024 * 1024,
            "INVALID_PLAN",
        ),
        (
            capture(0, 1, 3841, 2160, 30),
            profile(1, 0, 1, 320, 180, 30, false),
            10 * 1024 * 1024,
            "INVALID_PLAN",
        ),
        (
            cap_ok.clone(),
            profile(1, 0, 1, 320, 180, 30, false),
            exact_bytes,
            "RESOURCE_LIMIT",
        ),
    ] {
        assert_eq!(
            block_on(engine.stream_native_program(
                &cap,
                &[],
                &[],
                vec![],
                NativePreviewOutput {
                    profile: prof,
                    sink: Box::new(DiscardSink),
                    limits: limits(budget, Duration::from_secs(5))
                }
            ))
            .err()
            .unwrap()
            .code,
            expected
        );
    }

    let ok_codes = ["COMPONENT_CHANGED", "INVALID_PLAN"];
    let err1 = block_on(engine.stream_native_program(
        &cap_ok,
        &[],
        &[],
        vec![],
        NativePreviewOutput {
            profile: profile(1, 0, 1, 320, 180, 30, false),
            sink: Box::new(DiscardSink),
            limits: limits(exact_bytes + 2 * 1024 * 1024, Duration::from_secs(5)),
        },
    ))
    .err()
    .unwrap();
    let err2 = block_on(engine.browser_program_segment(
        (&cap_ok, ProgramPreviewResolution::Compact),
        &[],
        &[],
        vec![],
        limits(1024 * 1024, Duration::from_secs(5)),
    ))
    .err()
    .unwrap();
    let err3 = block_on(engine.stream_browser_program(
        (&cap_ok, ProgramPreviewResolution::Compact),
        &[],
        &[],
        vec![],
        Box::new(DiscardSink),
        limits(1024 * 1024, Duration::from_secs(5)),
    ))
    .err()
    .unwrap();
    for err in [err1, err2, err3] {
        assert!(
            ok_codes.contains(&err.code.as_str()),
            "unexpected: {}",
            err.code
        );
    }
}
