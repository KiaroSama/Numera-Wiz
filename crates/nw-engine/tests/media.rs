//! Real CPU fixture against the identified CI-built FFmpeg source profile.
use nw_domain::mux::*;
use nw_engine::Engine;
use tokio_util::sync::CancellationToken;
#[path = "support/affine_picture.rs"]
mod affine_picture;
#[path = "../../../test-support/media.rs"]
mod fixture;
#[path = "support/gif_export.rs"]
mod gif_export;
#[path = "../../../test-support/hosted_fixture_receipt.rs"]
mod hosted_fixture_receipt;
#[path = "support/mixed_render.rs"]
mod mixed_render;
#[path = "support/native_preview.rs"]
mod native_preview;
#[path = "support/native_range_estimate.rs"]
mod native_range_estimate;
#[path = "support/scene_analysis.rs"]
mod scene_analysis;
#[path = "support/signal_scopes.rs"]
mod signal_scopes;
use fixture::rules;

async fn check_registered_stills(
    engine: &Engine,
    media: &fixture::Media,
    token: &CancellationToken,
) {
    use nw_platform::files::SourceStamp;
    use std::fs::{read, write};

    let png = fixture::generate_still(media, "source-é-%03d.jpg", "png", "64x48").await;
    let jpeg = fixture::generate_still(media, "source-索引.png", "mjpeg", "64x48").await;
    for (path, format, codec, alpha) in [
        (&png, "png_pipe", "png", 127),
        (&jpeg, "jpeg_pipe", "mjpeg", 255),
    ] {
        let probe = engine.probe(path, token.clone()).await.unwrap();
        let asset = engine
            .register(path.clone(), "fixture-owner".into(), token.clone())
            .await
            .unwrap();
        let observed = serde_json::to_value(&asset.probe).unwrap();
        assert_eq!(observed, serde_json::to_value(probe).unwrap());
        assert_eq!(asset.probe.format, format);
        assert_eq!(asset.probe.container_duration, None);
        let [stream] = asset.probe.streams.as_slice() else {
            panic!("A still source must have one original picture stream");
        };
        assert_eq!(stream.index, 0);
        assert_eq!(stream.kind, StreamKind::Video);
        assert_eq!(stream.codec, codec);
        assert!(!stream.attached_picture());
        assert_eq!(observed["stream_details"]["0"]["width"], 64);
        assert_eq!(observed["stream_details"]["0"]["height"], 48);
        let source = SourceStamp::capture_resolved(path).unwrap();
        let rgba = engine
            .preview_registered_frame(&asset, source, 0, 0, token.clone())
            .await
            .unwrap();
        assert_eq!(rgba.len(), nw_domain::preview::RGBA_BYTES);
        assert_eq!(&rgba[..4], &[0, 0, 0, 255]);
        let center = 4 * (nw_domain::preview::WIDTH * 45 + 80);
        let pixel = &rgba[center..center + 4];
        assert!(pixel[0] > 245 && pixel[1] < 10 && pixel[2] < 10);
        assert_eq!(pixel[3], alpha);
        let source = SourceStamp::capture_resolved(path).unwrap();
        assert_eq!(
            engine
                .preview_registered_frame(&asset, source, 0, 1, token.clone())
                .await
                .unwrap_err()
                .code,
            "FRAME_UNAVAILABLE"
        );
    }

    let narrow = fixture::generate_still(media, "narrow.png", "png", "1x1000").await;
    let asset = engine
        .register(narrow.clone(), "fixture-owner".into(), token.clone())
        .await
        .unwrap();
    let pixels = engine
        .preview_registered_frame(
            &asset,
            SourceStamp::capture_resolved(&narrow).unwrap(),
            0,
            0,
            token.clone(),
        )
        .await
        .unwrap();
    let (pixels, remainder) = pixels.as_chunks::<4>();
    assert!(remainder.is_empty());
    assert_eq!(
        pixels.iter().filter(|pixel| pixel[0] > 245).count(),
        nw_domain::preview::HEIGHT
    );

    let png = read(png).unwrap();
    let jpeg = read(jpeg).unwrap();
    let mut apng = png[..33].to_vec();
    apng.extend(b"\0\0\0\x08acTL\0\0\0\x02\0\0\0\0\xf3\x8d\x93\x70");
    apng.extend(&png[33..]);
    let mut bad_png = png.clone();
    bad_png[29] ^= 0xff;
    for (name, bytes, code) in [
        ("animated.png", apng, "INPUT_ROUTE_REQUIRED"),
        ("concatenated.jpg", jpeg.repeat(2), "INVALID_PROBE"),
        (
            "truncated.jpg",
            jpeg[..jpeg.len() - 2].to_vec(),
            "INVALID_PROBE",
        ),
        (
            "trailing.jpg",
            [jpeg.as_slice(), b"extra\xff\xd9"].concat(),
            "INVALID_PROBE",
        ),
        ("bad-crc.png", bad_png, "INVALID_PROBE"),
        (
            "trailing.png",
            [png.as_slice(), b"extra"].concat(),
            "INVALID_PROBE",
        ),
        (
            "manifest.jpg",
            b"ffconcat version 1.0\nfile 'ungranted.jpg'".to_vec(),
            "INPUT_ROUTE_REQUIRED",
        ),
    ] {
        let path = media.directory.path().join(name);
        write(&path, bytes).unwrap();
        assert_eq!(
            engine
                .register(path, "fixture-owner".into(), token.clone())
                .await
                .unwrap_err()
                .code,
            code,
            "{name}"
        );
    }
}

async fn check_normalized_pair(engine: &Engine, media: &fixture::Media, token: &CancellationToken) {
    use nw_engine::NormalizedWindow;
    use nw_platform::{
        files::{DirectoryStamp, SourceStamp, source_path},
        process::{ByteInput, RelayInputId},
    };
    use sha2::{Digest, Sha256};
    use std::{path::Path, time::Duration};

    async fn collect(
        ffmpeg: &Path,
        path: &Path,
        options: &[&str],
        token: &CancellationToken,
    ) -> Vec<u8> {
        let mut args = ["-hide_banner", "-nostdin", "-v", "error", "-i"]
            .map(String::from)
            .to_vec();
        args.push(path.to_str().unwrap().into());
        args.extend(options.iter().map(|option| String::from(*option)));
        args.push("pipe:1".into());
        nw_platform::process::run(
            ffmpeg,
            &args,
            Duration::from_secs(30),
            256 * 1024,
            token.clone(),
        )
        .await
        .unwrap()
        .stdout
    }

    let ffmpeg = Path::new(&engine.ffmpeg.path);
    let root =
        nw_platform::security::private_directory(&media.directory.path().join("normalized-pair"))
            .unwrap();
    let video = [
        "-map",
        "0:v:0",
        "-c:v",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-fps_mode",
        "passthrough",
    ];
    let audio = [
        "-map",
        "0:a:0",
        "-c:a",
        "pcm_s16le",
        "-ar",
        "48000",
        "-ac",
        "1",
    ];
    let mut inputs = Vec::new();
    for (index, options) in [video.as_slice(), audio.as_slice()].into_iter().enumerate() {
        let mut options = options.to_vec();
        if index == 1 {
            options.extend(["-af", "asetpts=N/SR/TB", "-output_ts_offset", "0.125"]);
        }
        options.extend(["-f", "nut"]);
        let bytes = collect(ffmpeg, &media.source, &options, token).await;
        let path = root.join(format!("normalized-{index}.nut"));
        std::fs::write(&path, &bytes).unwrap();
        inputs.push(
            ByteInput::new(
                RelayInputId(index as u8),
                SourceStamp::capture_resolved(&source_path(&path).unwrap()).unwrap(),
                bytes.len() as u64,
                Sha256::digest(&bytes).into(),
            )
            .unwrap(),
        );
    }
    let output = engine
        .mux_normalized_pair_candidate(
            inputs
                .try_into()
                .unwrap_or_else(|_| panic!("Expected two transports")),
            DirectoryStamp::capture_resolved(&root).unwrap(),
            token.clone(),
        )
        .await
        .unwrap();
    assert_eq!(engine.media_process_capacity(), (2, 2, 0));
    assert!(
        output
            .closed
            .pumps()
            .iter()
            .all(|pump| pump.transport_complete())
    );
    let candidate = root.join("candidate.nut");
    std::fs::write(&candidate, output.output.stdout).unwrap();
    let probe = fixture::probe(&media.bin, &candidate).await;
    let streams = probe["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 2);
    assert_eq!(streams[0]["codec_name"], "rawvideo");
    assert_eq!(streams[0]["pix_fmt"], "rgba");
    assert_eq!(streams[0]["start_pts"], 0);
    assert_eq!(streams[1]["codec_name"], "pcm_s16le");
    assert_eq!(streams[1]["sample_rate"], "48000");
    assert_eq!(streams[1]["channels"], 1);
    assert_eq!(streams[1]["time_base"], "1/48000");
    assert_eq!(streams[1]["start_pts"], 6_000);

    let compressed_path = root.join("compressed-video.nut");
    let compressed = collect(
        ffmpeg,
        &media.source,
        &["-map", "0:v:0", "-c:v", "mpeg4", "-f", "nut"],
        token,
    )
    .await;
    std::fs::write(&compressed_path, &compressed).unwrap();
    let audio_path = root.join("normalized-1.nut");
    let original_audio = std::fs::read(&audio_path).unwrap();
    let reinput = |slot, path: &Path, bytes: &[u8]| {
        ByteInput::new(
            RelayInputId(slot),
            SourceStamp::capture_resolved(&source_path(path).unwrap()).unwrap(),
            bytes.len() as u64,
            Sha256::digest(bytes).into(),
        )
        .unwrap()
    };
    let result = engine
        .mux_normalized_pair_candidate(
            [
                reinput(0, &compressed_path, &compressed),
                reinput(1, &audio_path, &original_audio),
            ],
            DirectoryStamp::capture_resolved(&root).unwrap(),
            token.clone(),
        )
        .await;
    assert!(matches!(result, Err(err) if err.code == "VERIFICATION_FAILED"));
    assert_eq!(engine.media_process_capacity(), (2, 2, 0));

    // FFprobe can resynchronize or ignore an incomplete trailer. Reject corrupt
    // transport bytes before launching it or the remuxer.
    let video_path = root.join("normalized-0.nut");
    let original_video = std::fs::read(&video_path).unwrap();
    let malformed_path = root.join("malformed-video.nut");
    let mut bad_identifier = original_video.clone();
    bad_identifier[0] ^= 1;
    let mut bad_checksum = original_video.clone();
    let stream_start = bad_checksum
        .windows(8)
        .position(|window| window == b"NS\x11\x40\x5b\xf2\xf9\xdb")
        .unwrap();
    bad_checksum[stream_start - 1] ^= 1;
    for bytes in [
        bad_identifier.as_slice(),
        bad_checksum.as_slice(),
        &original_video[..original_video.len() - 1],
    ] {
        std::fs::write(&malformed_path, bytes).unwrap();
        let result = engine
            .mux_normalized_pair_candidate(
                [
                    reinput(0, &malformed_path, bytes),
                    reinput(1, &audio_path, &original_audio),
                ],
                DirectoryStamp::capture_resolved(&root).unwrap(),
                token.clone(),
            )
            .await;
        assert!(matches!(result, Err(err) if err.code == "VERIFICATION_FAILED"));
    }
    assert_eq!(engine.media_process_capacity(), (2, 2, 0));

    let mut large_video_options = video.to_vec();
    large_video_options.extend(["-vf", "scale=160:120", "-frames:v", "1", "-f", "nut"]);
    let large_video = collect(ffmpeg, &media.source, &large_video_options, token).await;
    let large_video_path = root.join("checksummed-video.nut");
    std::fs::write(&large_video_path, &large_video).unwrap();
    let mut bad_frame_checksum = large_video.clone();
    let index_start = large_video
        .windows(8)
        .rposition(|window| window == b"NX\xdd\x67\x2f\x23\xe6\x4e")
        .unwrap();
    // One RGBA frame precedes the index and its last header byte is a CRC byte.
    bad_frame_checksum[index_start - 160 * 120 * 4 - 1] ^= 1;
    std::fs::write(&malformed_path, &bad_frame_checksum).unwrap();
    let result = engine
        .mux_normalized_pair_candidate(
            [
                reinput(0, &malformed_path, &bad_frame_checksum),
                reinput(1, &audio_path, &original_audio),
            ],
            DirectoryStamp::capture_resolved(&root).unwrap(),
            token.clone(),
        )
        .await;
    assert!(matches!(result, Err(err) if err.code == "VERIFICATION_FAILED"));

    let audition = collect(
        ffmpeg,
        &media.source,
        &[
            "-map",
            "0:a:0",
            "-t",
            "0.105",
            "-c:a",
            "pcm_f32le",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-bsf:a",
            "pcm_rechunk=n=480:p=0",
            "-output_ts_offset",
            "0.125",
            "-f",
            "nut",
            "-write_index",
            "0",
            "-syncpoints",
            "default",
        ],
        token,
    )
    .await;
    let audition_path = root.join("audition-float.nut");
    std::fs::write(&audition_path, &audition).unwrap();
    let audition_pair = engine
        .mux_normalized_pair_candidate(
            [
                reinput(0, &large_video_path, &large_video),
                reinput(1, &audition_path, &audition),
            ],
            DirectoryStamp::capture_resolved(&root).unwrap(),
            token.clone(),
        )
        .await
        .unwrap();
    let audition_pair_path = root.join("audition-pair.nut");
    std::fs::write(&audition_pair_path, audition_pair.output.stdout).unwrap();
    let audition_probe = fixture::probe(&media.bin, &audition_pair_path).await;
    let audition_stream = &audition_probe["streams"][1];
    assert_eq!(audition_stream["codec_name"], "pcm_f32le");
    assert_eq!(audition_stream["sample_fmt"], "flt");
    assert_eq!(audition_stream["sample_rate"], "48000");
    assert_eq!(audition_stream["channels"], 2);
    assert_eq!(audition_stream["start_pts"], 6_000);

    for (options, format, bytes) in [
        (video.as_slice(), "rawvideo", 64 * 48 * 4 * 4),
        (audio.as_slice(), "s16le", 48_000 * 2),
    ] {
        let mut options = options.to_vec();
        options.extend(["-f", format]);
        let expected = collect(ffmpeg, &media.source, &options, token).await;
        let actual = collect(ffmpeg, &candidate, &options, token).await;
        assert_eq!(expected.len(), bytes);
        assert!(
            actual == expected,
            "Normalized {format} output differs from source decode"
        );
    }

    let asset = engine
        .register(media.source.clone(), "fixture".into(), token.clone())
        .await
        .unwrap();
    let source = source_path(&media.source).unwrap();
    let preview = engine
        .preview_registered_frame(
            &asset,
            SourceStamp::capture_resolved(&source).unwrap(),
            0,
            2,
            token.clone(),
        )
        .await
        .unwrap();
    let reference = collect(
        ffmpeg,
        &source,
        &[
            "-map",
            "0:v:0",
            "-vf",
            "select=eq(n\\,2),setpts=0,scale=120:90,pad=160:90:20:0:black,setsar=1,format=rgba",
            "-frames:v",
            "1",
            "-c:v",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
        ],
        token,
    )
    .await;
    assert_eq!(reference.len(), nw_domain::preview::RGBA_BYTES);
    assert!(
        preview == reference,
        "Preview pixels differ from the independently selected frame"
    );
    let audio_preview = engine
        .preview_registered_frame(
            &asset,
            SourceStamp::capture_resolved(&source).unwrap(),
            2,
            2,
            token.clone(),
        )
        .await
        .unwrap_err();
    assert_eq!(audio_preview.code, "INPUT_DENIED");
    let second_audio = ["-map", "0:2", "-c:a", "pcm_s16le"];
    let mut registered_inputs = Vec::new();
    let mut registered_decodes = Vec::new();
    for (slot, (window, index, options, format, unit, range)) in [
        (
            NormalizedWindow::VideoFrames(1..3),
            0,
            video.as_slice(),
            "rawvideo",
            64 * 48 * 4,
            1..3,
        ),
        (
            NormalizedWindow::AudioSamples(1_301..5_101),
            2,
            second_audio.as_slice(),
            "s16le",
            2,
            1_301..5_101,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let window = engine
            .normalize_registered_window_candidate(
                &asset,
                SourceStamp::capture_resolved(&source).unwrap(),
                index,
                window,
                token.clone(),
            )
            .await
            .unwrap();
        let window_path = root.join(format!("window-{index}.nut"));
        std::fs::write(&window_path, &window).unwrap();
        let mut input_options = options.to_vec();
        input_options.extend(["-f", format]);
        let mut output_options = input_options.clone();
        output_options[1] = "0:0";
        let expected = collect(ffmpeg, &media.source, &input_options, token).await;
        let actual = collect(ffmpeg, &window_path, &output_options, token).await;
        assert!(
            actual.as_slice() == &expected[range.start * unit..range.end * unit],
            "Decoded window differs from registered stream {index}"
        );
        let probe = fixture::probe(&media.bin, &window_path).await;
        let streams = probe["streams"].as_array().unwrap();
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0]["start_pts"], 0);
        registered_inputs.push(
            ByteInput::new(
                RelayInputId(slot as u8),
                SourceStamp::capture_resolved(&source_path(&window_path).unwrap()).unwrap(),
                window.len() as u64,
                Sha256::digest(&window).into(),
            )
            .unwrap(),
        );
        input_options[1] = if slot == 0 { "0:v:0" } else { "0:a:0" };
        registered_decodes.push((input_options, actual));
    }
    let paired = engine
        .mux_normalized_pair_candidate(
            registered_inputs
                .try_into()
                .unwrap_or_else(|_| panic!("Expected two normalized registered windows")),
            DirectoryStamp::capture_resolved(&root).unwrap(),
            token.clone(),
        )
        .await
        .unwrap();
    let paired_path = root.join("registered-pair.nut");
    std::fs::write(&paired_path, paired.output.stdout).unwrap();
    for (options, expected) in registered_decodes {
        let actual = collect(ffmpeg, &paired_path, &options, token).await;
        assert!(
            actual == expected,
            "Paired registration changed decoded media"
        );
    }
    let other_path = root.join("different-physical-source.mkv");
    std::fs::copy(&source, &other_path).unwrap();
    let error = engine
        .normalize_registered_window_candidate(
            &asset,
            SourceStamp::capture_resolved(&other_path).unwrap(),
            0,
            NormalizedWindow::VideoFrames(0..1),
            token.clone(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, "SOURCE_CHANGED");
    assert_eq!(engine.media_process_capacity(), (2, 2, 0));
}

fn observed_tag<'a>(value: &'a serde_json::Value, name: &str) -> Option<&'a str> {
    value
        .as_object()?
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))?
        .1
        .as_str()
}
#[tokio::test]
#[ignore = "Requires CI-built FFmpeg fixture profile; executed by the hosted media job"]
async fn actual_copy_and_order_metadata_remux() {
    nw_platform::init_logging();
    let media = fixture::generate().await;
    let source = media.source.clone();
    let directory = &media.directory;
    let ffmpeg = media.bin.join("ffmpeg");
    let ffprobe = media.bin.join("ffprobe");
    let engine = Engine::new(ffmpeg.clone(), ffprobe.clone()).await.unwrap();
    let token = CancellationToken::new();
    check_registered_stills(&engine, &media, &token).await;
    let scenes = scene_analysis::exercise(&engine, directory.path(), &token).await;
    check_normalized_pair(&engine, &media, &token).await;
    mixed_render::exercise(&engine, &media, &token).await;
    let edited_gif = gif_export::exercise(&engine, &media, &token).await;
    eprintln!("Edited two-range GIF: {edited_gif}");
    let edited_frame = mixed_render::anamorphic::exercise(&engine, &media, &token).await;
    eprintln!("Edited sequence frame: {edited_frame}");
    let matrix_crop =
        mixed_render::anamorphic::display_matrix::exercise(&engine, &media, &token).await;
    eprintln!("Display matrix and authored crop: {matrix_crop}");
    let monitor_workspace =
        nw_platform::security::private_directory(&directory.path().join("monitor-fixture"))
            .unwrap();
    let scopes = signal_scopes::exercise(&engine, &monitor_workspace, &token).await;
    let range = native_range_estimate::exercise(&engine, &media, &token).await;
    eprintln!("Original video range samples: {range}");
    hosted_fixture_receipt::emit(
        "media-engine",
        &ffmpeg,
        &ffprobe,
        serde_json::json!({"scene-scan": scenes, "signal-scopes": scopes}),
    );
    affine_picture::exercise(&engine, &monitor_workspace, &token).await;
    native_preview::exercise(&engine, &token).await;
    let seek_source = directory.path().join("seek-index-é-索引.mp4");
    nw_platform::process::run(
        &ffmpeg,
        &[
            "-hide_banner".into(),
            "-nostdin".into(),
            "-v".into(),
            "error".into(),
            "-i".into(),
            source.to_str().unwrap().into(),
            "-map".into(),
            "0:v:0".into(),
            "-c:v".into(),
            "mpeg4".into(),
            "-f".into(),
            "mp4".into(),
            seek_source.to_str().unwrap().into(),
        ],
        std::time::Duration::from_secs(30),
        4096,
        token.clone(),
    )
    .await
    .unwrap();
    let seek_bytes = std::fs::read(&seek_source).unwrap();
    let mdat = seek_bytes
        .windows(4)
        .position(|bytes| bytes == b"mdat")
        .unwrap();
    let moov = seek_bytes
        .windows(4)
        .position(|bytes| bytes == b"moov")
        .unwrap();
    assert!(
        mdat < moov,
        "The fixture must require a backward seek after its tail index"
    );
    let seek_asset = engine
        .register(seek_source.clone(), "fixture-owner".into(), token.clone())
        .await
        .unwrap();
    assert_eq!(
        seek_asset.identity.path,
        std::fs::canonicalize(&seek_source)
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert_eq!(seek_asset.probe.streams.len(), 1);
    assert_eq!(seek_asset.probe.streams[0].codec, "mpeg4");
    let seek_remux = directory.path().join("seek-index-remux.mkv");
    let mut seek_intent = rules();
    seek_intent.audio_selection.no_match = NoMatch::AllowEmpty;
    seek_intent.preservation.global_tags = false;
    let seek_plan = engine
        .clean_plan(seek_asset, &seek_remux, &seek_intent, "fixture-owner")
        .unwrap();
    assert_eq!(seek_plan.resolution.action, CleanAction::Remux);
    engine.execute(&seek_plan, token.clone()).await.unwrap();
    let observed = fixture::probe(&media.bin, &seek_remux).await;
    assert_eq!(observed["streams"][0]["codec_name"], "mpeg4");
    for extension in ["mov", "mp4"] {
        let original = directory
            .path()
            .join(format!("original-two-video.{extension}"));
        nw_platform::process::run(
            &ffmpeg,
            &[
                "-hide_banner".into(),
                "-nostdin".into(),
                "-v".into(),
                "error".into(),
                "-i".into(),
                source.to_str().unwrap().into(),
                "-map".into(),
                "0:v:0".into(),
                "-map".into(),
                "0:v:0".into(),
                "-c:v".into(),
                "mpeg4".into(),
                "-map_metadata".into(),
                "-1".into(),
                "-map_metadata:s".into(),
                "-1".into(),
                "-f".into(),
                extension.into(),
                original.to_str().unwrap().into(),
            ],
            std::time::Duration::from_secs(30),
            4096,
            token.clone(),
        )
        .await
        .unwrap();
        let original_asset = engine
            .register(original.clone(), "fixture-owner".into(), token.clone())
            .await
            .unwrap();
        assert_eq!(original_asset.probe.streams.len(), 2);
        let mut unchanged = rules();
        unchanged.audio_selection.selector = Selector::None;
        unchanged.subtitle_selection.selector = Selector::None;
        let same_container = directory.path().join(format!(
            "original-case-copy.{}",
            extension.to_ascii_uppercase()
        ));
        let copy_plan = engine
            .clean_plan(
                original_asset.clone(),
                &same_container,
                &unchanged,
                "fixture-owner",
            )
            .unwrap();
        assert_eq!(copy_plan.resolution.action, CleanAction::CopyUnchanged);
        engine.execute(&copy_plan, token.clone()).await.unwrap();
        assert_eq!(
            std::fs::read(&original).unwrap(),
            std::fs::read(&same_container).unwrap()
        );
        let mut intent = rules();
        intent.audio_selection.selector = Selector::None;
        intent.subtitle_selection.selector = Selector::None;
        intent.preservation.additional_video = false;
        intent.stream_tag_patches = vec![StreamTagPatch {
            kind: StreamKind::Video,
            source_indices: vec![0],
            original_languages: vec![],
            language: TagPatch::Set {
                value: "eng".into(),
            },
            title: TagPatch::Set {
                value: "Reviewed original-container video".into(),
            },
        }];
        let output = directory
            .path()
            .join(format!("original-family-clean.{extension}"));
        let original_plan = engine
            .clean_plan(original_asset, &output, &intent, "fixture-owner")
            .unwrap();
        assert_eq!(original_plan.resolution.action, CleanAction::Remux);
        assert!(
            original_plan
                .argv_template
                .windows(2)
                .any(|args| args == ["-f", extension])
        );
        assert!(
            original_plan
                .verification_scope
                .contains("Original-family MOV/MP4")
        );
        let result = engine.execute(&original_plan, token.clone()).await.unwrap();
        assert!(result.1.contains("Full packet read"));
        let observed = fixture::probe(&media.bin, &output).await;
        assert_eq!(observed["streams"].as_array().unwrap().len(), 1);
        assert_eq!(observed["streams"][0]["codec_name"], "mpeg4");
        assert_eq!(observed["streams"][0]["tags"]["language"], "eng");
        assert_eq!(
            observed["streams"][0]["tags"]["name"],
            "Reviewed original-container video"
        );
        assert_eq!(
            observed["format"]["tags"]["major_brand"],
            original_plan.source.probe.global_tags["major_brand"]
        );
        let second_asset = engine
            .register(output.clone(), "fixture-owner".into(), token.clone())
            .await
            .unwrap();
        assert_eq!(
            second_asset.probe.streams[0].tags["title"],
            "Reviewed original-container video"
        );
        assert_eq!(
            second_asset.probe.stream_details[&0]["tags"]["name"],
            "Reviewed original-container video"
        );
        let mut second_intent = intent.clone();
        second_intent.stream_tag_patches[0].language = TagPatch::Set {
            value: "jpn".into(),
        };
        second_intent.stream_tag_patches[0].title = TagPatch::Keep;
        let second_output = directory
            .path()
            .join(format!("original-family-roundtrip.{extension}"));
        let second_plan = engine
            .clean_plan(
                second_asset,
                &second_output,
                &second_intent,
                "fixture-owner",
            )
            .unwrap();
        engine.execute(&second_plan, token.clone()).await.unwrap();
        let second_probe = fixture::probe(&media.bin, &second_output).await;
        assert_eq!(second_probe["streams"][0]["tags"]["language"], "jpn");
        assert_eq!(
            second_probe["streams"][0]["tags"]["name"],
            "Reviewed original-container video"
        );
        let mut unsupported = intent.clone();
        unsupported.preservation.stream_tags = false;
        assert_eq!(
            engine
                .clean_plan(
                    original_plan.source.clone(),
                    &directory
                        .path()
                        .join(format!("unqualified-strip.{extension}")),
                    &unsupported,
                    "fixture-owner"
                )
                .unwrap_err()
                .code,
            "INCOMPATIBLE_PRESERVATION",
        );
    }
    let disguised = directory.path().join("renamed-manifest.mp4");
    std::fs::write(
        &disguised,
        b"ffconcat version 1.0\nfile '/unauthorized/sibling.mkv'\n",
    )
    .unwrap();
    assert_eq!(
        engine
            .register(disguised, "fixture-owner".into(), token.clone())
            .await
            .unwrap_err()
            .code,
        "INPUT_ROUTE_REQUIRED"
    );
    let asset = engine
        .register(source.clone(), "fixture-owner".into(), token.clone())
        .await
        .unwrap();
    let copy = directory.path().join("copy.mkv");
    let plan = engine
        .clean_plan(asset.clone(), &copy, &rules(), "fixture-owner")
        .unwrap();
    assert_eq!(plan.resolution.action, CleanAction::CopyUnchanged);
    let mut changed_engine = engine.clone();
    changed_engine.ffmpeg.sha256 = "different-component".into();
    assert_eq!(
        changed_engine
            .execute(&plan, token.clone())
            .await
            .unwrap_err()
            .code,
        "COMPONENT_CHANGED"
    );
    assert!(!copy.exists());
    let publication_links = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let retained_links = publication_links.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let retained = retained_links.clone();
        Box::pin(async move {
            match event {
                nw_engine::ExecutionEvent::StagingIntent(intent) => {
                    retained
                        .lock()
                        .unwrap()
                        .push(std::path::PathBuf::from(intent.payload));
                }
                nw_engine::ExecutionEvent::Fence(publication) => {
                    retained
                        .lock()
                        .unwrap()
                        .push(std::path::PathBuf::from(publication.proof));
                }
                _ => {}
            }
            Ok(())
        })
    });
    let (artifact, verification, _) = engine
        .execute_observed(&plan, token.clone(), "held-directory-copy", observer)
        .await
        .unwrap();
    {
        let links = publication_links.lock().unwrap();
        assert_eq!(links.len(), 2);
        for link in links.iter() {
            assert!(nw_platform::files::same_object(link, &copy).unwrap());
            assert_eq!(
                std::fs::read(link).unwrap(),
                std::fs::read(&source).unwrap()
            );
        }
    }
    assert!(artifact.is_some());
    assert!(verification.contains("Full byte"));
    assert_eq!(
        std::fs::read(&source).unwrap(),
        std::fs::read(&copy).unwrap()
    );
    let mut clean = rules();
    clean.audio_order = vec![2, 1];
    clean.stream_tag_patches = vec![StreamTagPatch {
        kind: StreamKind::Audio,
        source_indices: vec![2],
        original_languages: vec![],
        language: TagPatch::Keep,
        title: TagPatch::Set {
            value: "Persian first".into(),
        },
    }];
    let remux = directory.path().join("remux.mkv");
    let plan = engine
        .clean_plan(asset, &remux, &clean, "fixture-owner")
        .unwrap();
    assert_eq!(plan.resolution.action, CleanAction::Remux);
    assert!(
        plan.argv_template
            .windows(2)
            .any(|pair| pair == ["-i", "fd:"])
    );
    assert!(
        plan.argv_template
            .windows(2)
            .any(|pair| pair == ["-protocol_whitelist", "fd"])
    );
    assert!(!plan.argv_template.contains(&plan.source.identity.path));
    let mut old_route = plan.clone();
    for argument in &mut old_route.argv_template {
        if argument == "fd:" {
            *argument = old_route.source.identity.path.clone();
        }
    }
    for option in ["-fd", "-blocksize"] {
        let index = old_route
            .argv_template
            .iter()
            .position(|argument| argument == option)
            .unwrap();
        old_route.argv_template.drain(index..index + 2);
    }
    let whitelist = old_route
        .argv_template
        .iter()
        .position(|argument| argument == "-protocol_whitelist")
        .unwrap();
    old_route.argv_template[whitelist + 1] = "file".into();
    old_route.hash = nw_engine::plan_digest(&old_route).unwrap();
    assert_eq!(
        engine
            .execute(&old_route, token.clone())
            .await
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );
    assert!(
        !remux.exists(),
        "A current digest does not reactivate an obsolete pathname-input route"
    );
    let (_, verification, _) = engine.execute(&plan, token.clone()).await.unwrap();
    assert!(verification.contains("Full packet read"));
    let json = fixture::probe(&media.bin, &remux).await;
    let streams = json["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 3);
    assert_eq!(streams[1]["tags"]["language"], "fas");
    assert_eq!(streams[1]["tags"]["title"], "Persian first");
    assert_eq!(streams[2]["tags"]["language"], "eng");
    assert_eq!(
        observed_tag(&streams[2]["tags"], "review_note"),
        Some("PRESERVE-ME-STREAM-TAG")
    );
    assert_eq!(
        observed_tag(&json["format"]["tags"], "artist"),
        Some("Fixture artist")
    );
    assert!(
        observed_tag(&json["format"]["tags"], "creation_time")
            .unwrap()
            .starts_with("2024-01-02T03:04:05")
    );
    let stripped = directory.path().join("stripped.mkv");
    let mut strip = clean.clone();
    strip.preservation.stream_tags = false;
    strip.preservation.global_tags = false;
    let strip_plan = engine
        .clean_plan(plan.source.clone(), &stripped, &strip, "fixture-owner")
        .unwrap();
    engine.execute(&strip_plan, token.clone()).await.unwrap();
    let stripped_probe = fixture::probe(&media.bin, &stripped).await;
    for stream in stripped_probe["streams"].as_array().unwrap() {
        assert!(observed_tag(&stream["tags"], "review_note").is_none());
    }
    assert!(observed_tag(&stripped_probe["format"]["tags"], "artist").is_none());
    assert!(observed_tag(&stripped_probe["format"]["tags"], "creation_time").is_none());
    let changed_tag = directory.path().join("changed-tag.mkv");
    let tag_plan = engine
        .clean_plan(plan.source.clone(), &changed_tag, &clean, "fixture-owner")
        .unwrap();
    let staged_tag = std::sync::Arc::new(std::sync::Mutex::new(None::<std::path::PathBuf>));
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let staged = staged_tag.clone();
        Box::pin(async move {
            match event {
                nw_engine::ExecutionEvent::Prepared(args) => {
                    let mut path = staged.lock().unwrap();
                    if path.is_none() {
                        *path = args.last().map(std::path::PathBuf::from);
                    }
                }
                nw_engine::ExecutionEvent::Verifying => {
                    let path = staged.lock().unwrap().clone().unwrap();
                    let bytes = std::fs::read(&path).unwrap();
                    let marker = b"PRESERVE-ME-STREAM-TAG";
                    let position = bytes
                        .windows(marker.len())
                        .position(|bytes| bytes == marker)
                        .unwrap();
                    use std::io::{Seek, SeekFrom, Write};
                    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
                    file.seek(SeekFrom::Start(position as u64)).unwrap();
                    file.write_all(b"X").unwrap();
                    file.sync_all().unwrap();
                }
                _ => {}
            }
            Ok(())
        })
    });
    let rejected = engine
        .execute_observed(&tag_plan, token.clone(), "tag-fixture", observer)
        .await
        .unwrap_err();
    assert_eq!(rejected.code, "VERIFICATION_FAILED");
    assert!(rejected.message.contains("review_note"));
    assert!(
        !changed_tag.exists(),
        "A changed authored tag must fail even when every media packet is unchanged"
    );
    let corrupt = directory.path().join("corrupt.mkv");
    let corrupt_plan = engine
        .clean_plan(plan.source.clone(), &corrupt, &clean, "fixture-owner")
        .unwrap();
    let staging = std::sync::Arc::new(std::sync::Mutex::new(None::<std::path::PathBuf>));
    let probe = ffprobe.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let staging = staging.clone();
        let probe = probe.clone();
        Box::pin(async move {
            match event {
                nw_engine::ExecutionEvent::StagingIntent(intent) => {
                    assert!(
                        !std::path::Path::new(&intent.directory).exists(),
                        "Durable staging intent must precede workspace creation"
                    );
                    assert!(!std::path::Path::new(&intent.payload).exists());
                }
                nw_engine::ExecutionEvent::Prepared(args) => {
                    let mut current = staging.lock().unwrap();
                    if current.is_none() {
                        *current = args.last().map(std::path::PathBuf::from);
                    }
                }
                nw_engine::ExecutionEvent::Verifying => {
                    let path = staging.lock().unwrap().clone().unwrap();
                    let result = nw_platform::process::run(
                        &probe,
                        &[
                            "-v".into(),
                            "error".into(),
                            "-show_packets".into(),
                            "-show_entries".into(),
                            "packet=stream_index,pos,size".into(),
                            "-of".into(),
                            "json".into(),
                            path.to_str().unwrap().into(),
                        ],
                        std::time::Duration::from_secs(30),
                        1024 * 1024,
                        CancellationToken::new(),
                    )
                    .await
                    .unwrap();
                    let observed: serde_json::Value =
                        serde_json::from_slice(&result.stdout).unwrap();
                    let packet = observed["packets"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|packet| packet["stream_index"] == 1)
                        .unwrap();
                    let number = |value: &serde_json::Value| {
                        value
                            .as_u64()
                            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                            .unwrap()
                    };
                    let offset = number(&packet["pos"]) + number(&packet["size"]) / 2;
                    use std::io::{Read, Seek, SeekFrom, Write};
                    let mut file = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(path)
                        .unwrap();
                    file.seek(SeekFrom::Start(offset)).unwrap();
                    let mut byte = [0u8];
                    file.read_exact(&mut byte).unwrap();
                    byte[0] ^= 1;
                    file.seek(SeekFrom::Start(offset)).unwrap();
                    file.write_all(&byte).unwrap();
                    file.sync_all().unwrap();
                }
                _ => {}
            }
            Ok(())
        })
    });
    let rejected = engine
        .execute_observed(&corrupt_plan, token, "corrupt-fixture", observer)
        .await
        .unwrap_err();
    assert_eq!(rejected.code, "VERIFICATION_FAILED");
    assert!(rejected.message.contains("packet"));
    assert!(
        !corrupt.exists(),
        "Structurally valid changed packet bytes must never publish"
    );
    let persisted_source = directory.path().join("registered-source.mkv");
    std::fs::copy(&source, &persisted_source).unwrap();
    let registered = engine
        .register(
            persisted_source.clone(),
            "fixture-owner".into(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let persisted_output = directory.path().join("registered-copy.mkv");
    let reviewed = engine
        .clean_plan(
            registered.clone(),
            &persisted_output,
            &rules(),
            "fixture-owner",
        )
        .unwrap();
    let retained = directory.path().join("registered-original.mkv");
    std::fs::rename(&persisted_source, &retained).unwrap();
    std::fs::copy(&retained, &persisted_source).unwrap();
    assert_eq!(
        std::fs::read(&retained).unwrap(),
        std::fs::read(&persisted_source).unwrap()
    );
    assert_eq!(
        engine
            .clean_plan(registered, &persisted_output, &rules(), "fixture-owner")
            .unwrap_err()
            .code,
        "SOURCE_CHANGED"
    );
    let restarted_engine = Engine::new(ffmpeg.clone(), ffprobe.clone()).await.unwrap();
    assert_eq!(
        restarted_engine
            .execute(&reviewed, CancellationToken::new())
            .await
            .unwrap_err()
            .code,
        "SOURCE_CHANGED"
    );
    assert!(!persisted_output.exists());
    let fresh = restarted_engine
        .register(
            persisted_source.clone(),
            "fixture-owner".into(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(fresh.identity, reviewed.source.identity);
    assert_ne!(fresh.source_object, reviewed.source.source_object);
    let fresh_plan = restarted_engine
        .clean_plan(fresh, &persisted_output, &rules(), "fixture-owner")
        .unwrap();
    assert_ne!(fresh_plan.hash, reviewed.hash);
    restarted_engine
        .execute(&fresh_plan, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(&persisted_source).unwrap(),
        std::fs::read(&persisted_output).unwrap()
    );
    let reviewed_parent = directory.path().join("reviewed-exports");
    std::fs::create_dir(&reviewed_parent).unwrap();
    let parent_output = reviewed_parent.join("original-parent-copy.mkv");
    let parent_plan = engine
        .clean_plan(
            plan.source.clone(),
            &parent_output,
            &rules(),
            "fixture-owner",
        )
        .unwrap();
    let retained_parent = directory.path().join("original-reviewed-exports");
    std::fs::rename(&reviewed_parent, &retained_parent).unwrap();
    let missing_parent = engine
        .execute(&parent_plan, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(missing_parent.code, "TARGET_CHANGED");
    std::fs::create_dir(&reviewed_parent).unwrap();
    let changed_parent = engine
        .execute(&parent_plan, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(changed_parent.code, "TARGET_CHANGED");
    assert!(!parent_output.exists());
    assert!(
        std::fs::read_dir(&reviewed_parent)
            .unwrap()
            .next()
            .is_none()
    );
    assert!(
        std::fs::read_dir(&retained_parent)
            .unwrap()
            .next()
            .is_none()
    );
    let fresh_parent_plan = engine
        .clean_plan(
            plan.source.clone(),
            &parent_output,
            &rules(),
            "fixture-owner",
        )
        .unwrap();
    assert_ne!(fresh_parent_plan.hash, parent_plan.hash);
    engine
        .execute(&fresh_parent_plan, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(&source).unwrap(),
        std::fs::read(&parent_output).unwrap()
    );

    let claim_output = reviewed_parent.join("claim-race.mkv");
    let claim_plan = engine
        .clean_plan(
            plan.source.clone(),
            &claim_output,
            &rules(),
            "fixture-owner",
        )
        .unwrap();
    let fence_entered = std::sync::Arc::new(tokio::sync::Notify::new());
    let resume = std::sync::Arc::new(tokio::sync::Notify::new());
    let entered = fence_entered.clone();
    let resume_first = resume.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let entered = entered.clone();
        let resume = resume_first.clone();
        Box::pin(async move {
            if matches!(event, nw_engine::ExecutionEvent::Fence(_)) {
                entered.notify_one();
                resume.notified().await;
            }
            Ok(())
        })
    });
    let first_engine = engine.clone();
    let first_plan = claim_plan.clone();
    let first = tokio::spawn(async move {
        first_engine
            .execute_observed(
                &first_plan,
                CancellationToken::new(),
                "claim-owner-a",
                observer,
            )
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(10), fence_entered.notified())
        .await
        .expect("First publication fence deadline");
    let expected_parent = claim_plan
        .required_rights
        .as_ref()
        .unwrap()
        .output_create
        .parent_object
        .as_ref()
        .unwrap();
    let probe = nw_platform::claims::Destination::reviewed(&claim_output, expected_parent).unwrap();
    match nw_platform::claims::DestinationClaims::try_acquire(vec![probe]) {
        Err(error) => assert_eq!(error.code, "PUBLICATION_BUSY"),
        Ok(_) => panic!("The first publication fence must retain its cross-root destination claim"),
    }
    let second_verifying = std::sync::Arc::new(tokio::sync::Notify::new());
    let reached = second_verifying.clone();
    let fences = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let second_fences = fences.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let reached = reached.clone();
        let fences = second_fences.clone();
        Box::pin(async move {
            match event {
                nw_engine::ExecutionEvent::Verifying => reached.notify_one(),
                nw_engine::ExecutionEvent::Fence(_) => {
                    fences.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                }
                _ => {}
            }
            Ok(())
        })
    });
    let second_engine = engine.clone();
    let second_plan = claim_plan.clone();
    let cancellation = CancellationToken::new();
    let second_token = cancellation.clone();
    let second = tokio::spawn(async move {
        second_engine
            .execute_observed(&second_plan, second_token, "claim-owner-b", observer)
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        second_verifying.notified(),
    )
    .await
    .expect("Contending verification deadline");
    cancellation.cancel();
    let cancelled = tokio::time::timeout(std::time::Duration::from_secs(5), second)
        .await
        .expect("Contending publication cancellation deadline")
        .unwrap()
        .unwrap_err();
    assert_eq!(cancelled.code, "CANCELLED");
    assert_eq!(fences.load(std::sync::atomic::Ordering::Acquire), 0);
    assert!(!claim_output.exists());
    resume.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(10), first)
        .await
        .expect("Winning publication deadline")
        .unwrap()
        .unwrap();
    assert_eq!(
        std::fs::read(&source).unwrap(),
        std::fs::read(&claim_output).unwrap()
    );

    for (label, mut intent) in [("copy", rules()), ("remux", rules())] {
        if label == "remux" {
            intent.stream_tag_patches = vec![StreamTagPatch {
                kind: StreamKind::Audio,
                source_indices: vec![2],
                original_languages: vec![],
                language: TagPatch::Keep,
                title: TagPatch::Set {
                    value: "Reviewed file times remux".into(),
                },
            }];
        }
        let output = reviewed_parent.join(format!("required-times-{label}.mkv"));
        let time_plan = engine
            .clean_plan_with_file_times_at(
                plan.source.clone(),
                &output,
                &intent,
                nw_domain::file_times::FileTimeRequest::RequireReviewed,
                "fixture-owner",
                nw_platform::epoch_seconds(),
            )
            .unwrap();
        let expected = match time_plan.file_times.as_ref().unwrap() {
            nw_domain::file_times::FileTimePlan::RequireReviewed { times } => times.clone(),
            _ => unreachable!(),
        };
        engine
            .execute(&time_plan, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(
            nw_platform::file_times::capture_metadata(&std::fs::metadata(&output).unwrap())
                .unwrap(),
            expected,
        );
        if label == "copy" {
            assert_eq!(
                std::fs::read(&source).unwrap(),
                std::fs::read(&output).unwrap()
            );
        }
    }
    let replaced_output = directory.path().join("physical-replacement.mkv");
    let replacement_plan = engine
        .clean_plan(
            plan.source.clone(),
            &replaced_output,
            &clean,
            "fixture-owner",
        )
        .unwrap();
    let original_source = source.clone();
    let retained_source = directory.path().join("retained-original.mkv");
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let source = original_source.clone();
        let retained = retained_source.clone();
        Box::pin(async move {
            if let nw_engine::ExecutionEvent::Prepared(_) = event {
                std::fs::rename(&source, &retained).unwrap();
                std::fs::copy(&retained, &source).unwrap();
                assert_eq!(
                    std::fs::read(&source).unwrap(),
                    std::fs::read(&retained).unwrap()
                );
            }
            Ok(())
        })
    });
    let rejected = engine
        .execute_observed(
            &replacement_plan,
            CancellationToken::new(),
            "source-replacement-fixture",
            observer,
        )
        .await
        .unwrap_err();
    assert_eq!(rejected.code, "SOURCE_CHANGED");
    assert!(!replaced_output.exists());
    assert_eq!(
        engine.media_process_capacity(),
        (2, 2, 0),
        "No process was spawned; changed-input admission must return capacity"
    );
}

#[tokio::test]
#[ignore = "Requires CI-built FFmpeg fixture profile; executed by the hosted media job"]
async fn actual_remux_progress_is_reported_without_announcing_verified_output() {
    use nw_domain::execution::RemuxProgress;
    use std::sync::{Arc, Mutex};
    let media = fixture::generate().await;
    let engine = Engine::new(media.bin.join("ffmpeg"), media.bin.join("ffprobe"))
        .await
        .unwrap();
    let token = CancellationToken::new();
    let asset = engine
        .register(
            media.source.clone(),
            "progress-fixture".into(),
            token.clone(),
        )
        .await
        .unwrap();
    let mut intent = rules();
    intent.audio_selection.selector = Selector::SourceIndices { values: vec![1] };
    let output = media.directory.path().join("measured-remux.mkv");
    let plan = engine
        .clean_plan(asset, &output, &intent, "progress-fixture")
        .unwrap();
    assert_eq!(plan.resolution.action, CleanAction::Remux);
    assert!(
        plan.argv_template
            .windows(2)
            .any(|pair| pair[0] == "-progress" && pair[1] == "pipe:1")
    );
    let facts = Arc::new(Mutex::new(Vec::<RemuxProgress>::new()));
    let observed = facts.clone();
    let target = output.clone();
    let observer: nw_engine::Observer = Arc::new(move |event| {
        let facts = observed.clone();
        let target = target.clone();
        Box::pin(async move {
            if let nw_engine::ExecutionEvent::RemuxProgress(progress) = event {
                assert!(
                    !target.exists(),
                    "Process progress must precede verified publication"
                );
                progress.validate().unwrap();
                facts.lock().unwrap().push(progress);
            }
            Ok(())
        })
    });
    let (artifact, verification, _) = engine
        .execute_observed(&plan, token, "measured-remux", observer)
        .await
        .unwrap();
    let artifact = artifact.unwrap();
    assert!(verification.contains("packet"));
    {
        let facts = facts.lock().unwrap();
        let last = facts
            .last()
            .expect("The actual FFmpeg process must emit its report");
        assert!(last.process_progress_ended);
        assert_eq!(last.output_bytes.as_deref(), Some(artifact.bytes.as_str()));
    }
    let actual = fixture::probe(&media.bin, &output).await;
    assert_eq!(actual["streams"].as_array().unwrap().len(), 2);
    assert_eq!(actual["streams"][1]["tags"]["language"], "eng");
}
