//! Deterministic unit tests closing coverage gaps in `retained_program`, `caption_mux`, and `browser_preview`.
use super::{
    browser_preview::BrowserSegment,
    mixed_ffmpeg::caption_mux,
    normalized_pair::presentation::NativePreviewProfile,
    retained_program::{decode_args, invalid_profile, validate_profile},
};
#[cfg(unix)]
use crate::Engine;
#[cfg(unix)]
use nw_domain::{
    download::SaveControl,
    media::{ComponentIdentity, MixedTools},
    records::FileIdentity,
};
use nw_domain::{
    media::MuxedCaptions,
    mux::{Stream, StreamKind},
    projects::captions::{CaptionTrack, Cue},
    records::MediaProbe,
    time::{Rational, TimeRange},
};
use nw_platform::files::DirectoryStamp;
#[cfg(unix)]
use nw_platform::process::{AsyncChunkSink, SinkFuture};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
#[cfg(unix)]
use tokio_util::sync::CancellationToken;

#[cfg(unix)]
struct CaptureSink(Vec<u8>);

#[cfg(unix)]
impl AsyncChunkSink for CaptureSink {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
        self.0.extend_from_slice(bytes);
        Box::pin(async { Ok(()) })
    }
    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(unix)]
fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn sample_profile(width: u32, height: u32, audio: bool) -> NativePreviewProfile {
    NativePreviewProfile {
        generation: 1,
        range: TimeRange {
            start: Rational::ZERO,
            end: Rational::new(1, 1).unwrap(),
        },
        width,
        height,
        frame_rate: Rational::new(30, 1).unwrap(),
        audio,
    }
}

fn sample_captions() -> MuxedCaptions {
    let track = CaptionTrack {
        language: "en".into(),
        cues: vec![Cue {
            start_ms: 0,
            end_ms: 1000,
            text: "Hello world".into(),
        }],
    };
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(2, 1).unwrap(),
    };
    MuxedCaptions::from_track(&track, range).unwrap()
}

fn stream(
    index: u32,
    kind: StreamKind,
    codec: &str,
    tags: BTreeMap<String, String>,
    disp: BTreeSet<String>,
) -> Stream {
    Stream {
        index,
        kind,
        codec: codec.into(),
        tags,
        dispositions: disp,
    }
}

fn probe(streams: Vec<Stream>, stream_details: BTreeMap<u32, serde_json::Value>) -> MediaProbe {
    MediaProbe {
        probe_timeout: None,
        streams,
        stream_details,
        format: "matroska".into(),
        container_duration: None,
        global_tags: BTreeMap::new(),
        chapters: json!([]),
        verification_scope: "unit".into(),
    }
}

fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let len = (8 + payload.len()) as u32;
    [&len.to_be_bytes()[..], kind, payload].concat()
}

fn desc(tag: u8, payload: &[u8]) -> Vec<u8> {
    [&[tag, payload.len() as u8][..], payload].concat()
}

fn trak_with_stsd(extra: &[u8], stsd: &[u8]) -> Vec<u8> {
    let mdia = mp4_box(
        b"mdia",
        &mp4_box(b"minf", &mp4_box(b"stbl", &mp4_box(b"stsd", stsd))),
    );
    mp4_box(b"trak", &[extra, &mdia].concat())
}

fn avc_trak(width: u16, height: u16) -> Vec<u8> {
    let mut entry = vec![0u8; 78];
    entry[24..26].copy_from_slice(&width.to_be_bytes());
    entry[26..28].copy_from_slice(&height.to_be_bytes());
    entry.extend_from_slice(&mp4_box(b"avcC", &[1, 66, 0, 30, 0xff, 0xe1, 0]));
    let stsd = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &mp4_box(b"avc1", &entry)].concat();
    trak_with_stsd(&[], &stsd)
}

fn valid_elst() -> [u8; 20] {
    [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 4, 0, 0, 1, 0, 0]
}

fn aac_trak(esds_payload: &[u8], elst: &[u8]) -> Vec<u8> {
    let entry = [vec![0u8; 28], mp4_box(b"esds", esds_payload)].concat();
    let stsd = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &mp4_box(b"mp4a", &entry)].concat();
    trak_with_stsd(&mp4_box(b"edts", &mp4_box(b"elst", elst)), &stsd)
}

fn valid_esds(es_flags: u8, object_type: &[u8], asc: &[u8]) -> Vec<u8> {
    let mut dec_body = Vec::from(object_type);
    dec_body.extend_from_slice(&[0u8; 11]);
    dec_body.extend_from_slice(&desc(0x05, asc));
    let es_body = [&[0, 1, es_flags][..], &desc(0x04, &dec_body)].concat();
    [&[0, 0, 0, 0][..], &desc(0x03, &es_body)].concat()
}

fn wrap_mp4(moov_body: &[u8]) -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isom");
    let moov = mp4_box(b"moov", moov_body);
    let moof = mp4_box(b"moof", &mp4_box(b"mfhd", &[0, 0, 0, 0, 0, 0, 0, 1]));
    let mdat = mp4_box(b"mdat", b"payload");
    [ftyp, moov, moof, mdat].concat()
}

fn caption_probe(time_base: &str, lang: Option<&str>, disp: BTreeSet<String>) -> MediaProbe {
    let mut tags = BTreeMap::new();
    if let Some(l) = lang {
        tags.insert("language".into(), l.into());
    }
    let streams = vec![
        stream(
            0,
            StreamKind::Video,
            "ffv1",
            BTreeMap::new(),
            BTreeSet::new(),
        ),
        stream(
            1,
            StreamKind::Audio,
            "pcm_s16le",
            BTreeMap::new(),
            BTreeSet::new(),
        ),
        stream(2, StreamKind::Subtitle, "subrip", tags, disp),
    ];
    let details = BTreeMap::from([(2, json!({ "time_base": time_base }))]);
    probe(streams, details)
}

#[test]
fn retained_program_decode_args_and_profile_validation_cover_all_branches() {
    let small_audio = decode_args(sample_profile(320, 180, true), 48_000);
    assert!(
        small_audio
            .windows(2)
            .any(|w| w == ["-max_pixels", "131072"])
    );
    assert!(small_audio.windows(2).any(|w| w == ["-map", "0:a:0"]));
    assert!(
        small_audio
            .iter()
            .any(|a| a == "atrim=end_sample=48000,asetpts=N/SR/TB")
    );
    assert!(!small_audio.iter().any(|a| a == "-an"));

    let large_silent = decode_args(sample_profile(640, 360, false), 0);
    assert!(
        large_silent
            .windows(2)
            .any(|w| w == ["-max_pixels", "1048576"])
    );
    assert!(large_silent.iter().any(|a| a == "-an"));
    assert!(!large_silent.iter().any(|a| a == "0:a:0"));
    assert_eq!(invalid_profile().code, "INVALID_PROGRAM_PREVIEW");

    let profile = sample_profile(320, 180, true);
    let valid = json!({"streams": [
        {"index": 0, "codec_type": "video", "codec_name": "h264", "pix_fmt": "yuv420p", "width": 320, "height": 180},
        {"index": 1, "codec_type": "audio", "codec_name": "aac", "sample_rate": "48000", "channels": 2}
    ]});
    assert!(validate_profile(&serde_json::to_vec(&valid).unwrap(), profile).is_ok());

    for bad in [
        b"not json".to_vec(),
        serde_json::to_vec(&json!({})).unwrap(),
        serde_json::to_vec(&json!({"streams": [valid["streams"][0]]})).unwrap(),
    ] {
        assert_eq!(
            validate_profile(&bad, profile).unwrap_err().code,
            "INVALID_PROGRAM_PREVIEW"
        );
    }
    for (idx, field, val) in [
        (0usize, "index", json!(2)),
        (0, "codec_type", json!("audio")),
        (0, "codec_name", json!("hevc")),
        (0, "pix_fmt", json!("yuv444p")),
        (0, "width", json!(640)),
        (0, "height", json!(360)),
        (1, "index", json!(3)),
        (1, "codec_type", json!("video")),
        (1, "codec_name", json!("opus")),
        (1, "sample_rate", json!("44100")),
        (1, "channels", json!(1)),
    ] {
        let mut mutated = valid.clone();
        mutated["streams"][idx][field] = val;
        assert_eq!(
            validate_profile(&serde_json::to_vec(&mutated).unwrap(), profile)
                .unwrap_err()
                .code,
            "INVALID_PROGRAM_PREVIEW",
            "mismatch on stream {idx}.{field}"
        );
    }
}

#[test]
fn caption_mux_stage_map_and_verify_declaration_cover_all_edges() {
    let dir = tempfile::tempdir().unwrap();
    let ws = DirectoryStamp::capture_resolved(&dir.path().canonicalize().unwrap()).unwrap();
    let captions = sample_captions();

    let mut args = Vec::new();
    let staged = caption_mux::stage(&ws, &captions, &mut args).unwrap();
    assert_eq!(
        std::fs::read_to_string(staged.path()).unwrap(),
        captions.document
    );
    assert!(
        args.starts_with(
            &[
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                "srt",
                "-threads",
                "1",
                "-f",
                "srt",
                "-i"
            ]
            .map(str::to_owned)
        )
    );
    assert!(args.last().unwrap().starts_with("file:"));

    let mut map_args = Vec::new();
    caption_mux::map(&mut map_args, 3, &captions);
    assert_eq!(
        map_args,
        vec![
            "-map",
            "3:s:0",
            "-c:s",
            "copy",
            "-metadata:s:s:0",
            "language=eng",
            "-disposition:s:0",
            "0"
        ]
    );

    let ok_probe = caption_probe("1/1000", Some("eng"), BTreeSet::new());
    assert!(caption_mux::verify_declaration(&ok_probe, &captions).is_ok());
    let mut no_sub = ok_probe.clone();
    no_sub.streams.truncate(2);
    let mut no_detail = ok_probe;
    no_detail.stream_details.remove(&2);
    for bad in [
        no_sub,
        no_detail,
        caption_probe("1/90000", Some("eng"), BTreeSet::new()),
        caption_probe("1/1000", None, BTreeSet::new()),
        caption_probe("1/1000", Some("fre"), BTreeSet::new()),
        caption_probe("1/1000", Some("eng"), BTreeSet::from(["default".into()])),
    ] {
        assert_eq!(
            caption_mux::verify_declaration(&bad, &captions)
                .unwrap_err()
                .code,
            "INVALID_PLAN"
        );
    }
}

#[test]
fn browser_segment_verify_aac_rejects_descriptor_and_editlist_violations() {
    let mvex = mp4_box(b"mvex", &[]);
    let video = avc_trak(320, 180);
    let make = |esds: Vec<u8>, elst: &[u8]| {
        wrap_mp4(&[mvex.clone(), video.clone(), aac_trak(&esds, elst)].concat())
    };
    let elst = valid_elst();
    let ok_es = valid_esds(0, &[0x40, 0x15], &[0x11, 0x90]);
    assert!(BrowserSegment::verify(make(ok_es.clone(), &elst), true).is_ok());
    let mut bad_ver = ok_es;
    bad_ver[0] = 1;
    for (esds, el) in [
        (bad_ver, elst.as_slice()),
        (valid_esds(1, &[0x40, 0x15], &[0x11, 0x90]), &elst),
        (valid_esds(0, &[0x69, 0x15], &[0x11, 0x90]), &elst),
        (valid_esds(0, &[0x40, 0x15], &[0x12, 0x10]), &elst),
        (vec![0, 0, 0, 0, 0x03, 0x80, 0x80, 0x80, 0x80], &elst),
        (vec![0, 0, 0, 0], &elst),
        (vec![0, 0, 0, 0, 0x09, 0x00], &elst),
        (vec![0, 0, 0, 0, 0x03, 0x0a, 0x01], &elst),
        (valid_esds(0, &[0x40, 0x15], &[0x11, 0x90]), &[0u8; 20]),
    ] {
        assert_eq!(
            match BrowserSegment::verify(make(esds, el), true) {
                Err(e) => e.code,
                Ok(_) => panic!("expected INVALID_BROWSER_PREVIEW"),
            },
            "INVALID_BROWSER_PREVIEW"
        );
    }
    let short_stsd = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &mp4_box(b"mp4a", &[0u8; 10])].concat();
    let moov = [mvex, video, trak_with_stsd(&[], &short_stsd)].concat();
    assert_eq!(
        match BrowserSegment::verify(wrap_mp4(&moov), true) {
            Err(e) => e.code,
            Ok(_) => panic!("expected INVALID_BROWSER_PREVIEW"),
        },
        "INVALID_BROWSER_PREVIEW"
    );
}

#[cfg(unix)]
mod unix_stub_tests {
    use super::*;
    use nw_domain::{
        gpu_accel::{GpuBackend, GpuBackendProbe, GpuPolicy, GpuStatusReport},
        records::Asset,
    };
    use nw_platform::{download::ProgramPreviewCopy, files::SourceStamp};
    use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

    fn write_exec(dir: &Path, name: &str, body: &str) -> FileIdentity {
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        let stamp = SourceStamp::capture_resolved(&path.canonicalize().unwrap()).unwrap();
        let len = stamp.byte_len().unwrap();
        stamp
            .identity_with_limit(&CancellationToken::new(), len)
            .unwrap()
    }

    fn engine(ffmpeg: FileIdentity, ffprobe: FileIdentity) -> Engine {
        Engine {
            ffmpeg,
            ffprobe,
            process_budget: Default::default(),
            component_capabilities: Default::default(),
            gpu: Default::default(),
        }
    }

    fn prime_cuda(eng: &Engine) {
        eng.gpu.store_cached(
            eng.ffmpeg.sha256.clone(),
            GpuStatusReport {
                policy: GpuPolicy::default(),
                active_backend: GpuBackend::Cuda,
                zero_copy_active: true,
                ui_renderer: "test".into(),
                hardware_accelerators: vec!["cuda".into()],
                backends: vec![GpuBackendProbe {
                    backend: GpuBackend::Cuda,
                    available: true,
                    verified_encode: true,
                    verified_decode: true,
                    encoders: vec!["h264_nvenc".into()],
                    decoders: vec!["h264".into()],
                    filters: vec![],
                    zero_copy_supported: true,
                    reason: None,
                }],
                gpu_filters: vec![],
                fallback_reason: None,
            },
        );
    }

    fn dummy_tools(eng: &Engine) -> MixedTools {
        MixedTools {
            ffmpeg: ComponentIdentity {
                sha256: eng.ffmpeg.sha256.clone(),
                bytes: eng.ffmpeg.bytes.clone(),
            },
            ffprobe: ComponentIdentity {
                sha256: eng.ffprobe.sha256.clone(),
                bytes: eng.ffprobe.bytes.clone(),
            },
            profile_sha256: "aa".repeat(32),
        }
    }

    #[test]
    fn caption_mux_qualifies_and_verifies_recovered_cues_with_stub_ffmpeg() {
        let dir = tempfile::tempdir().unwrap();
        let captions = sample_captions();
        let (good_srt, bad_srt, bad_utf8) = (
            dir.path().join("good.srt"),
            dir.path().join("bad.srt"),
            dir.path().join("bad_utf8.bin"),
        );
        std::fs::write(&good_srt, &captions.document).unwrap();
        std::fs::write(&bad_srt, "1\n00:00:00,000 --> 00:00:01,000\nDifferent\n\n").unwrap();
        std::fs::write(&bad_utf8, [0xff, 0xfe, 0xfd]).unwrap();
        let mk = |demux: &str, mux: &str, dec: &str, srt: &Path| {
            format!(
                "#!/bin/sh\ncase \" $* \" in\n *\" -demuxers \"*) printf 'Formats:\\n{demux}\\n'; exit 0;;\n *\" -muxers \"*) printf 'Formats:\\n{mux}\\n'; exit 0;;\n *\" -decoders \"*) printf 'Decoders:\\n{dec}\\n'; exit 0;;\n *\" -f srt pipe:1 \"*) cat '{}'; exit 0;;\nesac\nexit 0\n",
                srt.display()
            )
        };
        let ok_stub = write_exec(
            dir.path(),
            "ffmpeg-cap-ok",
            &mk(" D  srt", " E  srt", " S..... subrip", &good_srt),
        );
        let ok_eng = engine(ok_stub.clone(), ok_stub);
        let tools = dummy_tools(&ok_eng);
        assert_ne!(
            block_on(ok_eng.qualify_subrip_mux(tools.clone(), CancellationToken::new()))
                .unwrap()
                .profile_sha256,
            tools.profile_sha256
        );
        let miss_stub = write_exec(
            dir.path(),
            "ffmpeg-cap-miss",
            &mk(" D  matroska", " E  srt", " S..... subrip", &good_srt),
        );
        let miss_eng = engine(miss_stub.clone(), miss_stub);
        assert_eq!(
            block_on(miss_eng.qualify_subrip_mux(dummy_tools(&miss_eng), CancellationToken::new()))
                .unwrap_err()
                .code,
            "COMPONENT_UNAVAILABLE"
        );

        let mkv = dir.path().join("sample.mkv");
        std::fs::write(&mkv, b"\x1a\x45\xdf\xa3matroska-stub-bytes").unwrap();
        let source = SourceStamp::capture_resolved(&mkv.canonicalize().unwrap()).unwrap();
        let (rem, cancel) = (|| Ok(Duration::from_secs(5)), CancellationToken::new());
        assert_eq!(
            block_on(caption_mux::verify_muxed_captions(
                &ok_eng, &source, &captions, rem, &cancel
            ))
            .unwrap(),
            nw_domain::projects::hash(captions.document.as_bytes())
        );
        for (name, file) in [
            ("ffmpeg-cap-diff", &bad_srt),
            ("ffmpeg-cap-utf8", &bad_utf8),
        ] {
            let s = write_exec(
                dir.path(),
                name,
                &mk(" D  srt", " E  srt", " S..... subrip", file),
            );
            let e = engine(s.clone(), s);
            assert_eq!(
                block_on(caption_mux::verify_muxed_captions(
                    &e, &source, &captions, rem, &cancel
                ))
                .unwrap_err()
                .code,
                "INVALID_PLAN"
            );
        }
    }

    #[test]
    fn decode_verified_program_runs_probe_validation_and_stream_with_stubs() {
        let dir = tempfile::tempdir().unwrap();
        let (probe_json, nut) = (dir.path().join("probe.json"), dir.path().join("nut.bin"));
        std::fs::write(&probe_json, serde_json::to_vec(&json!({"streams": [
            {"index": 0, "codec_type": "video", "codec_name": "h264", "pix_fmt": "yuv420p", "width": 320, "height": 180},
            {"index": 1, "codec_type": "audio", "codec_name": "aac", "sample_rate": "48000", "channels": 2}
        ]})).unwrap()).unwrap();
        std::fs::write(&nut, b"decoded-nut-frame-bytes").unwrap();
        let ffprobe = write_exec(
            dir.path(),
            "ffprobe-ret",
            &format!("#!/bin/sh\ncat '{}'\nexit 0\n", probe_json.display()),
        );
        let ffmpeg = write_exec(
            dir.path(),
            "ffmpeg-ret",
            &format!("#!/bin/sh\ncat '{}'\nexit 0\n", nut.display()),
        );
        let eng = engine(ffmpeg, ffprobe);
        prime_cuda(&eng);
        let playback =
            nw_platform::security::private_directory(&dir.path().join("playback")).unwrap();
        let mut copy = ProgramPreviewCopy::create_playback(&playback).unwrap();
        copy.write(b"mov-bytes").unwrap();
        let input = copy.finish_playback(&SaveControl::default()).unwrap();
        let profile = NativePreviewProfile {
            range: TimeRange {
                start: Rational::ZERO,
                end: Rational::new(3, 2).unwrap(),
            },
            ..sample_profile(320, 180, true)
        };
        assert!(
            block_on(eng.decode_verified_program(
                input,
                profile,
                Box::new(CaptureSink(Vec::new())),
                CancellationToken::new()
            ))
            .is_ok()
        );
    }

    #[test]
    fn browser_source_segment_covers_cpu_gpu_fallback_and_stderr_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let mp4 = dir.path().join("seg.mp4");
        std::fs::write(
            &mp4,
            wrap_mp4(&[mp4_box(b"mvex", &[]), avc_trak(320, 180)].concat()),
        )
        .unwrap();
        let mkv = dir.path().join("src.mkv");
        std::fs::write(&mkv, b"\x1a\x45\xdf\xa3matroska-source-bytes").unwrap();
        let resolved = mkv.canonicalize().unwrap();
        let stamp = SourceStamp::capture_resolved(&resolved).unwrap();
        let len = stamp.byte_len().unwrap();
        let identity = stamp
            .identity_with_limit(&CancellationToken::new(), len)
            .unwrap();
        let obj = stamp.object_identity().unwrap();
        let details = BTreeMap::from([
            (
                0,
                json!({"codec_name": "h264", "color_space": "bt709", "color_transfer": "bt709", "color_primaries": "bt709", "color_range": "tv", "start_pts": 0}),
            ),
            (
                1,
                json!({"sample_rate": 48000, "channels": 2, "channel_layout": "stereo", "start_pts": 0}),
            ),
        ]);
        let asset = Asset {
            id: "asset-1".into(),
            creator: "tester".into(),
            display_name: "src.mkv".into(),
            identity,
            source_object: Some(obj),
            probe: probe(
                vec![
                    stream(
                        0,
                        StreamKind::Video,
                        "h264",
                        BTreeMap::new(),
                        BTreeSet::new(),
                    ),
                    stream(
                        1,
                        StreamKind::Audio,
                        "aac",
                        BTreeMap::new(),
                        BTreeSet::new(),
                    ),
                ],
                details,
            ),
        };
        let cpu_s = write_exec(
            dir.path(),
            "ffmpeg-bp-cpu",
            &format!("#!/bin/sh\ncat '{}'\nexit 0\n", mp4.display()),
        );
        let (seg, _) = block_on(engine(cpu_s.clone(), cpu_s).browser_source_segment(
            &asset,
            stamp,
            0,
            None,
            CancellationToken::new(),
        ))
        .unwrap();
        assert!(seg.mime_type.contains("avc1."));

        let re_s = write_exec(
            dir.path(),
            "ffmpeg-bp-re",
            &format!(
                "#!/bin/sh\necho 'Avoiding reinit; dropping frame' 1>&2\ncat '{}'\nexit 0\n",
                mp4.display()
            ),
        );
        assert_eq!(
            block_on(engine(re_s.clone(), re_s).browser_source_segment(
                &asset,
                SourceStamp::capture_resolved(&resolved).unwrap(),
                0,
                None,
                CancellationToken::new()
            ))
            .err()
            .unwrap()
            .code,
            "INVALID_BROWSER_PREVIEW"
        );

        let fb_s = write_exec(
            dir.path(),
            "ffmpeg-bp-fb",
            &format!(
                "#!/bin/sh\ncase \" $* \" in\n *\" h264_nvenc \"*) exit 1;;\nesac\ncat '{}'\nexit 0\n",
                mp4.display()
            ),
        );
        let fb_eng = engine(fb_s.clone(), fb_s);
        prime_cuda(&fb_eng);
        let (fb_seg, _) = block_on(fb_eng.browser_source_segment(
            &asset,
            SourceStamp::capture_resolved(&resolved).unwrap(),
            0,
            None,
            CancellationToken::new(),
        ))
        .unwrap();
        assert!(fb_seg.mime_type.contains("avc1."));
    }
}
