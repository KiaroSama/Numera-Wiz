//! Compare source-over timing and layer order with exact decoded pixels.
use super::*;
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::CompositionPolicy,
};

pub(super) async fn exercise<'a>(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    limits: &impl Fn() -> MixedProcessLimits<'a>,
) {
    let legacy = &fixture.plan.payload.capture;
    let json = serde_json::to_value(legacy).unwrap();
    assert!(json.get("composition").is_none());
    assert!(
        json["tracks"][0]["clips"][0]
            .get("straight_alpha")
            .is_none()
    );
    assert!(
        serde_json::to_value(&fixture.plan.payload.graph).unwrap()["video"][0]
            .get("foreground")
            .is_none()
    );
    let replayed: MediaPlanV2 =
        serde_json::from_slice(&serde_json::to_vec(fixture.plan).unwrap()).unwrap();
    replayed.validate_hash().unwrap();

    let mut capture = legacy.clone();
    capture.range.end = point(5);
    capture.composition = Some(CompositionPolicy::EncodedRgb8StraightSourceOverV1);
    let mut lower = capture.tracks[0].clone();
    lower.clips = vec![clip(
        OccurrenceSource::SolidColor { rgb: [0, 0, 255] },
        0,
        3,
        0,
    )];
    let mut upper = lower.clone();
    upper.id = id();
    upper.order = 1;
    upper.clips = vec![clip(
        OccurrenceSource::SolidColor { rgb: [255, 0, 0] },
        0,
        3,
        1,
    )];
    upper.clips[0].straight_alpha = Some(128);
    capture.tracks = vec![lower, upper];
    capture.facts.retain(|fact| fact.id == capture.sequence_id);
    for track in &capture.tracks {
        capture.facts.extend(
            [&track.id, &track.clips[0].id, &track.clips[0].source_id].map(|id| RawFact {
                id: id.clone(),
                sha256: projects::hash(id.as_str().as_bytes()),
                bytes: 36,
            }),
        );
    }
    capture.facts.sort_by(|a, b| a.id.cmp(&b.id));
    let mut request = fixture.request.clone();
    request.range = capture.range;

    let mut unapproved = capture.clone();
    unapproved.composition = None;
    assert!(nw_domain::media::compile_mixed_graph(&unapproved).is_err());
    let mut unsupported = capture.clone();
    unsupported.tracks[0].clips[0].straight_alpha = Some(64);
    assert_eq!(
        nw_domain::media::compile_mixed_graph(&unsupported)
            .unwrap_err()
            .code,
        "UNSUPPORTED_COMPOSITION"
    );

    for (ordinal, overlapping) in [[127, 0, 128, 255], [255, 0, 0, 255]]
        .into_iter()
        .enumerate()
    {
        let token = limits().cancel.clone();
        let tools = engine
            .qualify_mixed_compiler(false, &capture, token.clone())
            .await
            .unwrap();
        assert_ne!(
            tools.profile_sha256,
            fixture.plan.payload.tools.profile_sha256
        );
        let plan = MediaPlanV2::compile(
            &request,
            capture.clone(),
            Vec::new(),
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
        let expected = [
            [255, 0, 0, 255],
            overlapping,
            overlapping,
            [0, 0, 128, 255],
            [0, 0, 0, 255],
        ]
        .into_iter()
        .flat_map(|pixel| pixel.repeat(64 * 48))
        .collect::<Vec<_>>();
        let render = engine
            .verify_mixed_candidate(&plan, &[], &[], limits())
            .await
            .unwrap();
        assert_eq!(render.proof().video_frames, 5);
        assert_eq!(render.proof().video_sha256, projects::hash(&expected));

        let still = engine
            .export_mixed_picture_png(&capture, 1, &[], &[], Vec::new(), limits())
            .await
            .unwrap();
        let path = limits()
            .workspace
            .path()
            .join(format!("straight-alpha-{ordinal}.png"));
        std::fs::write(&path, still.bytes).unwrap();
        let decoded = ffmpeg(
            engine,
            &[
                "-f",
                "png_pipe",
                "-i",
                path.to_str().unwrap(),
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
            &token,
        )
        .await;
        std::fs::remove_file(path).unwrap();
        assert_eq!(decoded, overlapping.repeat(64 * 48));

        if ordinal == 0 {
            let layers = nw_domain::media::video_layers(&capture, point(1)).unwrap();
            let foreground = layers.foreground.unwrap();
            let (monitor, graph) = engine
                .source_over_monitor_rgba(
                    [0, 0, 255],
                    foreground.solid_rgb().unwrap(),
                    foreground.straight_alpha.unwrap(),
                    limits().workspace.path().to_owned(),
                    token,
                )
                .await
                .unwrap();
            assert!(graph.is_some());
            assert_eq!(monitor, [128, 0, 127, 255].repeat(WIDTH * HEIGHT));
            capture.tracks.swap(0, 1);
            capture.tracks[0].order = 0;
            capture.tracks[1].order = 1;
        }
    }
}
