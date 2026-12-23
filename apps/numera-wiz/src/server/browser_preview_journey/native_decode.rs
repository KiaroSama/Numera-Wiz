//! Verify the same owner-produced program in the native presentation decoder.
use nw_domain::{
    artifacts::ARTIFACT_CHUNK_BYTES,
    download::SaveControl,
    preview::program_delivery::PROGRAM_AUDIO_RATE,
    time::{Rational, TimeRange},
};
use nw_engine::{Engine, NativePreviewPipe, NativePreviewProfile};
use nw_platform::download::{ProgramPreviewCopy, VerifiedProgramInput};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

fn t(num: i64, den: i64) -> Rational {
    Rational::new(num, den).unwrap()
}

pub(super) async fn exercise(components: &Path, encoded: &[u8]) -> Value {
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
    let (counts, _, sha256, _) = decode(components, encoded, profile, Some(132)).await;
    assert_eq!(counts, (144, 288_000));
    let range = TimeRange {
        start: Rational::ZERO,
        end: t(600, 1),
    };
    let admitted = NativePreviewProfile { range, ..profile };
    let token = CancellationToken::new();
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
        "decoder_component_sha256":sha256,"max_range_seconds":600})
}

pub(super) async fn exercise_fractional(
    components: &Path,
    encoded: &[u8],
    range: TimeRange,
) -> Value {
    let profile = NativePreviewProfile {
        generation: 1,
        range,
        frame_rate: t(30_000, 1_001),
        width: 320,
        height: 180,
        audio: true,
    };
    let (counts, peaks, sha256, _) = decode(components, encoded, profile, None).await;
    assert_eq!(counts, (37, 59_259));
    assert!(
        peaks.into_iter().all(|peak| (0.06..0.2).contains(&peak)),
        "{peaks:?}"
    );
    json!({"frames":counts.0,"stereo_sample_frames":counts.1,
        "left_peak":peaks[0],"right_peak":peaks[1],"decoder_component_sha256":sha256})
}

pub(super) async fn exercise_hd(
    components: &Path,
    encoded: &[u8],
    compact: &[u8],
    compact_upscale: &[u8],
) -> Value {
    let profile = NativePreviewProfile {
        generation: 2,
        range: TimeRange {
            start: Rational::ZERO,
            end: t(2, 1),
        },
        frame_rate: t(24, 1),
        width: 1280,
        height: 720,
        audio: true,
    };
    let (counts, _, component, first) = decode(components, encoded, profile, None).await;
    let first_detail = first.detail.unwrap();
    let compact_detail = super::hd::detail(compact_upscale);
    assert!(
        super::hd::has_source_detail(first_detail),
        "Native HD lost the source stripes: {first_detail:?}"
    );
    assert!(
        !super::hd::has_source_detail(compact_detail),
        "Upscaled Compact preserved the same detail: {compact_detail:?}"
    );
    let compact_upscale_sha = nw_domain::projects::hash(compact_upscale);
    assert_ne!(first.sha256, compact_upscale_sha);
    assert_eq!(counts, (48, 96_000));
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::new(components.join("ffmpeg"), components.join("ffprobe"))
        .await
        .unwrap();
    let mismatched = stage(root.path(), compact);
    let token = CancellationToken::new();
    let (mut pipe, sink) = NativePreviewPipe::start_retained(profile, &token).unwrap();
    let refused = engine
        .decode_verified_program(mismatched, profile, sink, pipe.cancellation())
        .await;
    assert_eq!(refused.unwrap_err().code, "INVALID_PROGRAM_PREVIEW");
    assert!(pipe.video.try_recv().is_err());
    let target = root.path().join("cancelled-hd-copy.mp4");
    let mut copy = ProgramPreviewCopy::create(&target).unwrap();
    copy.write(&encoded[..encoded.len().min(ARTIFACT_CHUNK_BYTES)])
        .unwrap();
    let control = SaveControl::default();
    control.cancel();
    assert!(copy.finish_playback(&control).is_err());
    assert!(!target.exists());
    json!({"frames": counts.0, "stereo_sample_frames": counts.1, "width":1280, "height":720,
        "first_picture_sha256":first.sha256, "compact_upscale_sha256":compact_upscale_sha,
        "hd_source_detail":first_detail, "compact_upscale_detail":compact_detail,
        "decoder_component_sha256":component, "cancelled_copy_absent":true,
        "compact_raster_refused_by_native_hd":true,
        "ordered_video_queue_capacity":3})
}

struct FirstPicture {
    sha256: String,
    detail: Option<[u8; 8]>,
}

type DecodeEvidence = ((i64, i64), [f32; 2], String, FirstPicture);

async fn decode(
    components: &Path,
    encoded: &[u8],
    profile: NativePreviewProfile,
    black_frame: Option<i64>,
) -> DecodeEvidence {
    let engine = Engine::new(components.join("ffmpeg"), components.join("ffprobe"))
        .await
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let input = stage(root.path(), encoded);

    let frame_duration = t(
        profile.frame_rate.denominator(),
        profile.frame_rate.numerator(),
    );
    let token = CancellationToken::new();
    let (mut pipe, sink) = NativePreviewPipe::start_retained(profile, &token).unwrap();
    if (profile.width, profile.height) == (1280, 720) {
        assert_eq!(pipe.video.max_capacity(), 3);
        assert!(
            pipe.advance(profile.generation - 1, profile.range.start)
                .is_err()
        );
    }
    let decoding = engine.decode_verified_program(input, profile, sink, pipe.cancellation());
    let presentation = async {
        let mut picture = 0;
        let mut sound = 0;
        let mut peaks = [0.0f32; 2];
        let mut ended = [false; 2];
        let mut first_picture = None;
        while ended != [true; 2] {
            let (stream, packet) = tokio::select! {
                frame = pipe.video.recv(), if !ended[0] => (0, frame),
                frame = pipe.audio.recv(), if !ended[1] => (1, frame),
            };
            match (stream, packet) {
                (0, Some(packet)) => {
                    let offset = frame_duration.checked_mul(t(picture, 1)).unwrap();
                    assert_eq!(packet.pts, profile.range.start.checked_add(offset).unwrap());
                    assert_eq!(packet.generation, profile.generation);
                    assert_eq!(
                        packet.bytes.len(),
                        (profile.width * profile.height * 4) as usize
                    );
                    if first_picture.is_none() {
                        first_picture = Some(FirstPicture {
                            sha256: nw_domain::projects::hash(&packet.bytes),
                            detail: ((profile.width, profile.height) == (1280, 720))
                                .then(|| super::hd::detail(&packet.bytes)),
                        });
                    }
                    if black_frame == Some(picture) {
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
                    assert_eq!(
                        packet.pts,
                        profile
                            .range
                            .start
                            .checked_add(t(sound, PROGRAM_AUDIO_RATE))
                            .unwrap()
                    );
                    let (samples, remainder) = packet.bytes.as_chunks::<8>();
                    assert!(remainder.is_empty());
                    for sample in samples {
                        let left = f32::from_le_bytes(sample[..4].try_into().unwrap());
                        let right = f32::from_le_bytes(sample[4..].try_into().unwrap());
                        assert!(left.is_finite() && right.is_finite());
                        peaks[0] = peaks[0].max(left.abs());
                        peaks[1] = peaks[1].max(right.abs());
                    }
                    sound += samples.len() as i64;
                    pipe.advance(profile.generation, packet.pts).unwrap();
                }
                (index, None) => ended[index] = true,
                _ => unreachable!(),
            }
        }
        ((picture, sound), peaks, first_picture.unwrap())
    };
    let (decoded, (counts, peaks, first_picture)) =
        tokio::time::timeout(Duration::from_secs(15), async {
            tokio::join!(decoding, presentation)
        })
        .await
        .unwrap();
    decoded.unwrap();
    let summary = pipe.settled().await.unwrap();
    assert_eq!(summary.late_video_frames, 0);
    (counts, peaks, engine.ffmpeg.sha256, first_picture)
}

fn stage(root: &Path, encoded: &[u8]) -> VerifiedProgramInput {
    let destination = root.join("never-published.mp4");
    let mut copy = ProgramPreviewCopy::create(&destination).unwrap();
    for chunk in encoded.chunks(ARTIFACT_CHUNK_BYTES) {
        copy.write(chunk).unwrap();
    }
    let input = copy.finish_playback(&SaveControl::default()).unwrap();
    assert!(!destination.exists());
    input
}
