use super::{TEST_DEADLINE, ffmpeg, fixture, id, registered};
#[path = "anamorphic/display_matrix.rs"]
pub(crate) mod display_matrix;
#[path = "anamorphic/oracle.rs"]
mod oracle;
use nw_domain::{
    media::{
        AudioLayout, CapturedOccurrence, CapturedTrack, MediaPlanV2, MediaSettings, MixedCapture,
        MixedReview, RawFact, RenderContractV2, bind_mixed_source,
    },
    projects::{
        self, ProjectId, Revision, TrackKind,
        effects::{
            AffinePlacement, ClipEffect, CropMargins, PictureEffect, QuarterTurn, SignalDomain,
        },
    },
    time::{Rational, TimeRange},
};
use nw_engine::{Engine, MixedProcessLimits, MixedPublishRequest};
use nw_platform::files::{DirectoryStamp, SourceStamp};
use oracle::{compare_pixels_and_clock, verify_original_witness};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

const WIDTH: usize = 64;
const HEIGHT: usize = 48;
const STILL_FRAME: u64 = 11;

fn color(input_frame: usize, x: usize) -> [u8; 4] {
    [
        (32 + (x / 16) * 30 + input_frame * 15) as u8,
        (55 + input_frame * 12) as u8,
        (115 - (x / 16) * 10) as u8,
        255,
    ]
}

pub(crate) async fn exercise(
    engine: &Engine,
    media: &fixture::Media,
    cancel: &CancellationToken,
) -> Value {
    let scratch =
        nw_platform::security::private_directory(&media.directory.path().join("anamorphic-still"))
            .unwrap();
    let workspace = DirectoryStamp::capture_resolved(&scratch).unwrap();
    let pixels = scratch.join("stripes.bgra");
    let source = scratch.join("original.mkv");
    let raw = (0..5)
        .flat_map(|frame| {
            (0..WIDTH * HEIGHT).flat_map(move |index| {
                let [r, g, b, a] = color(frame, index % WIDTH);
                [b, g, r, a]
            })
        })
        .collect::<Vec<_>>();
    std::fs::write(&pixels, raw).unwrap();
    ffmpeg(
        engine,
        &[
            "-f",
            "rawvideo",
            "-pixel_format",
            "bgra",
            "-video_size",
            "64x48",
            "-framerate",
            "4",
            "-i",
            pixels.to_str().unwrap(),
            "-vf",
            "setsar=2/1",
            "-c:v",
            "ffv1",
            "-threads",
            "1",
            "-pix_fmt",
            "bgra",
            source.to_str().unwrap(),
        ],
        cancel,
    )
    .await;
    let effects = [
        PictureEffect::CropMask {
            margins: CropMargins {
                left_basis_points: 2500,
                right_basis_points: 1250,
                top_basis_points: 0,
                bottom_basis_points: 0,
            },
            bypass: false,
            enable_keys: Vec::new(),
        },
        PictureEffect::Transform {
            placement: AffinePlacement {
                rotation: QuarterTurn::Clockwise90,
                ..Default::default()
            },
            bypass: false,
            enable_keys: Vec::new(),
        },
        PictureEffect::BrightnessContrast {
            signal_domain: SignalDomain::Rgb8,
            brightness_steps: -16,
            contrast_basis_points: 10000,
            bypass: false,
            enable_keys: Vec::new(),
        },
    ];
    let rendered = render_picture(engine, media, &workspace, &source, effects, cancel).await;
    assert_eq!(rendered.source_stream["sample_aspect_ratio"], "2:1");
    let mut measured = compare_pixels_and_clock(
        engine,
        &rendered.output,
        &scratch.join("poster.png"),
        &rendered.png,
        verify_original_witness,
        cancel,
    )
    .await;
    measured["source_sar"] = json!("2:1");
    measured
}

struct Rendered {
    source_stream: Value,
    normalized: Value,
    output: PathBuf,
    png: Vec<u8>,
}

async fn render_picture(
    engine: &Engine,
    media: &fixture::Media,
    workspace: &DirectoryStamp,
    source: &Path,
    effects: impl IntoIterator<Item = PictureEffect>,
    cancel: &CancellationToken,
) -> Rendered {
    let original = engine
        .register(source.to_owned(), "fixture".into(), cancel.clone())
        .await
        .unwrap();
    let source_stream = original.probe.stream_details[&0].clone();
    let frame_rate = Rational::new(30_000, 1_001).unwrap();
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1001, 1000).unwrap(),
    };
    let clip = CapturedOccurrence {
        id: id(),
        occurrence_id: id(),
        source_id: id(),
        sequence_range: range,
        source_range: range,
        rate: Rational::new(1, 1).unwrap(),
        source: registered(&original, 0, TrackKind::Video),
        picture_effects: effects
            .into_iter()
            .map(|effect| ClipEffect { id: id(), effect })
            .collect(),
        straight_alpha: None,
        gain_centidb: 0,
    };
    let binding = bind_mixed_source(&clip, &original, "a".repeat(64)).unwrap();
    let sequence_id = id();
    let track = CapturedTrack {
        id: id(),
        kind: TrackKind::Video,
        order: 0,
        gain_centidb: 0,
        clips: vec![clip],
    };
    let mut facts = [
        sequence_id.clone(),
        track.id.clone(),
        track.clips[0].id.clone(),
        track.clips[0].source_id.clone(),
    ]
    .into_iter()
    .map(|id| RawFact {
        sha256: projects::hash(id.as_str().as_bytes()),
        bytes: 36,
        id,
    })
    .collect::<Vec<_>>();
    facts.sort_by(|left, right| left.id.cmp(&right.id));
    let capture = MixedCapture {
        project_id: ProjectId::parse(uuid::Uuid::new_v4().to_string()).unwrap(),
        project_revision: Revision(4),
        sequence_id: sequence_id.clone(),
        range,
        settings: MediaSettings {
            width: WIDTH as u32,
            height: HEIGHT as u32,
            frame_rate,
            sample_rate: 48000,
            audio_layout: AudioLayout::Mono,
        },
        header_sha256: "b".repeat(64),
        header_bytes: 36,
        facts,
        tracks: vec![track],
        composition: None,
    };
    let contract: RenderContractV2 = serde_json::from_value(json!({
        "contract_kind":"media_v2","sequence_id":sequence_id,"revision":"4","range":range,
        "output":{"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le","destination":{"kind":"download"}},
    }))
    .unwrap();
    let tools = engine
        .qualify_mixed_compiler(false, &capture, cancel.clone())
        .await
        .unwrap();
    let plan = MediaPlanV2::compile(
        &contract,
        capture,
        vec![binding],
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
        workspace,
        max_bytes: 16 * 1024 * 1024,
        deadline: TEST_DEADLINE,
        cancel: cancel.clone(),
    };
    let stage = || {
        engine.stage_mixed_original(
            &original,
            SourceStamp::capture_resolved(source).unwrap(),
            &plan.payload.sources,
            limits(),
        )
    };
    let staged = vec![stage().await.unwrap()];
    let normalized = fixture::probe(&media.bin, staged[0].path()).await["streams"][0].clone();
    let candidate = engine
        .verify_mixed_candidate(&plan, &[&original], &staged, limits())
        .await
        .unwrap();
    assert_eq!(candidate.proof().video_frames, 30);
    assert_eq!(candidate.proof().audio_samples, 48_048);
    let output = workspace.path().join("edited.mkv");
    let parent = workspace.object_identity().unwrap();
    let job = id();
    engine
        .publish_verified_mixed(MixedPublishRequest {
            candidate,
            originals: staged,
            output: &output,
            parent: &parent,
            job_id: job.as_str(),
            cancel: cancel.clone(),
            observer: Arc::new(|_| Box::pin(async { Ok(()) })),
        })
        .await
        .unwrap();
    let still = engine
        .export_mixed_picture_png(
            &plan.payload.capture,
            STILL_FRAME,
            &plan.payload.sources,
            &[&original],
            vec![stage().await.unwrap()],
            limits(),
        )
        .await
        .unwrap();
    Rendered {
        source_stream,
        normalized,
        output,
        png: still.bytes,
    }
}
