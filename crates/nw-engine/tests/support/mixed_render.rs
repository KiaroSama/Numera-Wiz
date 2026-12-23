use crate::fixture;
use nw_domain::{
    media::{
        AudioLayout, CapturedOccurrence, CapturedTrack, MediaPlanV2, MediaSettings, MixedCapture,
        MixedReview, OccurrenceSource, RawFact, RenderContractV2, bind_mixed_source,
    },
    projects::{
        self, EntityId, ProjectId, Revision, TrackKind,
        effects::{ClipEffect, EnableKeyframe, PictureEffect, SignalDomain},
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
#[path = "mixed_render/channel_arithmetic.rs"]
mod channel_arithmetic;
#[path = "mixed_render/channel_matrix.rs"]
mod channel_matrix;
#[path = "mixed_render/curves.rs"]
mod curves;
#[path = "mixed_render/gain.rs"]
mod gain;
#[path = "mixed_render/gamma.rs"]
mod gamma;
#[path = "mixed_render/levels.rs"]
mod levels;
#[path = "mixed_render/luma_range.rs"]
mod luma_range;
#[path = "mixed_render/minimax.rs"]
mod minimax;
#[path = "mixed_render/monochrome.rs"]
mod monochrome;
#[path = "mixed_render/picture_composition.rs"]
mod picture_composition;
#[path = "mixed_render/posterize.rs"]
mod posterize;
#[path = "mixed_render/registered_interval.rs"]
mod registered_interval;
#[path = "mixed_render/straight_alpha.rs"]
mod straight_alpha;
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
        straight_alpha: None,
        gain_centidb: 0,
    }
}

fn registered(asset: &Asset, stream_index: u32, media_kind: TrackKind) -> OccurrenceSource {
    OccurrenceSource::Registered {
        asset_id: asset.id.clone(),
        content_sha256: asset.identity.sha256.clone(),
        probe_sha256: projects::hash(&serde_json::to_vec(&asset.probe).unwrap()),
        stream_index,
        media_kind,
        source_clock: None,
    }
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
        composition: None,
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
    let candidate_path = directory.path().join("payload.mkv");
    assert!(!candidate_path.exists());
    let capacity = engine.media_process_capacity();
    let expired = engine
        .verify_mixed_candidate(
            &plan,
            &originals,
            &staged,
            MixedProcessLimits {
                deadline: Duration::ZERO,
                ..limits()
            },
        )
        .await;
    assert!(expired.is_err_and(|error| error.code == "PROCESS_TIMEOUT"));
    assert_eq!(engine.media_process_capacity(), capacity);
    assert!(!candidate_path.exists());
    let result = engine
        .verify_mixed_candidate(&plan, &originals, &staged, limits())
        .await
        .unwrap();
    let proof = result.proof();
    assert_eq!((proof.video_frames, proof.audio_samples), (8, 96000));
    reject_gapped_audio(engine, &workspace, &directory, &request, &plan, token).await;

    let video = ffmpeg(
        engine,
        &[
            "-i",
            av.to_str().unwrap(),
            "-map",
            "0:0",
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
    let frame_bytes = 64 * 48 * 4;
    assert_eq!(video.len(), 4 * frame_bytes);
    let mut expected_pixels = [0x33, 0x22, 0x11, 255].repeat(2 * 64 * 48);
    let picture_offset = expected_pixels.len();
    expected_pixels.extend_from_slice(&video[frame_bytes..]);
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
    let pcm_sha256 = hex::encode(Sha256::digest(&expected_pcm));
    assert_eq!(proof.pcm_sha256, pcm_sha256);
    drop(result);

    // The original picture starts at 1 s and advances by 250 ms. Move
    // the cut back by half of its 1 ms time-base tick to select rows 0 through 2.
    let mut capture = plan.payload.capture.clone();
    let source = &mut capture.tracks[0].clips[1].source_range;
    let shift = Rational::new(1, 2_000).unwrap();
    source.start = source.start.checked_sub(shift).unwrap();
    source.end = source.end.checked_sub(shift).unwrap();
    let off_grid = MediaPlanV2::compile(
        &request,
        capture,
        plan.payload.sources.clone(),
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
    let occurrence = &off_grid.payload.capture.tracks[0].clips[1].source;
    assert!(
        serde_json::to_value(occurrence)
            .unwrap()
            .get("source_clock")
            .is_none()
    );
    let retained = serde_json::to_vec(&off_grid).unwrap();
    let restored: MediaPlanV2 = serde_json::from_slice(&retained).unwrap();
    assert_eq!(serde_json::to_vec(&restored).unwrap(), retained);
    let fractional = engine
        .verify_mixed_candidate(&restored, &originals, &staged, limits())
        .await
        .unwrap();
    let proof = fractional.proof();
    let mut shifted_pixels = expected_pixels.clone();
    shifted_pixels[picture_offset..picture_offset + 3 * frame_bytes]
        .copy_from_slice(&video[..3 * frame_bytes]);
    assert_eq!((proof.video_frames, proof.audio_samples), (8, 96000));
    assert_eq!(
        proof.video_sha256,
        hex::encode(Sha256::digest(&shifted_pixels))
    );
    assert_eq!(proof.pcm_sha256, pcm_sha256);
    drop(fractional);
    registered_interval::exercise(engine, &directory, &plan, &request, token).await;

    let picture_fixture = PictureFixture {
        request: &request,
        plan: &plan,
        assets: &originals,
        staged: &staged,
        video: &expected_pixels,
        pcm: &expected_pcm,
    };
    monochrome::exercise(engine, &picture_fixture, limits()).await;
    luma_range::exercise(engine, &picture_fixture, &limits).await;
    minimax::exercise(engine, &picture_fixture, &limits).await;
    posterize::exercise(engine, &picture_fixture, limits()).await;
    gamma::exercise(engine, &picture_fixture, limits()).await;
    levels::exercise(engine, &picture_fixture, limits()).await;
    tint::exercise(engine, &picture_fixture, limits()).await;
    channel_matrix::exercise(engine, &picture_fixture, limits()).await;
    curves::exercise(engine, &picture_fixture, limits()).await;
    channel_arithmetic::exercise(engine, &picture_fixture, &limits).await;
    straight_alpha::exercise(engine, &picture_fixture, &limits).await;

    let attenuated_pcm =
        gain::exercise(engine, &picture_fixture, &audio, &av, &limits, token).await;
    let (inverted, expected_pixels) =
        picture_composition::exercise(engine, picture_fixture, workspace, &limits, token).await;

    let mut preview_capture = inverted.payload.capture.clone();
    preview_capture.tracks[1].clips[0].gain_centidb = -2000;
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
        &preview_capture,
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
                assert_eq!(packet.bytes.len(), expected.len());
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
                let (stereo_frames, remainder) = packet.bytes.as_chunks::<8>();
                assert!(remainder.is_empty());
                for stereo in stereo_frames {
                    let mono = &attenuated_pcm[sample_frames * 2..][..2];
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

async fn reject_gapped_audio(
    engine: &Engine,
    workspace: &Path,
    directory: &DirectoryStamp,
    request: &RenderContractV2,
    reviewed: &MediaPlanV2,
    token: &CancellationToken,
) {
    let path = workspace.join("gapped-sound-origin.mkv");
    ffmpeg(
        engine,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=880:r=48000:d=2",
            "-af",
            r"asetpts=PTS+(2+gte(N\,8192))/TB",
            "-c:a",
            "pcm_s16le",
            path.to_str().unwrap(),
        ],
        token,
    )
    .await;
    let asset = engine
        .register(path, "fixture".into(), token.clone())
        .await
        .unwrap();
    let mut capture = reviewed.payload.capture.clone();
    capture.tracks.retain(|track| track.order == 1);
    let clip = &mut capture.tracks[0].clips[0];
    clip.source = registered(&asset, 0, TrackKind::Audio);
    let binding = bind_mixed_source(clip, &asset, "a".repeat(64)).unwrap();
    let plan = MediaPlanV2::compile(
        request,
        capture,
        vec![binding],
        reviewed.payload.tools.clone(),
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
        workspace: directory,
        max_bytes: 16 * 1024 * 1024,
        deadline: TEST_DEADLINE,
        cancel: token.clone(),
    };
    let path = source_path(Path::new(&asset.identity.path)).unwrap();
    let stage = engine
        .stage_mixed_original(
            &asset,
            SourceStamp::capture_resolved(&path).unwrap(),
            &plan.payload.sources,
            limits(),
        )
        .await
        .unwrap();
    let denied = engine
        .verify_mixed_candidate(&plan, &[&asset], &[stage], limits())
        .await
        .err()
        .expect("A gap can provide enough PCM bytes at the wrong source time");
    assert_eq!(denied.code, "UNSUPPORTED_SOURCE_CLOCK");
}
