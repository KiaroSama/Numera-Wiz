//! Verify the same owner-produced program in the native presentation decoder.
use nw_domain::{
    artifacts::ARTIFACT_CHUNK_BYTES,
    download::SaveControl,
    time::{Rational, TimeRange},
};
use nw_engine::{Engine, NativePreviewPipe, NativePreviewProfile};
use nw_platform::download::ProgramPreviewCopy;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) async fn exercise(components: &Path, encoded: &[u8]) -> Value {
    let engine = Engine::new(components.join("ffmpeg"), components.join("ffprobe"))
        .await
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("never-published.mp4");
    let mut copy = ProgramPreviewCopy::create(&destination).unwrap();
    for chunk in encoded.chunks(ARTIFACT_CHUNK_BYTES) {
        copy.write(chunk).unwrap();
    }
    let input = copy.finish_playback(&SaveControl::default()).unwrap();
    assert!(!destination.exists());

    let t = |num, den| Rational::new(num, den).unwrap();
    let profile = NativePreviewProfile {
        generation: 1,
        range: TimeRange {
            start: Rational::ZERO,
            end: t(6, 1),
        },
        frame_rate: t(24, 1),
        width: 320,
        height: 180,
        audio: true,
    };
    let token = CancellationToken::new();
    let (mut pipe, sink) = NativePreviewPipe::start_retained(profile, &token).unwrap();
    let decoding = engine.decode_verified_program(input, profile, sink, pipe.cancellation());
    let presentation = async {
        let mut picture = 0;
        let mut sound = 0;
        let mut ended = [false; 2];
        while ended != [true; 2] {
            let (stream, packet) = tokio::select! {
                frame = pipe.video.recv(), if !ended[0] => (0, frame),
                frame = pipe.audio.recv(), if !ended[1] => (1, frame),
            };
            match (stream, packet) {
                (0, Some(packet)) => {
                    assert_eq!(packet.pts, t(picture, 24));
                    assert_eq!(packet.bytes.len(), 320 * 180 * 4);
                    if picture == 132 {
                        let (pixels, remainder) = packet.bytes.as_chunks::<4>();
                        assert!(remainder.is_empty());
                        assert!(
                            pixels
                                .iter()
                                .all(|pixel| pixel[..3].iter().all(|channel| *channel <= 8)
                                    && pixel[3] == 255)
                        );
                    }
                    picture += 1;
                }
                (1, Some(packet)) => {
                    assert_eq!(packet.pts, t(sound, 48_000));
                    let (samples, remainder) = packet.bytes.as_chunks::<8>();
                    assert!(remainder.is_empty());
                    sound += samples.len() as i64;
                    pipe.advance(profile.generation, packet.pts).unwrap();
                }
                (index, None) => ended[index] = true,
                _ => unreachable!(),
            }
        }
        (picture, sound)
    };
    let (decoded, counts) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(decoding, presentation)
    })
    .await
    .unwrap();
    decoded.unwrap();
    assert_eq!(counts, (144, 288_000));
    let summary = pipe.settled().await.unwrap();
    assert_eq!(summary.late_video_frames, 0);

    let range = TimeRange {
        start: Rational::ZERO,
        end: t(600, 1),
    };
    let admitted = NativePreviewProfile { range, ..profile };
    assert!(NativePreviewPipe::start(admitted, &token).is_err());
    let excess = NativePreviewProfile {
        range: TimeRange {
            end: t(601, 1),
            ..range
        },
        ..profile
    };
    assert!(NativePreviewPipe::start_retained(excess, &token).is_err());
    let (pipe, sink) = NativePreviewPipe::start_retained(admitted, &token).unwrap();
    pipe.cancellation().cancel();
    drop(sink);
    assert_eq!(pipe.settled().await.unwrap_err().code, "CANCELLED");
    json!({"frames": counts.0,"stereo_sample_frames": counts.1,"black_frame_at_132":true,
        "decoder_component_sha256":engine.ffmpeg.sha256,"max_range_seconds":600})
}
