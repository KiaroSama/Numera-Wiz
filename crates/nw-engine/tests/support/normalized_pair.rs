//! Native sample windows, normalized sessions, and held process lifecycle.
use super::fixture;
use nw_engine::Engine;
use tokio_util::sync::CancellationToken;

pub(super) async fn check_normalized_pair(
    engine: &Engine,
    media: &fixture::Media,
    token: &CancellationToken,
) {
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
