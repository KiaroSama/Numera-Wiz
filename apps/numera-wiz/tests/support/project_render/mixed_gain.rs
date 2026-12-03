//! Verify recorded clip and track gain through a reviewed ordinary CLI export.
use super::super::{Cli, Value, edit, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

const SAMPLE_RATE: usize = 48_000;
const STEREO_FRAME_BYTES: usize = 4;

async fn accepted(cli: &Cli, args: &[&str]) -> Value {
    let (response, status) = cli.human(args).await;
    assert_eq!(status, 0, "{} {}: {response}", args[0], args[1]);
    assert_eq!(response["ok"], true, "{response}");
    response
}

async fn pcm_tool(tool: &Path, args: &[&str], bound: usize) -> Vec<u8> {
    nw_platform::process::run(
        tool,
        &args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
        Duration::from_secs(20),
        bound,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

fn t(num: u32, den: u32) -> Value {
    json!({"num":num.to_string(),"den":den.to_string()})
}

async fn gain_fixture(cli: &Cli, scope: &str, fixture: &Path) -> (String, String, String) {
    let source = cli
        .mutation(
            scope,
            "mixed-gain-input",
            "assets.register",
            json!({"path":fixture}),
        )
        .await;
    assert_eq!(source["ok"], true, "{source}");
    let asset = source["result"]["id"].as_str().unwrap();
    let project = accepted(
        cli,
        &[
            "projects",
            "create",
            "--name",
            "Recorded gain and unity reference",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "mixed-gain-project",
        ],
    )
    .await;
    let project = project["result"]["project_id"].as_str().unwrap();
    let created = accepted(
        cli,
        &[
            "sequences",
            "create",
            "--project",
            project,
            "--expected-revision",
            "0",
            "--name",
            "Linked audio review",
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4",
            "--audio-layout",
            "stereo",
            "--video-track",
            "Picture",
            "--audio-track",
            "Attenuated",
            "--audio-track",
            "Unity reference",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "mixed-gain-sequence",
        ],
    )
    .await;
    let sequence = created["result"]["created"]["sequence_id"]
        .as_str()
        .unwrap();
    let tracks = created["result"]["created"]["tracks"].as_array().unwrap();
    let picture_track = tracks[0]["id"].as_str().unwrap();
    let gain_track = tracks[1]["id"].as_str().unwrap();
    let unity_track = tracks[2]["id"].as_str().unwrap();
    let source_range = json!({"start":t(1, 4),"end":t(3, 4)});
    let patch = |track, stream| {
        json!({"track_id":track,"stream_index":stream,"source_range":source_range,"offset":t(0, 1)})
            .to_string()
    };
    let picture_patch = patch(picture_track, 0);
    let audio_patch = patch(gain_track, 1);
    let placed = accepted(
        cli,
        &[
            "clips",
            "place-patched",
            "--project",
            project,
            "--expected-revision",
            "1",
            "--sequence",
            sequence,
            "--asset",
            asset,
            "--sequence-start",
            "0",
            "--collision",
            "reject",
            "--patch",
            &picture_patch,
            "--patch",
            &audio_patch,
            "--replay-scope",
            scope,
            "--idempotency-key",
            "mixed-gain-linked",
        ],
    )
    .await;
    let linked = &placed["result"]["created"];
    assert!(linked["link_group_id"].is_string());
    let picture_clip = linked["clip_ids"][0].as_str().unwrap();
    let gained_clip = linked["clip_ids"][1].as_str().unwrap();
    edit(
        cli,
        scope,
        project,
        "2",
        "mixed-gain-unity",
        "clips.place",
        json!({
            "sequence_id":sequence, "track_id":unity_track,
            "source":{"kind":"registered","asset_id":asset,"stream_index":1},
            "source_range":source_range, "sequence_start":t(1, 2), "collision":"reject"
        }),
    )
    .await;
    let clip_gain = accepted(
        cli,
        &[
            "clips",
            "gain",
            "--project",
            project,
            "--expected-revision",
            "3",
            "--clip",
            gained_clip,
            "--mode",
            "set",
            "--centidb",
            "-1700",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "mixed-gain-set-clip",
        ],
    )
    .await;
    assert_eq!(clip_gain["result"]["changed_ids"], json!([gained_clip]));
    let track_gain = accepted(
        cli,
        &[
            "tracks",
            "set-gain",
            gain_track,
            "--project",
            project,
            "--expected-revision",
            "4",
            "--centidb",
            "-300",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "mixed-gain-set-track",
        ],
    )
    .await;
    assert_eq!(track_gain["result"]["changed_ids"], json!([gain_track]));
    assert_eq!(track_gain["result"]["revision"], "5");
    (project.into(), sequence.into(), picture_clip.into())
}

async fn save_mixed(cli: &Cli, scope: &str, project: &str, sequence: &str, output: &Path) {
    let reviewed = accepted(
        cli,
        &[
            "timeline",
            "render",
            "--mixed",
            "--project",
            project,
            "--revision",
            "5",
            "--sequence",
            sequence,
            "--start",
            "0",
            "--end",
            "1",
        ],
    )
    .await;
    let plan: nw_domain::media::MediaPlanV2 =
        serde_json::from_value(reviewed["result"].clone()).unwrap();
    plan.validate_hash().unwrap();
    let plan_file = output.with_extension("json");
    std::fs::write(&plan_file, serde_json::to_vec(&plan).unwrap()).unwrap();
    let submitted = accepted(
        cli,
        &[
            "jobs",
            "submit-media",
            "--plan-file",
            plan_file.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            "mixed-gain-reviewed-job",
        ],
    )
    .await;
    assert!(submitted["receipt_id"].is_string());
    let job_id = submitted["result"]["job_id"].as_str().unwrap();
    let waited = accepted(cli, &["jobs", "wait", job_id, "--timeout-seconds", "30"]).await;
    let job = &waited["result"];
    assert_eq!(job["id"], job_id);
    assert_eq!(job["state"], "succeeded", "{job}");
    assert_eq!(job["payload_kind"], "media_job_v2");
    let artifact = format!("media-{job_id}-output");
    let manifest = cli
        .query("artifacts.manifest", json!({"artifact_id":artifact}))
        .await;
    let expected_sha = manifest["sha256"].as_str().unwrap();
    accepted(
        cli,
        &[
            "artifacts",
            "save",
            "--artifact-id",
            &artifact,
            "--expected-sha256",
            expected_sha,
            "--out",
            output.to_str().unwrap(),
        ],
    )
    .await;
    let identity = nw_platform::files::identity(output, &CancellationToken::new()).unwrap();
    assert_eq!(identity.sha256, expected_sha);
    assert_eq!(manifest["encoded_byte_count"], identity.bytes);
}

fn write_constant_stereo(path: &Path) {
    let data_bytes = u32::try_from(SAMPLE_RATE * STEREO_FRAME_BYTES).unwrap();
    let rate = u32::try_from(SAMPLE_RATE).unwrap();
    let mut wave = Vec::with_capacity(44 + data_bytes as usize);
    wave.extend_from_slice(b"RIFF");
    wave.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wave.extend_from_slice(b"WAVEfmt ");
    wave.extend_from_slice(&16u32.to_le_bytes());
    wave.extend_from_slice(&1u16.to_le_bytes());
    wave.extend_from_slice(&2u16.to_le_bytes());
    wave.extend_from_slice(&rate.to_le_bytes());
    wave.extend_from_slice(&(4 * rate).to_le_bytes());
    wave.extend_from_slice(&4u16.to_le_bytes());
    wave.extend_from_slice(&16u16.to_le_bytes());
    wave.extend_from_slice(b"data");
    wave.extend_from_slice(&data_bytes.to_le_bytes());
    for _ in 0..SAMPLE_RATE {
        wave.extend_from_slice(&8192i16.to_le_bytes());
        wave.extend_from_slice(&(-4096i16).to_le_bytes());
    }
    std::fs::write(path, wave).unwrap();
}

pub(super) async fn verify_mixed_cli_pcm(cli: &Cli, scope: &str) {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("linked-gain-original.mkv");
    let output = directory.path().join("linked-gain-mixed.mkv");
    let input_wave = directory.path().join("constant-stereo.wav");
    write_constant_stereo(&input_wave);
    let ffmpeg = cli.components.join("ffmpeg");
    pcm_tool(
        &ffmpeg,
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=blue:size=64x48:rate=4:duration=1",
            "-i",
            input_wave.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-threads:v",
            "1",
            "-c:v",
            "ffv1",
            "-c:a",
            "pcm_s16le",
            source.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let source_identity = nw_platform::files::identity(&source, &CancellationToken::new()).unwrap();
    let (project, sequence, picture_clip) = gain_fixture(cli, scope, &source).await;
    save_mixed(cli, scope, &project, &sequence, &output).await;

    let pcm = pcm_tool(
        &ffmpeg,
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-i",
            output.to_str().unwrap(),
            "-map",
            "0:a:0",
            "-c:a",
            "pcm_s16le",
            "-f",
            "s16le",
            "pipe:1",
        ],
        SAMPLE_RATE * STEREO_FRAME_BYTES,
    )
    .await;
    assert_eq!(pcm.len(), SAMPLE_RATE * STEREO_FRAME_BYTES);
    let (frames, remainder) = pcm.as_chunks::<STEREO_FRAME_BYTES>();
    assert!(remainder.is_empty());
    let (attenuated, unity) = frames.split_at(SAMPLE_RATE / 2);
    // The independent source PCM has constant channels of 8192 and -4096.
    // -17 dB clip gain and -3 dB track gain yield 0.1 amplitude.
    for (samples, expected) in [(attenuated, [819, -410]), (unity, [8192, -4096])] {
        for (index, sample) in samples.iter().enumerate() {
            let pair = [
                i16::from_le_bytes([sample[0], sample[1]]),
                i16::from_le_bytes([sample[2], sample[3]]),
            ];
            assert_eq!(
                pair, expected,
                "Stereo frame {index} in {expected:?} interval"
            );
        }
    }
    let original = nw_platform::files::identity(&source, &CancellationToken::new()).unwrap();
    assert_eq!(original.sha256, source_identity.sha256);
    let picture = accepted(
        cli,
        &[
            "timeline",
            "preview-frame",
            "--project",
            &project,
            "--revision",
            "5",
            "--sequence",
            &sequence,
            "--at",
            "1/4",
        ],
    )
    .await;
    assert_eq!(picture["result"]["origin"]["kind"], "registered");
    assert_eq!(picture["result"]["origin"]["clip_id"], picture_clip);
}
