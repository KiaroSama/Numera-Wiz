use super::*;

const GAP_MESSAGE: &str = "Requested sample lies in a decoded picture gap";
const END_MESSAGE: &str = "Requested sample lies at the exclusive end of the decoded pictures";

#[derive(Clone, Copy)]
enum ExpectedPictures<'a> {
    Frames(&'a [usize]),
    Gap,
    End,
}

use ExpectedPictures::{End, Frames, Gap};

type SampleCase<'a> = (Rational, Rational, Rational, ExpectedPictures<'a>);

fn labeled_picture(ordinal: usize) -> Vec<u8> {
    let label = u8::try_from(ordinal).unwrap();
    [label, !label, label ^ 0x80, 255].repeat(64 * 48)
}

pub(super) async fn exercise(
    engine: &Engine,
    directory: &DirectoryStamp,
    previous: &MediaPlanV2,
    request: &RenderContractV2,
    token: &CancellationToken,
) {
    let fps = |rate| Rational::new(rate, 1).unwrap();
    let ms = |time| Rational::new(time, 1_000).unwrap();
    let raw = directory.path().join("registered-clock-source.bgra");
    let frames: Vec<_> = (0..100).flat_map(labeled_picture).collect();
    std::fs::write(&raw, frames).unwrap();
    for (case, selection) in [
        ("continuous", "select=1"),
        ("gap", "select=not(between(n\\,10\\,11))"),
    ] {
        let source = directory
            .path()
            .join(format!("registered-clock-{case}.mkv"));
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
                "25",
                "-i",
                raw.to_str().unwrap(),
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=192000:cl=7.1:d=4,aformat=sample_fmts=s16",
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-vf",
                selection,
                "-fps_mode",
                "passthrough",
                "-c:v",
                "ffv1",
                "-threads:v",
                "1",
                "-c:a",
                "pcm_s16le",
                source.to_str().unwrap(),
            ],
            token,
        )
        .await;
        let cases: &[SampleCase<'_>] = if case == "continuous" {
            &[
                (fps(50), ms(20), fps(1), Frames(&[0, 1, 1, 2])),
                (fps(60), ms(0), fps(1), Frames(&[0, 0, 0, 1, 1, 2])),
                (
                    fps(50),
                    ms(9),
                    Rational::new(3, 2).unwrap(),
                    Frames(&[0, 0, 1, 2]),
                ),
                (fps(50), ms(2_020), fps(1), Frames(&[50, 51, 51, 52])),
                (fps(50), ms(3_960), fps(1), Frames(&[99, 99])),
                (fps(25), ms(40), fps(1), Frames(&[1, 2])),
            ]
        } else {
            &[
                (fps(50), ms(480), fps(1), Frames(&[12])),
                (fps(50), ms(420), fps(1), Gap),
            ]
        };

        exercise_cases(
            engine,
            directory,
            previous,
            request,
            token,
            (&source, "25/1", true),
            cases,
        )
        .await;
    }
    exercise_vfr(engine, directory, previous, request, token).await;
    exercise_windowed_export(engine, directory, previous, request, token).await;
}

async fn exercise_cases(
    engine: &Engine,
    directory: &DirectoryStamp,
    previous: &MediaPlanV2,
    request: &RenderContractV2,
    token: &CancellationToken,
    (source, expected_rate, large): (&Path, &str, bool),
    cases: &[SampleCase<'_>],
) {
    let asset = engine
        .register(source.to_path_buf(), "fixture".into(), token.clone())
        .await
        .unwrap();
    assert_eq!(
        asset.identity.bytes.parse::<u64>().unwrap() > 8 * 1024 * 1024,
        large
    );
    assert_eq!(
        asset.probe.stream_details[&0]["r_frame_rate"],
        expected_rate
    );
    if !large {
        assert_eq!(asset.probe.stream_details[&0]["avg_frame_rate"], "1000/1");
    }
    let mut capture = previous.payload.capture.clone();
    capture.tracks.truncate(1);
    capture.tracks[0].clips.truncate(1);
    let source_clip = &mut capture.tracks[0].clips[0];
    source_clip.source = registered(&asset, 0, TrackKind::Video);
    let binding = bind_mixed_source(source_clip, &asset, "a".repeat(64)).unwrap();
    let limits = || MixedProcessLimits {
        workspace: directory,
        max_bytes: 16 * 1024 * 1024,
        deadline: TEST_DEADLINE,
        cancel: token.clone(),
    };
    let stage = engine
        .stage_mixed_original(
            &asset,
            SourceStamp::capture_resolved(&source_path(source).unwrap()).unwrap(),
            std::slice::from_ref(&binding),
            limits(),
        )
        .await
        .unwrap();
    for (case, &(rate, first, speed, expected)) in cases.iter().enumerate() {
        let mut capture = capture.clone();
        let count = match expected {
            Frames(indices) => indices.len(),
            Gap | End => 1,
        };
        let duration = Rational::new(rate.denominator(), rate.numerator())
            .unwrap()
            .checked_mul(Rational::new(i64::try_from(count).unwrap(), 1).unwrap())
            .unwrap();
        capture.settings.frame_rate = rate;
        capture.range.end = duration;
        let clip = &mut capture.tracks[0].clips[0];
        clip.sequence_range = capture.range;
        clip.source_range = TimeRange {
            start: first,
            end: first
                .checked_add(duration.checked_mul(speed).unwrap())
                .unwrap(),
        };
        clip.rate = speed;
        let mut contract = request.clone();
        contract.range = capture.range;
        let plan = MediaPlanV2::compile(
            &contract,
            capture,
            vec![binding.clone()],
            previous.payload.tools.clone(),
            MixedReview {
                root_id: id().as_str(),
                application_build: &"c".repeat(64),
                principal: "fixture",
                id: id().as_str(),
                now: 10,
            },
        )
        .unwrap();
        if !large && case == 0 {
            let mut alternate = asset.clone();
            alternate
                .probe
                .verification_scope
                .push_str(" Different reviewed probe.");
            let mut alternate_capture = plan.payload.capture.clone();
            let clip = &mut alternate_capture.tracks[0].clips[0];
            clip.source = registered(&alternate, 0, TrackKind::Video);
            let alternate_source = bind_mixed_source(clip, &alternate, "a".repeat(64)).unwrap();
            let alternate_plan = MediaPlanV2::compile(
                &contract,
                alternate_capture,
                vec![alternate_source],
                previous.payload.tools.clone(),
                MixedReview {
                    root_id: id().as_str(),
                    application_build: &"c".repeat(64),
                    principal: "fixture",
                    id: id().as_str(),
                    now: 10,
                },
            )
            .unwrap();
            let mismatch = engine
                .verify_mixed_candidate(
                    &alternate_plan,
                    &[&alternate],
                    std::slice::from_ref(&stage),
                    limits(),
                )
                .await;
            assert!(mismatch.is_err_and(|error| error.code == "SOURCE_CHANGED"));
        }
        let actual = engine
            .verify_mixed_candidate(&plan, &[&asset], std::slice::from_ref(&stage), limits())
            .await;
        match expected {
            Frames(indices) => {
                let candidate = actual.unwrap();
                assert_eq!(
                    candidate.proof().video_frames,
                    u64::try_from(count).unwrap()
                );
                let expected = indices
                    .iter()
                    .flat_map(|&ordinal| labeled_picture(ordinal))
                    .collect::<Vec<_>>();
                assert_eq!(
                    candidate.proof().video_sha256,
                    hex::encode(Sha256::digest(&expected))
                );
            }
            Gap => {
                let error = actual.err().expect("The sample lies in a decoded gap");
                assert_eq!(error.code, "UNSUPPORTED_SOURCE_CLOCK");
                assert_eq!(error.message, GAP_MESSAGE);
            }
            End => {
                let error = actual.err().expect("No covering picture at EOF");
                assert_eq!(error.code, "UNSUPPORTED_SOURCE_CLOCK");
                assert_eq!(error.message, END_MESSAGE);
            }
        }
    }
}

async fn exercise_vfr(
    engine: &Engine,
    directory: &DirectoryStamp,
    previous: &MediaPlanV2,
    request: &RenderContractV2,
    token: &CancellationToken,
) {
    let rate = |numerator, denominator| Rational::new(numerator, denominator).unwrap();
    let ms = |time| rate(time, 1_000);
    let raw = directory.path().join("registered-vfr-source.bgra");
    let video = (0..6).flat_map(labeled_picture).collect::<Vec<_>>();
    std::fs::write(&raw, video).unwrap();
    let pts = "if(eq(N,0),0,if(eq(N,1),40,if(eq(N,2),100,if(eq(N,3),160,if(eq(N,4),220,300)))))";
    let full_duration = "if(eq(N,0),40,if(eq(N,4),80,if(eq(N,5),30,60)))";
    for (name, source_duration) in [
        ("six", full_duration),
        ("compact", full_duration),
        (
            "gap",
            "if(eq(N,2),35,if(eq(N,0),40,if(eq(N,4),80,if(eq(N,5),30,60))))",
        ),
    ] {
        let clock = format!("setts=ts='{pts}':duration='{source_duration}':time_base=1/1000");
        let source = directory.path().join(format!("registered-vfr-{name}.mkv"));
        let large = name != "compact";
        let mut args = vec![
            "-f",
            "rawvideo",
            "-pixel_format",
            "bgra",
            "-video_size",
            "64x48",
            "-framerate",
            "1000",
            "-i",
            raw.to_str().unwrap(),
        ];
        if large {
            args.extend([
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=192000:cl=7.1:d=4,aformat=sample_fmts=s16",
            ]);
        }
        args.extend(["-map", "0:v:0"]);
        if large {
            args.extend(["-map", "1:a:0", "-c:a", "pcm_s16le"]);
        }
        args.extend([
            "-c:v",
            "ffv1",
            "-threads:v",
            "1",
            "-enc_time_base:v",
            "1:1000",
            "-fps_mode",
            "passthrough",
            "-bsf:v",
            &clock,
            source.to_str().unwrap(),
        ]);
        ffmpeg(engine, &args, token).await;
        let cases: &[SampleCase<'_>] = if name == "six" {
            &[
                (rate(100, 11), ms(0), rate(1, 1), Frames(&[0, 2, 4])),
                (rate(50, 1), rate(1, 2_000), rate(1, 1), Frames(&[0, 0, 1])),
                (
                    rate(50, 1),
                    ms(9),
                    rate(3, 2),
                    Frames(&[0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5]),
                ),
                (rate(50, 1), ms(205), rate(2, 1), Frames(&[3, 4, 4])),
                (rate(100, 1), ms(300), rate(1, 1), Frames(&[5, 5, 5])),
                (rate(100, 1), ms(329), rate(1, 1), Frames(&[5])),
                (rate(100, 1), ms(330), rate(1, 1), End),
            ]
        } else if name == "compact" {
            &[
                (rate(50, 1), ms(3), rate(1, 1), Frames(&[0, 0, 1])),
                (rate(25, 1), ms(20), rate(1, 1), Frames(&[0, 1, 2])),
            ]
        } else {
            &[
                (rate(100, 1), ms(145), rate(1, 1), Gap),
                (rate(30, 1), ms(120), rate(3, 2), Frames(&[2, 3])),
            ]
        };
        exercise_cases(
            engine,
            directory,
            previous,
            request,
            token,
            (&source, "50/1", large),
            cases,
        )
        .await;
    }
}

async fn exercise_windowed_export(
    engine: &Engine,
    directory: &DirectoryStamp,
    previous: &MediaPlanV2,
    request: &RenderContractV2,
    token: &CancellationToken,
) {
    // The pinned source has a 24 fps clock, 240-picture GOPs, and B-frames.
    let source = directory.path().join("windowed-registered.mp4");
    std::fs::write(&source, include_bytes!("fixtures/windowed-registered.mp4")).unwrap();
    let asset = engine
        .register(source.clone(), "fixture".into(), token.clone())
        .await
        .unwrap();
    assert_eq!(
        asset.identity.sha256,
        "61e8978fd7d01feba3852fcef4decc4d34df87ed56adf36ee66d85fd57829b16"
    );
    // Each independent reference fits the fixture runner's 512 KiB stdout limit.
    let source_path_text = source.to_str().unwrap();
    let pictures = |filter: &'static str, count: &'static str| async move {
        ffmpeg(
            engine,
            &[
                "-threads",
                "1",
                "-i",
                source_path_text,
                "-an",
                "-vf",
                filter,
                "-fps_mode",
                "passthrough",
                "-c:v",
                "rawvideo",
                "-threads:v",
                "1",
                "-frames:v",
                count,
                "-f",
                "rawvideo",
                "-",
            ],
            token,
        )
        .await
    };
    let expected = pictures(
        "select=between(n\\,1437\\,1461),setsar=1,format=bgr0,format=bgra",
        "25",
    )
    .await;
    let tail_pictures = pictures(
        "select=gte(n\\,2136),setsar=1,format=bgr0,format=bgra",
        "24",
    )
    .await;
    let frame_bytes = 96 * 48 * 4;
    assert_eq!(expected.len(), 25 * frame_bytes);
    assert_eq!(tail_pictures.len(), 24 * frame_bytes);
    // The equal-rate start lies on the original stream timebase, but not on
    // a frame boundary. That case still needs the interval verifier.
    for (rate, capture_origin, tail, full_stage) in [
        (48, Rational::new(599, 10).unwrap(), false, false),
        (24, Rational::new(736_051, 12_288).unwrap(), false, false),
        (24, Rational::new(736_051, 12_288).unwrap(), false, true),
        (24, Rational::new(89, 1).unwrap(), true, false),
    ] {
        let duration = Rational::new(1, 1).unwrap();
        let mut capture = previous.payload.capture.clone();
        capture.tracks.truncate(1);
        capture.tracks[0].clips.truncate(1);
        capture.range.end = duration;
        capture.settings.width = 96;
        capture.settings.height = 48;
        capture.settings.frame_rate = Rational::new(i64::try_from(rate).unwrap(), 1).unwrap();
        let clip = &mut capture.tracks[0].clips[0];
        clip.source = registered(&asset, 0, TrackKind::Video);
        clip.source_range = TimeRange {
            start: capture_origin,
            end: capture_origin.checked_add(duration).unwrap(),
        };
        clip.sequence_range = capture.range;
        clip.rate = duration;
        let binding = bind_mixed_source(clip, &asset, "a".repeat(64)).unwrap();
        let mut contract = request.clone();
        contract.range = capture.range;
        let plan = MediaPlanV2::compile(
            &contract,
            capture,
            vec![binding],
            previous.payload.tools.clone(),
            MixedReview {
                root_id: id().as_str(),
                application_build: &"c".repeat(64),
                principal: "fixture",
                id: id().as_str(),
                now: 10,
            },
        )
        .unwrap();

        let limits = |max_bytes| MixedProcessLimits {
            workspace: directory,
            max_bytes,
            deadline: TEST_DEADLINE,
            cancel: token.clone(),
        };
        let original = || SourceStamp::capture_resolved(&source_path(&source).unwrap()).unwrap();
        assert!(Engine::mixed_export_may_stage_window(&plan, &asset).unwrap());
        if tail {
            let stage_count = || {
                let mut count = 0;
                directory
                    .for_each_entry(|path| {
                        if path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.starts_with(".numera-owned-mixed-input-"))
                        {
                            count += 1;
                        }
                        Ok(())
                    })
                    .unwrap();
                count
            };
            let before = stage_count();
            let denied = engine
                .stage_mixed_export_original_with_budget(
                    &asset,
                    original(),
                    &plan,
                    limits(16 * 1024 * 1024),
                    |frames| {
                        assert_eq!(frames, None);
                        Err(nw_domain::DomainError::new(
                            "SCRATCH_EXHAUSTED",
                            "The full fixture reservation was refused",
                        ))
                    },
                )
                .await
                .err()
                .expect("Whole-source fallback must obtain fresh admission");
            assert_eq!(denied.code, "SCRATCH_EXHAUSTED");
            assert_eq!(stage_count(), before);
        }
        let stage = if full_stage {
            engine
                .stage_mixed_original(
                    &asset,
                    original(),
                    &plan.payload.sources,
                    limits(16 * 1024 * 1024),
                )
                .await
        } else if tail {
            engine
                .stage_mixed_export_original(&asset, original(), &plan, limits(16 * 1024 * 1024))
                .await
        } else {
            engine
                .stage_mixed_export_original_with_budget(
                    &asset,
                    original(),
                    &plan,
                    limits(16 * 1024 * 1024),
                    |frames| {
                        assert!((1..=256).contains(&frames.unwrap()));
                        Ok(512 * 1024)
                    },
                )
                .await
        }
        .unwrap();
        if !full_stage {
            let mut different = plan.clone();
            different.id = id().as_str().to_owned();
            let mismatch = engine
                .verify_mixed_candidate(
                    &different,
                    &[&asset],
                    std::slice::from_ref(&stage),
                    limits(16 * 1024 * 1024),
                )
                .await;
            if tail {
                // The last covering picture has no successor. The same valid
                // alternate review works with the resulting full-stage input.
                let candidate = mismatch.unwrap();
                assert_eq!(candidate.proof().video_frames, 24);
                assert_eq!(
                    candidate.proof().video_sha256,
                    hex::encode(Sha256::digest(&tail_pictures))
                );
                continue;
            }
            assert!(mismatch.is_err_and(|error| error.code == "INVALID_PLAN"));
        }

        let candidate = engine
            .verify_mixed_candidate(
                &plan,
                &[&asset],
                std::slice::from_ref(&stage),
                limits(16 * 1024 * 1024),
            )
            .await
            .unwrap();
        assert_eq!(candidate.proof().video_frames, u64::try_from(rate).unwrap());
        let mut digest = Sha256::new();
        for output in 0..rate {
            let original = if rate == 48 {
                // This playback sample is exactly 59.9 + output / 48 seconds.
                (14_376 + 5 * output) / 10
            } else {
                // The other start is inside the same source frame on its tick grid.
                1437 + output
            };
            let start = (original - 1437) * frame_bytes;
            digest.update(&expected[start..start + frame_bytes]);
        }
        assert_eq!(
            candidate.proof().video_sha256,
            hex::encode(digest.finalize())
        );
    }
}
