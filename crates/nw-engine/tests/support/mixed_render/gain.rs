use super::*;
use nw_domain::{interchange, media::compile_mixed_graph};

fn check_gain_contract(fixture: &PictureFixture<'_>) {
    let baseline = fixture.plan;
    let legacy = serde_json::to_value(baseline).unwrap();
    for track in legacy["payload"]["capture"]["tracks"].as_array().unwrap() {
        for clip in track["clips"].as_array().unwrap() {
            assert!(clip.get("gain_centidb").is_none());
        }
    }
    let legacy_bytes = serde_json::to_vec(baseline).unwrap();
    let reopened = serde_json::from_slice::<MediaPlanV2>(&legacy_bytes).unwrap();
    assert_eq!(reopened.digest().unwrap(), baseline.hash);
    assert_eq!(serde_json::to_vec(&reopened).unwrap(), legacy_bytes);

    let mut capture = baseline.payload.capture.clone();
    capture.tracks[1].gain_centidb = -1200;
    capture.tracks[1].clips[0].gain_centidb = 1200;
    let graph = compile_mixed_graph(&capture).unwrap();
    assert!(!graph.requires_volume());
    assert_eq!(graph, baseline.payload.graph);

    for (gain, sum) in [(-9600, -19200), (2400, 4800)] {
        capture.tracks[1].gain_centidb = gain;
        capture.tracks[1].clips[0].gain_centidb = gain;
        let graph = compile_mixed_graph(&capture).unwrap();
        assert!(graph.requires_volume());
        assert_eq!(graph.audio[0].gain_centidb, sum);
    }

    capture.tracks[1].gain_centidb = 0;
    let track = &capture.tracks[1].id;
    for (code, result) in [
        (
            "OTIO_UNREPRESENTABLE",
            interchange::export_otio(&capture, track),
        ),
        (
            "FCP7_UNREPRESENTABLE",
            interchange::fcp7::export(&capture, track),
        ),
        (
            "FCPXML_UNREPRESENTABLE",
            interchange::fcpxml::export(&capture, track),
        ),
    ] {
        let denied = result.unwrap_err();
        assert_eq!(denied.code, code);
        assert!(denied.message.contains("clip gain"));
    }

    capture.tracks[0].clips[0].gain_centidb = 100;
    let denied = compile_mixed_graph(&capture).unwrap_err();
    assert_eq!(denied.code, "INVALID_PLAN");
    assert!(denied.message.contains("audio occurrence"));
    capture.tracks[0].clips[0].gain_centidb = 0;
    capture.tracks[1].clips[0].gain_centidb = 2401;
    assert!(compile_mixed_graph(&capture).is_err());
}

pub(super) async fn exercise<'a>(
    engine: &Engine,
    fixture: &PictureFixture<'_>,
    audio: &Path,
    av: &Path,
    limits: &impl Fn() -> MixedProcessLimits<'a>,
    token: &CancellationToken,
) -> Vec<u8> {
    check_gain_contract(fixture);
    let mut attenuated = vec![0_f32; 96000];
    for (path, first, output, scale) in [(audio, 12000, 24000, 0.1_f32), (av, 0, 36000, 1.0)] {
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
    let expected = attenuated
        .into_iter()
        .flat_map(|sample| (sample.round_ties_even() as i16).to_le_bytes())
        .collect::<Vec<_>>();
    assert_ne!(expected.as_slice(), fixture.pcm);
    let pcm_sha256 = hex::encode(Sha256::digest(&expected));
    let video_sha256 = hex::encode(Sha256::digest(fixture.video));

    for (track_gain, clip_gain) in [(-2000, 0), (-1000, -1000)] {
        let mut capture = fixture.plan.payload.capture.clone();
        capture.tracks[1].gain_centidb = track_gain;
        capture.tracks[1].clips[0].gain_centidb = clip_gain;
        if clip_gain != 0 {
            capture.tracks[2].gain_centidb = 1200;
            capture.tracks[2].clips[0].gain_centidb = -1200;
        }
        let graph = compile_mixed_graph(&capture).unwrap();
        let tools = engine
            .qualify_mixed_compiler(graph.requires_volume(), &capture, token.clone())
            .await
            .unwrap();
        let plan = MediaPlanV2::compile(
            fixture.request,
            capture,
            fixture.plan.payload.sources.clone(),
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
        assert_eq!(plan.payload.graph.audio[0].gain_centidb, -2000);
        assert_eq!(plan.payload.graph.audio[1].gain_centidb, 0);
        let audible = engine
            .verify_mixed_candidate(&plan, fixture.assets, fixture.staged, limits())
            .await
            .unwrap();
        let proof = audible.proof();
        assert_eq!((proof.video_frames, proof.audio_samples), (8, 96000));
        assert_eq!(proof.video_sha256, video_sha256);
        assert_eq!(proof.pcm_sha256, pcm_sha256);
    }
    expected
}
