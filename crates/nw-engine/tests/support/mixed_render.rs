use crate::fixture;
use nw_domain::{
    media::{
        AudioLayout, CapturedOccurrence, CapturedTrack, MediaPlanV2, MediaSettings, MixedCapture,
        MixedReview, OccurrenceSource, RawFact, RenderContractV2, bind_mixed_source,
    },
    projects::{
        self, EntityId, ProjectId, Revision, TrackKind,
        effects::{
            ClipEffect, CropMargins, EnableKeyframe, InvertChannels, PictureEffect, SignalDomain,
        },
    },
    records::Asset,
    time::{Rational, TimeRange},
};
use nw_engine::{
    Engine, MixedProcessLimits, NativePreviewOutput, NativePreviewPipe, NativePreviewProfile,
    StagedMixedInput,
};
use nw_platform::{
    files::{DirectoryStamp, SourceStamp, source_path},
    process,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

const TEST_DEADLINE: Duration = Duration::from_secs(30);

#[path = "mixed_render/anamorphic.rs"]
pub(crate) mod anamorphic;
#[path = "mixed_render/channel_matrix.rs"]
mod channel_matrix;
#[path = "mixed_render/gamma.rs"]
mod gamma;
#[path = "mixed_render/levels.rs"]
mod levels;
#[path = "mixed_render/monochrome.rs"]
mod monochrome;
#[path = "mixed_render/posterize.rs"]
mod posterize;
#[path = "mixed_render/tint.rs"]
mod tint;

struct PictureFixture<'a> {
    request: &'a RenderContractV2,
    plan: &'a MediaPlanV2,
    assets: &'a [&'a Asset],
    staged: &'a [StagedMixedInput],
    video: &'a [u8],
    pcm: &'a [u8],
}

impl PictureFixture<'_> {
    async fn review_first_picture(
        &self,
        engine: &Engine,
        stack: Vec<ClipEffect>,
        token: &CancellationToken,
    ) -> MediaPlanV2 {
        let mut capture = self.plan.payload.capture.clone();
        capture.tracks[0].clips[0].picture_effects = stack;
        let tools = engine
            .qualify_mixed_compiler(false, &capture, token.clone())
            .await
            .unwrap();
        MediaPlanV2::compile(
            self.request,
            capture,
            self.plan.payload.sources.clone(),
            tools,
            MixedReview {
                root_id: id().as_str(),
                application_build: &"c".repeat(64),
                principal: "fixture",
                id: id().as_str(),
                now: 10,
            },
        )
        .unwrap()
    }
}

async fn ffmpeg(engine: &Engine, args: &[&str], token: &CancellationToken) -> Vec<u8> {
    let mut command = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-filter_threads",
        "1",
    ]
    .map(str::to_owned)
    .to_vec();
    command.extend(args.iter().map(|arg| (*arg).to_owned()));
    process::run(
        Path::new(&engine.ffmpeg.path),
        &command,
        TEST_DEADLINE,
        512 * 1024,
        token.clone(),
    )
    .await
    .unwrap()
    .stdout
}

fn point(quarter_seconds: i64) -> Rational {
    Rational::new(quarter_seconds, 4).unwrap()
}

fn id() -> EntityId {
    EntityId::parse(uuid::Uuid::new_v4().to_string()).unwrap()
}

fn clip(source: OccurrenceSource, start: i64, end: i64, placement: i64) -> CapturedOccurrence {
    CapturedOccurrence {
        id: id(),
        occurrence_id: id(),
        source_id: id(),
        sequence_range: TimeRange {
            start: point(placement),
            end: point(placement + end - start),
        },
        source_range: TimeRange {
            start: point(start),
            end: point(end),
        },
        rate: point(4),
        source,
        picture_effects: Vec::new(),
    }
}

fn registered(asset: &Asset, stream_index: u32, media_kind: TrackKind) -> OccurrenceSource {
    OccurrenceSource::Registered {
        asset_id: asset.id.clone(),
        content_sha256: asset.identity.sha256.clone(),
        probe_sha256: projects::hash(&serde_json::to_vec(&asset.probe).unwrap()),
        stream_index,
        media_kind,
    }
}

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

pub(crate) async fn exercise(engine: &Engine, media: &fixture::Media, token: &CancellationToken) {
    let workspace =
        nw_platform::security::private_directory(&media.directory.path().join("mixed-render"))
            .unwrap();
    let directory = DirectoryStamp::capture_resolved(&workspace).unwrap();
    let av = workspace.join("picture-origin.mkv");
    let audio = workspace.join("sound-origin.mkv");
    ffmpeg(
        engine,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:rate=4:duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=440:r=48000:d=2",
            "-vf",
            "setpts=PTS+1/TB",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:v",
            "ffv1",
            "-c:a",
            "pcm_s16le",
            av.to_str().unwrap(),
        ],
        token,
    )
    .await;
    ffmpeg(
        engine,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=880:r=48000:d=2",
            "-af",
            "asetpts=PTS+2/TB",
            "-c:a",
            "pcm_s16le",
            audio.to_str().unwrap(),
        ],
        token,
    )
    .await;
    let picture = engine
        .register(av.clone(), "fixture".into(), token.clone())
        .await
        .unwrap();
    let sound = engine
        .register(audio.clone(), "fixture".into(), token.clone())
        .await
        .unwrap();
    let track = |kind, order, clips| CapturedTrack {
        id: id(),
        kind,
        order,
        gain_centidb: 0,
        clips,
    };
    let tracks = vec![
        track(
            TrackKind::Video,
            0,
            vec![
                clip(
                    OccurrenceSource::SolidColor {
                        rgb: [0x11, 0x22, 0x33],
                    },
                    0,
                    2,
                    0,
                ),
                clip(registered(&picture, 0, TrackKind::Video), 5, 8, 2),
            ],
        ),
        track(
            TrackKind::Audio,
            1,
            vec![clip(registered(&sound, 0, TrackKind::Audio), 1, 3, 2)],
        ),
        track(
            TrackKind::Audio,
            2,
            vec![clip(registered(&picture, 1, TrackKind::Audio), 0, 2, 3)],
        ),
    ];
    let originals = [&picture, &sound];
    let mut bindings = Vec::new();
    for (clip, asset) in [
        (&tracks[0].clips[1], &picture),
        (&tracks[1].clips[0], &sound),
        (&tracks[2].clips[0], &picture),
    ] {
        bindings.push(bind_mixed_source(clip, asset, "a".repeat(64)).unwrap());
    }
    bindings.sort_by(|a, b| (&a.asset_id, a.stream_index).cmp(&(&b.asset_id, b.stream_index)));
    let sequence = id();
    let fact = |id: EntityId| RawFact {
        sha256: projects::hash(id.as_str().as_bytes()),
        bytes: 36,
        id,
    };
    let mut facts = vec![fact(sequence.clone())];
    for track in &tracks {
        facts.push(fact(track.id.clone()));
        for clip in &track.clips {
            facts.extend([fact(clip.id.clone()), fact(clip.source_id.clone())]);
        }
    }
    facts.sort_by(|a, b| a.id.cmp(&b.id));
    let capture = MixedCapture {
        project_id: ProjectId::parse(uuid::Uuid::new_v4().to_string()).unwrap(),
        project_revision: Revision(4),
        sequence_id: sequence.clone(),
        range: TimeRange {
            start: point(0),
            end: point(8),
        },
        settings: MediaSettings {
            width: 64,
            height: 48,
            frame_rate: point(16),
            sample_rate: 48000,
            audio_layout: AudioLayout::Mono,
        },
        header_sha256: "b".repeat(64),
        header_bytes: 36,
        facts,
        tracks,
    };
    let mut records = capture.clone();
    records.settings.frame_rate = Rational::new(24, 1).unwrap();
    records.tracks[0].clips[0].source = OccurrenceSource::SolidColor { rgb: [0, 0, 0] };
    let edl = nw_domain::interchange::export_cmx3600(&records, &records.tracks[0].id).unwrap();
    assert_eq!(
        edl.document,
        concat!(
            "TITLE: NUMERA WIZ\nFCM: NON-DROP FRAME\n\n",
            "001  BL       V     C        00:00:00:00 00:00:00:12 00:00:00:00 00:00:00:12\n",
            "002  R0000001 V     C        00:00:01:06 00:00:02:00 00:00:00:12 00:00:01:06\n",
            "003  BL       V     C        00:00:00:00 00:00:00:18 00:00:01:06 00:00:02:00\n",
        )
    );
    assert_eq!(edl.reels.len(), 1);
    assert_eq!(edl.reels[0].name, "R0000001");
    assert_eq!(edl.reels[0].asset_id, picture.id);
    assert_eq!(edl.reels[0].stream_index, 0);
    assert!(nw_domain::interchange::export_cmx3600(&capture, &capture.tracks[0].id).is_err());
    let request: RenderContractV2 = serde_json::from_value(json!({
        "contract_kind":"media_v2","sequence_id":sequence,"revision":"4","range":capture.range,
        "output":{"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le","destination":{"kind":"download"}},
    })).unwrap();
    let tools = engine
        .qualify_mixed_compiler(false, &capture, token.clone())
        .await
        .unwrap();
    let plan = MediaPlanV2::compile(
        &request,
        capture,
        bindings,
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
    let limits = || MixedProcessLimits {
        workspace: &directory,
        max_bytes: 16 * 1024 * 1024,
        deadline: TEST_DEADLINE,
        cancel: token.clone(),
    };
    let mut staged = Vec::new();
    for asset in originals {
        let original = source_path(Path::new(&asset.identity.path)).unwrap();
        let streams = plan
            .payload
            .sources
            .iter()
            .filter(|stream| stream.asset_id == asset.id)
            .cloned()
            .collect::<Vec<_>>();
        staged.push(
            engine
                .stage_mixed_original(
                    asset,
                    SourceStamp::capture_resolved(&original).unwrap(),
                    &streams,
                    limits(),
                )
                .await
                .unwrap(),
        );
    }
    let result = engine
        .verify_mixed_candidate(&plan, &originals, &staged, limits())
        .await
        .unwrap();
    let proof = result.proof();
    assert_eq!((proof.video_frames, proof.audio_samples), (8, 96000));

    let video = ffmpeg(
        engine,
        &[
            "-i",
            av.to_str().unwrap(),
            "-map",
            "0:0",
            "-vf",
            "select=between(n\\,1\\,3)",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "bgra",
            "-c:v",
            "rawvideo",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        token,
    )
    .await;
    let mut expected_pixels = [0x33, 0x22, 0x11, 255].repeat(2 * 64 * 48);
    expected_pixels.extend(video);
    expected_pixels.extend([0, 0, 0, 255].repeat(3 * 64 * 48));
    assert_eq!(
        proof.video_sha256,
        hex::encode(Sha256::digest(&expected_pixels))
    );

    let mut expected_audio = vec![0_i32; 96000];
    for (path, first, output) in [(&audio, 12000, 24000), (&av, 0, 36000)] {
        let bytes = ffmpeg(
            engine,
            &[
                "-i",
                path.to_str().unwrap(),
                "-map",
                "0:a:0",
                "-c:a",
                "pcm_s16le",
                "-f",
                "s16le",
                "pipe:1",
            ],
            token,
        )
        .await;
        let window = &bytes[2 * first..2 * (first + 24000)];
        for (index, sample) in window.as_chunks::<2>().0.iter().enumerate() {
            expected_audio[output + index] += i32::from(i16::from_le_bytes(*sample));
        }
    }
    let expected_pcm = expected_audio
        .into_iter()
        .flat_map(|value| (value.clamp(-32768, 32767) as i16).to_le_bytes())
        .collect::<Vec<_>>();
    assert_eq!(proof.pcm_sha256, hex::encode(Sha256::digest(&expected_pcm)));
    drop(result);
    let picture_fixture = PictureFixture {
        request: &request,
        plan: &plan,
        assets: &originals,
        staged: &staged,
        video: &expected_pixels,
        pcm: &expected_pcm,
    };
    monochrome::exercise(engine, &picture_fixture, limits()).await;
    posterize::exercise(engine, &picture_fixture, limits()).await;
    gamma::exercise(engine, &picture_fixture, limits()).await;
    levels::exercise(engine, &picture_fixture, limits()).await;
    tint::exercise(engine, &picture_fixture, limits()).await;
    channel_matrix::exercise(engine, &picture_fixture, limits()).await;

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
        &request,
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
        .verify_mixed_candidate(&dipped, &originals, &staged, limits())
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
        hex::encode(Sha256::digest(&expected_pcm))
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
        &request,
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
        .verify_mixed_candidate(&inverted, &originals, &staged, limits())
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
        hex::encode(Sha256::digest(&expected_pcm))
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
            &request,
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
            .verify_mixed_candidate(&composed, &originals, &staged, limits())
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
            hex::encode(Sha256::digest(&expected_pcm))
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
        &request,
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
        .verify_mixed_candidate(&mirror, &originals, &staged, limits())
        .await
        .unwrap();
    assert_eq!(
        rendered_mirror.proof().video_sha256,
        hex::encode(Sha256::digest(&expected_mirror))
    );
    assert_eq!(
        rendered_mirror.proof().pcm_sha256,
        hex::encode(Sha256::digest(&expected_pcm))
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

    let mut gained = plan.payload.capture.clone();
    gained.tracks[1].gain_centidb = -2000;
    let tools = engine
        .qualify_mixed_compiler(true, &gained, token.clone())
        .await
        .unwrap();
    let gained = MediaPlanV2::compile(
        &request,
        gained,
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
    assert_eq!(gained.payload.graph.audio[0].gain_centidb, -2000);
    let audible = engine
        .verify_mixed_candidate(&gained, &originals, &staged, limits())
        .await
        .unwrap();
    let mut attenuated = vec![0_f32; 96000];
    for (path, first, output, scale) in [(&audio, 12000, 24000, 0.1_f32), (&av, 0, 36000, 1.0)] {
        let bytes = ffmpeg(
            engine,
            &[
                "-i",
                path.to_str().unwrap(),
                "-map",
                "0:a:0",
                "-c:a",
                "pcm_s16le",
                "-f",
                "s16le",
                "pipe:1",
            ],
            token,
        )
        .await;
        for (index, sample) in bytes[2 * first..2 * (first + 24000)]
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
        {
            attenuated[output + index] += f32::from(i16::from_le_bytes(*sample)) * scale;
        }
    }
    let independent = attenuated
        .into_iter()
        .flat_map(|sample| (sample.round_ties_even() as i16).to_le_bytes())
        .collect::<Vec<_>>();
    assert_eq!(
        audible.proof().pcm_sha256,
        hex::encode(Sha256::digest(&independent))
    );
    assert_ne!(
        audible.proof().pcm_sha256,
        hex::encode(Sha256::digest(&expected_pcm))
    );
    drop(audible);

    let profile = NativePreviewProfile {
        generation: 17,
        range: plan.payload.capture.range,
        frame_rate: plan.payload.capture.settings.frame_rate,
        width: 64,
        height: 48,
        audio: true,
    };
    let (mut pipe, sink) = NativePreviewPipe::start(profile, token).unwrap();
    let preview = engine.stream_native_program(
        &inverted.payload.capture,
        &inverted.payload.sources,
        &originals,
        staged,
        NativePreviewOutput {
            profile,
            sink,
            limits: MixedProcessLimits {
                cancel: pipe.cancellation(),
                ..limits()
            },
        },
    );
    let present = async {
        let mut frames = 0;
        let mut sample_frames = 0;
        let mut ended = [false; 2];
        while ended != [true; 2] {
            let (stream, packet) = tokio::select! {
                packet = pipe.video.recv(), if !ended[0] => (0, packet),
                packet = pipe.audio.recv(), if !ended[1] => (1, packet),
            };
            let Some(packet) = packet else {
                ended[stream] = true;
                continue;
            };
            assert_eq!(packet.generation, profile.generation);
            if stream == 0 {
                assert_eq!(packet.pts, point(frames));
                let expected = &expected_pixels[frames as usize * 64 * 48 * 4..][..64 * 48 * 4];
                for (rgba, bgra) in packet
                    .bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(expected.as_chunks::<4>().0)
                {
                    assert_eq!(*rgba, [bgra[2], bgra[1], bgra[0], bgra[3]]);
                }
                frames += 1;
            } else {
                assert_eq!(
                    packet.pts,
                    Rational::new(sample_frames as i64, 48_000).unwrap()
                );
                for stereo in packet.bytes.as_chunks::<8>().0 {
                    let mono = &expected_pcm[sample_frames * 2..][..2];
                    let mono = f32::from(i16::from_le_bytes(mono.try_into().unwrap())) / 32_768.0;
                    let expected = mono * std::f32::consts::FRAC_1_SQRT_2;
                    for channel in stereo.as_chunks::<4>().0 {
                        let actual = f32::from_le_bytes(*channel);
                        assert!(
                            (actual - expected).abs() < 0.000_001,
                            "{actual} != {expected}"
                        );
                    }
                    sample_frames += 1;
                }
                pipe.advance(profile.generation, packet.pts).unwrap();
            }
        }
        assert_eq!((frames, sample_frames), (8, 96_000));
    };
    let (rendered, ()) =
        tokio::time::timeout(TEST_DEADLINE, async { tokio::join!(preview, present) })
            .await
            .unwrap();
    rendered.unwrap();
    let native = pipe.settled().await.unwrap();
    assert_eq!(
        (
            native.video_frames,
            native.audio_sample_frames,
            native.late_video_frames
        ),
        (8, 96_000, 0)
    );

    let mut capture = plan.payload.capture.clone();
    capture.tracks.clear();
    capture.facts.retain(|fact| fact.id == capture.sequence_id);
    capture.range.end = point(176);
    capture.settings.width = 1920;
    capture.settings.height = 1080;
    capture.settings.frame_rate = point(48);
    let request = RenderContractV2 {
        range: capture.range,
        ..request
    };
    let large = MediaPlanV2::compile(
        &request,
        capture,
        Vec::new(),
        plan.payload.tools.clone(),
        MixedReview {
            root_id: id().as_str(),
            application_build: &"c".repeat(64),
            principal: "fixture",
            id: id().as_str(),
            now: 10,
        },
    )
    .unwrap();
    let verified = engine
        .verify_mixed_candidate(
            &large,
            &[],
            &[],
            MixedProcessLimits {
                workspace: &directory,
                max_bytes: 64 * 1024 * 1024,
                deadline: Duration::from_secs(120),
                cancel: token.clone(),
            },
        )
        .await
        .unwrap();
    let proof = verified.proof();
    assert_eq!(proof.video_frames, 528);
    assert_eq!(
        proof.video_sha256,
        "1f7454531671611117b744f10621867a6ddfba1435b5a8c880fdeb098b10b7c7"
    );
    assert_eq!(proof.audio_samples, 2112000);
}
