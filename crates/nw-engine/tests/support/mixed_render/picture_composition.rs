//! Compare ordered picture effects in the rendered export, still, and monitor.
use super::*;
use nw_domain::projects::effects::{CropMargins, InvertChannels};
use std::path::PathBuf;

fn reflected(
    pixels: &[u8],
    width: usize,
    height: usize,
    horizontal: bool,
    vertical: bool,
) -> Vec<u8> {
    let stride = width * 4;
    let mut result = vec![0; pixels.len()];
    for (y, row) in result.chunks_exact_mut(stride).enumerate() {
        let source_y = if vertical { height - 1 - y } else { y };
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let source_x = if horizontal { width - 1 - x } else { x };
            let offset = source_y * stride + source_x * 4;
            pixel.copy_from_slice(&pixels[offset..offset + 4]);
        }
    }
    result
}

pub(super) async fn exercise<'a>(
    engine: &Engine,
    fixture: PictureFixture<'_>,
    workspace: PathBuf,
    limits: &impl Fn() -> MixedProcessLimits<'a>,
    token: &CancellationToken,
) -> (MediaPlanV2, Vec<u8>) {
    let PictureFixture {
        request,
        plan,
        assets: originals,
        staged,
        video,
        pcm: expected_pcm,
    } = fixture;
    let mut expected_pixels = video.to_vec();

    use nw_domain::projects::transitions::{DipArm, DipSide};
    let mut dip_capture = plan.payload.capture.clone();
    let left = dip_capture.tracks[0].clips[0].id.clone();
    let right = dip_capture.tracks[0].clips[1].id.clone();
    let transition = id();
    for (index, side, peer, anchor) in [
        (0, DipSide::Outgoing, right, point(0)),
        (1, DipSide::Incoming, left, point(5)),
    ] {
        dip_capture.tracks[0].clips[index].picture_effects = vec![ClipEffect {
            id: transition.clone(),
            effect: PictureEffect::DipToBlack {
                arm: DipArm {
                    side,
                    peer_clip: peer,
                    source_anchor: anchor,
                    source_frame_step: point(1),
                    frames_per_side: 2,
                },
            },
        }];
    }
    let tools = engine
        .qualify_mixed_compiler(false, &dip_capture, token.clone())
        .await
        .unwrap();
    let dipped = MediaPlanV2::compile(
        request,
        dip_capture,
        plan.payload.sources.clone(),
        tools,
        MixedReview {
            root_id: id().as_str(),
            application_build: &"c".repeat(64),
            principal: "fixture",
            id: id().as_str(),
            now: 10,
        },
    )
    .unwrap();
    let rendered = engine
        .verify_mixed_candidate(&dipped, originals, staged, limits())
        .await
        .unwrap();
    let mut dip_pixels = expected_pixels.clone();
    let (dip_frames, _) = dip_pixels.as_chunks_mut::<{ 64 * 48 * 4 }>();
    for (frame, pixels) in dip_frames.iter_mut().enumerate() {
        if matches!(frame, 1..=3) {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                for channel in &mut pixel[..3] {
                    *channel = if frame == 2 { 0 } else { channel.div_ceil(2) };
                }
            }
        }
    }
    assert_eq!(
        rendered.proof().video_sha256,
        hex::encode(Sha256::digest(&dip_pixels))
    );
    assert_eq!(
        rendered.proof().pcm_sha256,
        hex::encode(Sha256::digest(expected_pcm))
    );
    drop(rendered);
    for (clip, tick, rgb) in [
        (0, 0, [128, 64, 31, 255]),
        (0, 1, [64, 32, 16, 255]),
        (1, 5, [0, 0, 0, 255]),
        (1, 6, [64, 32, 16, 255]),
        (1, 7, [128, 64, 31, 255]),
    ] {
        let frame = [128, 64, 31, 255].repeat(nw_domain::preview::RGBA_BYTES / 4);
        let (actual, _) = engine
            .effect_monitor_rgba(
                frame,
                &dipped.payload.capture.tracks[0].clips[clip].picture_effects,
                point(tick),
                workspace.clone(),
                token.clone(),
            )
            .await
            .unwrap();
        assert_eq!(actual, rgb.repeat(nw_domain::preview::RGBA_BYTES / 4));
    }

    let stack = vec![ClipEffect {
        id: id(),
        effect: PictureEffect::Invert {
            channels: InvertChannels::Red,
            mix_basis_points: 10_000,
            bypass: false,
            enable_keys: vec![
                EnableKeyframe {
                    id: id(),
                    source_time: point(0),
                    enabled: false,
                },
                EnableKeyframe {
                    id: id(),
                    source_time: point(1),
                    enabled: true,
                },
            ],
        },
    }];
    let mut inverted_capture = plan.payload.capture.clone();
    inverted_capture.tracks[0].clips[0].picture_effects = stack.clone();
    assert!(
        nw_domain::interchange::export_otio(&inverted_capture, &inverted_capture.tracks[0].id)
            .unwrap_err()
            .message
            .contains("picture effects")
    );
    let tools = engine
        .qualify_mixed_compiler(false, &inverted_capture, token.clone())
        .await
        .unwrap();
    let inverted = MediaPlanV2::compile(
        request,
        inverted_capture,
        plan.payload.sources.clone(),
        tools,
        MixedReview {
            root_id: id().as_str(),
            application_build: &"c".repeat(64),
            principal: "fixture",
            id: id().as_str(),
            now: 10,
        },
    )
    .unwrap();
    let inverted_result = engine
        .verify_mixed_candidate(&inverted, originals, staged, limits())
        .await
        .unwrap();
    for pixel in expected_pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .skip(64 * 48)
        .take(64 * 48)
    {
        pixel[2] = 255 - pixel[2];
    }
    assert_eq!(
        inverted_result.proof().video_sha256,
        hex::encode(Sha256::digest(&expected_pixels))
    );
    assert_eq!(
        inverted_result.proof().pcm_sha256,
        hex::encode(Sha256::digest(expected_pcm))
    );
    drop(inverted_result);
    let mut still_capture = inverted.payload.capture.clone();
    still_capture.range = TimeRange {
        start: point(1),
        end: point(2),
    };
    still_capture.tracks.truncate(1);
    let still_track = &mut still_capture.tracks[0];
    still_track.clips.truncate(1);
    still_track.clips[0].sequence_range = still_capture.range;
    still_track.clips[0].source_range = still_capture.range;
    let still = engine
        .export_mixed_picture_png(&still_capture, 0, &[], &[], vec![], limits())
        .await
        .unwrap();
    let still_file = workspace.join("sequence-resolution-frame.png");
    std::fs::write(&still_file, still.bytes).unwrap();
    let still_pixels = ffmpeg(
        engine,
        &[
            "-f",
            "png_pipe",
            "-i",
            still_file.to_str().unwrap(),
            "-frames:v",
            "1",
            "-c:v",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        token,
    )
    .await;
    let frame_bytes = 64 * 48 * 4;
    assert_eq!(still_pixels, expected_pixels[frame_bytes..2 * frame_bytes]);

    let rate = Rational::new(30000, 1001).unwrap();
    let frame = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1001, 30000).unwrap(),
    };
    still_capture.settings.frame_rate = rate;
    still_capture.range = frame;
    still_capture.tracks[0].clips.clear();
    // At 29.97 fps one frame is not an integer number of 48 kHz samples.
    // A picture-only render must remain possible without the audio grid.
    assert!(nw_domain::media::compile_mixed_graph(&still_capture).is_err());
    assert_eq!(
        nw_domain::media::compile_mixed_still(&still_capture).unwrap()[0].frame_count,
        "1"
    );
    let gap_png = engine
        .export_mixed_picture_png(&still_capture, 0, &[], &[], vec![], limits())
        .await
        .unwrap();
    assert!(gap_png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    for (at, red, processed) in [(point(0), 0x11, false), (point(1), 0xee, true)] {
        let pixels = [0x11, 0x22, 0x33, 255].repeat(nw_domain::preview::RGBA_BYTES / 4);
        let (monitor, graph_hash) = engine
            .effect_monitor_rgba(pixels, &stack, at, workspace.clone(), token.clone())
            .await
            .unwrap();
        assert_eq!(
            monitor,
            [red, 0x22, 0x33, 255].repeat(nw_domain::preview::RGBA_BYTES / 4)
        );
        assert_eq!(graph_hash.is_some(), processed);
    }

    let correction = ClipEffect {
        id: id(),
        effect: PictureEffect::BrightnessContrast {
            signal_domain: SignalDomain::Rgb8,
            brightness_steps: 75,
            contrast_basis_points: 15_000,
            bypass: false,
            enable_keys: stack[0].effect.enable_keys().to_vec(),
        },
    };
    for (effects, red) in [
        (vec![correction.clone(), stack[0].clone()], 218),
        (vec![stack[0].clone(), correction], 255),
    ] {
        let mut capture = inverted.payload.capture.clone();
        capture.tracks[0].clips[0].picture_effects = effects.clone();
        let composed = MediaPlanV2::compile(
            request,
            capture,
            inverted.payload.sources.clone(),
            inverted.payload.tools.clone(),
            MixedReview {
                root_id: id().as_str(),
                application_build: &"c".repeat(64),
                principal: "fixture",
                id: id().as_str(),
                now: 10,
            },
        )
        .unwrap();
        let rendered = engine
            .verify_mixed_candidate(&composed, originals, staged, limits())
            .await
            .unwrap();
        let mut pixels = expected_pixels.clone();
        for pixel in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .skip(64 * 48)
            .take(64 * 48)
        {
            // The selected frame has source RGB 17,34,51. Before the red
            // inversion, the contrast and offset yield 37,62,88.
            pixel.copy_from_slice(&[88, 62, red, 255]);
        }
        assert_eq!(
            rendered.proof().video_sha256,
            hex::encode(Sha256::digest(&pixels))
        );
        assert_eq!(
            rendered.proof().pcm_sha256,
            hex::encode(Sha256::digest(expected_pcm))
        );
        drop(rendered);
        for (at, rgb) in [
            (point(0), [17, 34, 51, 255]),
            (point(1), [red, 62, 88, 255]),
        ] {
            let original = [17, 34, 51, 255].repeat(nw_domain::preview::RGBA_BYTES / 4);
            let monitor = engine
                .effect_monitor_rgba(original, &effects, at, workspace.clone(), token.clone())
                .await
                .unwrap();
            assert_eq!(monitor.0, rgb.repeat(nw_domain::preview::RGBA_BYTES / 4));
        }
    }

    let holds = |at| {
        vec![
            EnableKeyframe {
                id: id(),
                source_time: point(5),
                enabled: false,
            },
            EnableKeyframe {
                id: id(),
                source_time: point(at),
                enabled: true,
            },
        ]
    };
    let reflections = vec![
        ClipEffect {
            id: id(),
            effect: PictureEffect::FlipHorizontal {
                bypass: false,
                enable_keys: holds(6),
            },
        },
        ClipEffect {
            id: id(),
            effect: PictureEffect::FlipVertical {
                bypass: false,
                enable_keys: holds(7),
            },
        },
        ClipEffect {
            id: id(),
            effect: PictureEffect::CropMask {
                margins: CropMargins {
                    left_basis_points: 2500,
                    top_basis_points: 1250,
                    right_basis_points: 1250,
                    bottom_basis_points: 2500,
                },
                bypass: false,
                enable_keys: holds(6),
            },
        },
    ];
    let mut mirror_capture = inverted.payload.capture.clone();
    mirror_capture.tracks[0].clips[1].picture_effects = reflections.clone();
    let tools = engine
        .qualify_mixed_compiler(false, &mirror_capture, token.clone())
        .await
        .unwrap();
    assert_ne!(tools.profile_sha256, inverted.payload.tools.profile_sha256);
    let mirror = MediaPlanV2::compile(
        request,
        mirror_capture,
        inverted.payload.sources.clone(),
        tools,
        MixedReview {
            root_id: id().as_str(),
            application_build: &"c".repeat(64),
            principal: "fixture",
            id: id().as_str(),
            now: 10,
        },
    )
    .unwrap();
    let mut expected_mirror = expected_pixels.clone();
    let frame_bytes = 64 * 48 * 4;
    for (frame, vertical) in [(3, false), (4, true)] {
        let frame = &mut expected_mirror[frame * frame_bytes..(frame + 1) * frame_bytes];
        let mut processed = reflected(frame, 64, 48, true, vertical);
        assert_ne!(&*frame, processed.as_slice());
        for (index, pixel) in processed.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if !(16..56).contains(&(index % 64)) || !(6..36).contains(&(index / 64)) {
                pixel.copy_from_slice(&[0, 0, 0, 255]);
            }
        }
        frame.copy_from_slice(&processed);
    }
    let rendered_mirror = engine
        .verify_mixed_candidate(&mirror, originals, staged, limits())
        .await
        .unwrap();
    assert_eq!(
        rendered_mirror.proof().video_sha256,
        hex::encode(Sha256::digest(&expected_mirror))
    );
    assert_eq!(
        rendered_mirror.proof().pcm_sha256,
        hex::encode(Sha256::digest(expected_pcm))
    );
    drop(rendered_mirror);
    let (width, height) = (nw_domain::preview::WIDTH, nw_domain::preview::HEIGHT);
    let monitor: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, 47, 163]))
        .collect();
    for (at, horizontal, vertical) in [(5, false, false), (6, true, false), (7, true, true)] {
        let processed = engine
            .effect_monitor_rgba(
                monitor.clone(),
                &reflections,
                point(at),
                workspace.clone(),
                token.clone(),
            )
            .await
            .unwrap();
        let mut expected = reflected(&monitor, width, height, horizontal, vertical);
        if horizontal {
            for (index, pixel) in expected.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if !(40..140).contains(&(index % width)) || !(11..68).contains(&(index / width)) {
                    pixel.copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        assert_eq!(processed.0, expected);
        assert_eq!(processed.1.is_some(), horizontal || vertical);
    }
    let tiny_crop = [ClipEffect {
        id: id(),
        effect: PictureEffect::CropMask {
            margins: CropMargins {
                left_basis_points: 1,
                ..CropMargins::default()
            },
            bypass: false,
            enable_keys: vec![],
        },
    }];
    let unchanged = engine
        .effect_monitor_rgba(
            monitor.clone(),
            &tiny_crop,
            point(5),
            workspace.clone(),
            token.clone(),
        )
        .await
        .unwrap();
    assert_eq!(unchanged, (monitor, None));

    (inverted, expected_pixels)
}
