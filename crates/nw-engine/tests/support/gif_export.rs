use crate::fixture::Media;
use nw_domain::{
    gif_export::{Input, Loop, MAX_ADDITIONAL_REPEATS, PalettePolicy, Playback, Settings},
    media::{
        AudioLayout, CapturedOccurrence, CapturedTrack, MediaSettings, MixedCapture,
        OccurrenceSource, RawFact,
    },
    projects::{
        self, EntityId, ProjectId, Revision, TrackKind,
        effects::{ClipEffect, PictureEffect, SignalDomain},
    },
    time::{Rational, TimeRange},
};
use nw_engine::{Engine, MixedProcessLimits};
use nw_platform::{files::DirectoryStamp, process};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

#[path = "gif_export/encoded_witness.rs"]
mod encoded_witness;

const LIMIT: Duration = Duration::from_secs(30);

fn id() -> EntityId {
    EntityId::parse(uuid::Uuid::new_v4().to_string()).unwrap()
}

fn seconds(start: i64, end: i64) -> TimeRange {
    TimeRange {
        start: Rational::new(start, 1).unwrap(),
        end: Rational::new(end, 1).unwrap(),
    }
}

fn capture(source_colors: &[[u8; 3]]) -> MixedCapture {
    let extent = i64::try_from(source_colors.len()).unwrap();
    let mut track = CapturedTrack {
        id: id(),
        kind: TrackKind::Video,
        order: 0,
        gain_centidb: 0,
        clips: (0..extent)
            .zip(source_colors.iter().copied())
            .map(|(start, rgb)| CapturedOccurrence {
                id: id(),
                occurrence_id: id(),
                source_id: id(),
                sequence_range: seconds(start, start + 1),
                source_range: seconds(0, 1),
                rate: Rational::new(1, 1).unwrap(),
                source: OccurrenceSource::SolidColor { rgb },
                picture_effects: Vec::new(),
                straight_alpha: None,
                gain_centidb: 0,
            })
            .collect(),
    };
    track.clips[0].picture_effects.push(ClipEffect {
        id: id(),
        effect: PictureEffect::BrightnessContrast {
            signal_domain: SignalDomain::Rgb8,
            brightness_steps: -11,
            contrast_basis_points: 10_000,
            bypass: false,
            enable_keys: Vec::new(),
        },
    });
    let sequence_id = id();
    let mut facts = vec![sequence_id.clone(), track.id.clone()];
    for clip in &track.clips {
        facts.extend([clip.id.clone(), clip.source_id.clone()]);
    }
    facts.sort();
    MixedCapture {
        project_id: ProjectId::parse(uuid::Uuid::new_v4().to_string()).unwrap(),
        project_revision: Revision(4),
        sequence_id,
        range: seconds(0, extent),
        settings: MediaSettings {
            width: 64,
            height: 48,
            frame_rate: Rational::new(20, 1).unwrap(),
            sample_rate: 48000,
            audio_layout: AudioLayout::Mono,
        },
        header_sha256: "b".repeat(64),
        header_bytes: 36,
        facts: facts
            .into_iter()
            .map(|id| RawFact {
                sha256: projects::hash(id.as_str().as_bytes()),
                bytes: 36,
                id,
            })
            .collect(),
        tracks: vec![track],
        composition: None,
    }
}

async fn component(path: &str, args: &[&str], limit: usize, cancel: &CancellationToken) -> Vec<u8> {
    process::run(
        Path::new(path),
        &args.iter().copied().map(str::to_owned).collect::<Vec<_>>(),
        LIMIT,
        limit,
        cancel.clone(),
    )
    .await
    .unwrap()
    .stdout
}

async fn independent_palette(engine: &Engine, cancel: &CancellationToken) -> String {
    // Drive the palette with independently calculated RGB colors of the retained edits.
    let bytes = component(
        &engine.ffmpeg.path,
        &[
            "-hide_banner",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=0xcf0515:s=48x36:r=10:d=1,format=bgra",
            "-f",
            "lavfi",
            "-i",
            "color=c=0x1724d7:s=48x36:r=10:d=1,format=bgra",
            "-filter_complex_threads",
            "1",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0,palettegen=stats_mode=full:reserve_transparent=0[p]",
            "-map",
            "[p]",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-frames:v",
            "1",
            "-c:v",
            "png",
            "-threads:v",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "image2pipe",
            "pipe:1",
        ],
        16 * 1024,
        cancel,
    )
    .await;
    projects::hash(&bytes)
}

async fn decode(engine: &Engine, file: &str, bytes: usize, cancel: &CancellationToken) -> Vec<u8> {
    component(
        &engine.ffmpeg.path,
        &[
            "-hide_banner",
            "-v",
            "error",
            "-ignore_loop",
            "1",
            "-i",
            file,
            "-fps_mode",
            "passthrough",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        bytes,
        cancel,
    )
    .await
}

async fn clock(
    engine: &Engine,
    file: &str,
    ignore_loop: &str,
    observation_cap: usize,
    cancel: &CancellationToken,
) -> Vec<(u64, u64)> {
    let observations = format!("%+#{observation_cap}");
    let facts = component(
        &engine.ffprobe.path,
        &[
            "-v",
            "error",
            "-ignore_loop",
            ignore_loop,
            "-read_intervals",
            &observations,
            "-i",
            file,
            "-show_entries",
            "stream=codec_name,width,height,time_base:frame=pts,duration",
            "-of",
            "json",
        ],
        16 * 1024,
        cancel,
    )
    .await;
    let probe: Value = serde_json::from_slice(&facts).unwrap();
    assert_eq!(
        probe["streams"][0],
        json!({"codec_name":"gif","width":48,"height":36,"time_base":"1/100"})
    );
    probe["frames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|frame| {
            (
                frame["pts"].as_u64().unwrap(),
                frame["duration"].as_u64().unwrap(),
            )
        })
        .collect()
}

async fn exercise_playback(
    engine: &Engine,
    workspace: &DirectoryStamp,
    cancel: &CancellationToken,
) -> Vec<Value> {
    let capture = capture(&[
        [218, 16, 32],
        [71, 77, 91],
        [13, 233, 31],
        [23, 36, 215],
        [236, 190, 29],
    ]);
    let mut request = Input {
        sequence_id: capture.sequence_id.clone(),
        revision: capture.project_revision,
        keep_ranges: [seconds(0, 2), seconds(3, 5)],
        settings: Settings {
            width: 48,
            fps: 1,
            palette_policy: PalettePolicy::FullFrame,
            loop_mode: Loop::Once,
            playback: Playback::default(),
        },
    };
    let retained_rgba = [
        [207, 5, 21, 255],
        [71, 77, 91, 255],
        [23, 36, 215, 255],
        [236, 190, 29, 255],
    ];
    let mut cases = Vec::new();
    for (boomerang, mode, order) in [
        (false, Loop::Once, &[0, 1, 2, 3, 0, 1, 2, 3][..]),
        (
            true,
            Loop::Forever,
            &[0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1][..],
        ),
    ] {
        request.settings.playback = Playback {
            boomerang,
            repeat_count: 1,
        };
        request.settings.loop_mode = mode;
        let gif = engine
            .export_mixed_gif(
                &capture,
                &request,
                &[],
                &[],
                vec![],
                MixedProcessLimits {
                    workspace,
                    max_bytes: 96 * 1024,
                    deadline: LIMIT,
                    cancel: cancel.clone(),
                },
            )
            .await
            .unwrap();
        let artifact = workspace.path().join("repeated.gif");
        std::fs::write(&artifact, &gif.bytes).unwrap();
        let file = artifact.to_str().unwrap();
        let expected = order
            .iter()
            .flat_map(|&index| retained_rgba[index].repeat(48 * 36))
            .collect::<Vec<_>>();
        assert_eq!(decode(engine, file, expected.len(), cancel).await, expected);
        assert_eq!(
            clock(engine, file, "1", order.len() + 1, cancel).await,
            (0..order.len() as u64)
                .map(|index| (index * 100, 100))
                .collect::<Vec<_>>()
        );
        let live_frames = order.len() + usize::from(mode == Loop::Forever);
        assert_eq!(
            clock(engine, file, "0", order.len() + 1, cancel).await,
            (0..live_frames as u64)
                .map(|index| (index * 100, 100))
                .collect::<Vec<_>>()
        );
        cases.push(json!({
            "playback": request.settings.playback,
            "loop": mode,
            "stored_frames": order.len(),
            "bounded_live_frames": live_frames,
            "decoded_rgba_sha256": projects::hash(&expected),
            "encoded_sha256": projects::hash(&gif.bytes),
        }));
    }
    cases
}

async fn exercise_fractional(
    engine: &Engine,
    workspace: &DirectoryStamp,
    cancel: &CancellationToken,
) -> Value {
    let colors = [
        [218, 16, 32],
        [55, 68, 81],
        [13, 233, 31],
        [84, 19, 43],
        [69, 23, 77],
        [95, 37, 87],
        [23, 36, 215],
        [92, 15, 33],
        [236, 190, 29],
        [67, 42, 31],
        [45, 86, 34],
    ];
    let mut capture = capture(&colors);
    let time = |frame| Rational::new(frame * 1001, 30_000).unwrap();
    let keep = |start, end| TimeRange {
        start: time(start),
        end: time(end),
    };
    capture.settings.frame_rate = Rational::new(30_000, 1001).unwrap();
    capture.range = keep(0, 11);
    for (i, clip) in capture.tracks[0].clips.iter_mut().enumerate() {
        let i = i64::try_from(i).unwrap();
        clip.sequence_range = keep(i, i + 1);
        clip.source_range = keep(0, 1);
    }
    let request = Input {
        sequence_id: capture.sequence_id.clone(),
        revision: capture.project_revision,
        keep_ranges: [keep(0, 5), keep(6, 11)],
        settings: Settings {
            width: 48,
            fps: 10,
            palette_policy: PalettePolicy::FullFrame,
            loop_mode: Loop::Once,
            playback: Playback::default(),
        },
    };
    let timed = request.resolve(&capture.settings).unwrap();
    assert_eq!(timed.keep_ticks, [(0, 5), (6, 11)]);
    assert_eq!(timed.frames, 4);
    assert_eq!(
        timed
            .resampled
            .unwrap()
            .map(|range| (range.source_frames, range.output_frames)),
        [(3, 2), (3, 2)]
    );
    let mut invalid = request.clone();
    invalid.keep_ranges[0] = keep(0, 1);
    assert!(
        invalid
            .resolve(&capture.settings)
            .is_err_and(|error| error.code == "INVALID_GIF_EXPORT")
    );
    invalid.keep_ranges[0].end = Rational::new(1001, 60_000).unwrap();
    assert!(
        invalid
            .resolve(&capture.settings)
            .is_err_and(|error| error.code == "OFF_GRID")
    );
    let mut half = request.clone();
    let mut other_grid = capture.settings.clone();
    other_grid.frame_rate = Rational::new(20, 3).unwrap();
    half.settings.fps = 5;
    half.keep_ranges = [
        TimeRange {
            start: Rational::ZERO,
            end: Rational::new(3, 10).unwrap(),
        },
        TimeRange {
            start: Rational::new(3, 5).unwrap(),
            end: Rational::new(9, 10).unwrap(),
        },
    ];
    let half_rounded = half.resolve(&other_grid).unwrap();
    assert_eq!(
        half_rounded
            .resampled
            .unwrap()
            .map(|range| range.output_frames),
        [2, 2]
    );
    let mut aligned = request.clone();
    other_grid.frame_rate = Rational::new(25, 2).unwrap();
    aligned.settings.fps = 25;
    aligned.keep_ranges = [seconds(0, 2), seconds(4, 6)];
    assert_eq!(
        aligned
            .resolve(&other_grid)
            .unwrap()
            .resampled
            .unwrap()
            .map(|range| (range.source_frames, range.output_frames)),
        [(25, 50), (25, 50)]
    );
    other_grid.frame_rate = Rational::new(25, 1).unwrap();
    assert!(aligned.resolve(&other_grid).unwrap().resampled.is_none());
    let gif = engine
        .export_mixed_gif(
            &capture,
            &request,
            &[],
            &[],
            vec![],
            MixedProcessLimits {
                workspace,
                max_bytes: 96 * 1024,
                deadline: LIMIT,
                cancel: cancel.clone(),
            },
        )
        .await
        .unwrap();
    let path = workspace.path().join("fractional.gif");
    std::fs::write(&path, &gif.bytes).unwrap();
    let file = path.to_str().unwrap();
    // At 10 fps each 5-tick interval rounds to two frames. Their covering
    // source ticks are 0 and 2 relative to each range. The edit subtracts 11 from the first RGB pixel.
    let mut first = colors[0].map(|channel| channel - 11).to_vec();
    first.push(255);
    let expected = [
        first,
        [colors[2].as_slice(), &[255]].concat(),
        [colors[6].as_slice(), &[255]].concat(),
        [colors[8].as_slice(), &[255]].concat(),
    ]
    .into_iter()
    .flat_map(|rgba| rgba.repeat(48 * 36))
    .collect::<Vec<_>>();
    assert_eq!(decode(engine, file, expected.len(), cancel).await, expected);
    assert_eq!(
        clock(engine, file, "1", 5, cancel).await,
        [(0, 10), (10, 10), (20, 10), (30, 10)]
    );
    json!({"source_fps":"30000/1001","output_fps":10,"source_ticks":[0,2,6,8],"encoded_sha256":projects::hash(&gif.bytes)})
}

async fn exercise_aligned(
    engine: &Engine,
    workspace: &DirectoryStamp,
    cancel: &CancellationToken,
) -> Value {
    let mut capture = capture(&[
        [218, 16, 32],
        [55, 68, 81],
        [13, 233, 31],
        [95, 37, 87],
        [23, 36, 215],
        [84, 19, 43],
        [236, 190, 29],
    ]);
    let frames = |start, end| TimeRange {
        start: Rational::new(start, 60).unwrap(),
        end: Rational::new(end, 60).unwrap(),
    };
    capture.settings.frame_rate = Rational::new(60, 1).unwrap();
    capture.range = frames(0, 32);
    let edges = [0, 1, 2, 12, 20, 21, 22, 32];
    for (clip, edge) in capture.tracks[0].clips.iter_mut().zip(edges.windows(2)) {
        clip.sequence_range = frames(edge[0], edge[1]);
        clip.source_range = frames(0, edge[1] - edge[0]);
    }
    let request = Input {
        sequence_id: capture.sequence_id.clone(),
        revision: capture.project_revision,
        keep_ranges: [frames(0, 12), frames(20, 32)],
        settings: Settings {
            width: 48,
            fps: 25,
            palette_policy: PalettePolicy::FullFrame,
            loop_mode: Loop::Once,
            playback: Playback::default(),
        },
    };
    let gif = engine
        .export_mixed_gif(
            &capture,
            &request,
            &[],
            &[],
            vec![],
            MixedProcessLimits {
                workspace,
                max_bytes: 96 * 1024,
                deadline: LIMIT,
                cancel: cancel.clone(),
            },
        )
        .await
        .unwrap();
    let path = workspace.path().join("aligned.gif");
    std::fs::write(&path, &gif.bytes).unwrap();
    let file = path.to_str().unwrap();
    // The source ticks are 0, 2, 4, 7, 9 and 20, 22, 24, 27, 29.
    // The first picture of each keep differs from the next timeline frame.
    let expected = [
        [207, 5, 21, 255].repeat(48 * 36),
        [13, 233, 31, 255].repeat(4 * 48 * 36),
        [23, 36, 215, 255].repeat(48 * 36),
        [236, 190, 29, 255].repeat(4 * 48 * 36),
    ]
    .concat();
    assert_eq!(decode(engine, file, expected.len(), cancel).await, expected);
    assert_eq!(
        clock(engine, file, "1", 11, cancel).await,
        (0..10).map(|frame| (frame * 4, 4)).collect::<Vec<_>>()
    );
    json!({"source_fps":60,"output_fps":25,"source_ticks":[0,2,4,7,9,20,22,24,27,29],
        "encoded_sha256":projects::hash(&gif.bytes)})
}

pub(crate) async fn exercise(engine: &Engine, media: &Media, cancel: &CancellationToken) -> Value {
    let path =
        nw_platform::security::private_directory(&media.directory.path().join("two-range-gif"))
            .unwrap();
    let workspace = DirectoryStamp::capture_resolved(&path).unwrap();
    let capture = capture(&[[218, 16, 32], [13, 233, 31], [23, 36, 215]]);
    let mut request = Input {
        sequence_id: capture.sequence_id.clone(),
        revision: capture.project_revision,
        keep_ranges: [seconds(0, 1), seconds(2, 3)],
        settings: Settings {
            width: 48,
            fps: 10,
            palette_policy: PalettePolicy::FullFrame,
            loop_mode: Loop::Once,
            playback: Playback::default(),
        },
    };
    let capacity = engine.media_process_capacity();
    let expired = engine
        .export_mixed_gif(
            &capture,
            &request,
            &[],
            &[],
            vec![],
            MixedProcessLimits {
                workspace: &workspace,
                max_bytes: 96 * 1024,
                deadline: Duration::ZERO,
                cancel: cancel.clone(),
            },
        )
        .await;
    assert!(expired.is_err_and(|error| error.code == "PROCESS_TIMEOUT"));
    assert_eq!(engine.media_process_capacity(), capacity);
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 0);
    let mut old_wire = serde_json::to_value(&request).unwrap();
    assert!(old_wire["settings"].get("playback").is_none());
    assert_eq!(
        serde_json::from_value::<Input>(old_wire.clone()).unwrap(),
        request
    );
    old_wire["settings"]["playback"] = json!({});
    assert_eq!(serde_json::from_value::<Input>(old_wire).unwrap(), request);
    let expected_palette = independent_palette(engine, cancel).await;
    let frame_pixels = 48 * 36;
    let expected = [
        [207, 5, 21, 255].repeat(frame_pixels * 10),
        [23, 36, 215, 255].repeat(frame_pixels * 10),
    ]
    .concat();
    let mut cases = Vec::new();
    for (mode, expected_frames) in [(Loop::Once, 20_u64), (Loop::Forever, 21_u64)] {
        request.settings.loop_mode = mode;
        let gif = engine
            .export_mixed_gif(
                &capture,
                &request,
                &[],
                &[],
                vec![],
                MixedProcessLimits {
                    workspace: &workspace,
                    max_bytes: 96 * 1024,
                    deadline: LIMIT,
                    cancel: cancel.clone(),
                },
            )
            .await
            .unwrap();
        encoded_witness::check(
            &gif.bytes,
            request.resolve(&capture.settings).unwrap(),
            mode,
        );
        assert_eq!(gif.palette_sha256, expected_palette);
        let artifact = path.join("edited.gif");
        std::fs::write(&artifact, &gif.bytes).unwrap();
        let file = artifact.to_str().unwrap();
        let decoded = decode(engine, file, expected.len(), cancel).await;
        assert!(
            decoded == expected,
            "The GIF retained frames do not match both independently computed RGB intervals"
        );
        assert_eq!(
            clock(engine, file, "0", 21, cancel).await,
            (0..expected_frames)
                .map(|index| (index * 10, 10))
                .collect::<Vec<_>>()
        );
        cases.push(json!({"loop":mode,"observed_frames_with_repeat_cap":expected_frames,"encoded_sha256":projects::hash(&gif.bytes)}));
    }
    let mut misaligned = request.clone();
    misaligned.keep_ranges[0].end = Rational::new(19, 20).unwrap();
    assert!(misaligned.resolve(&capture.settings).is_err());
    let mut overlapping = request.clone();
    overlapping.keep_ranges[1].start = Rational::new(1, 2).unwrap();
    assert!(overlapping.window().is_err());
    request.settings.playback.repeat_count = MAX_ADDITIONAL_REPEATS + 1;
    assert!(request.window().is_err());
    request.settings.playback = Playback {
        boomerang: true,
        repeat_count: 2,
    };
    assert!(request.resolve(&capture.settings).is_err());
    request.settings.playback.repeat_count = 0;
    request.settings.fps = 1;
    assert!(request.resolve(&capture.settings).is_err());
    json!({
        "retained_frames":20,"frame_delay_centiseconds":10,
        "decoded_rgba_sha256":projects::hash(&expected),"palette_sha256":expected_palette,"cases": cases,
        "playback": exercise_playback(engine, &workspace, cancel).await,
        "fractional_grid": exercise_fractional(engine, &workspace, cancel).await,
        "aligned_grid": exercise_aligned(engine, &workspace, cancel).await,
    })
}
