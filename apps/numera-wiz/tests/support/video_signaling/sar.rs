use super::{
    Cli, DECODED_BYTES, accepted, component, decoded, fixture, packets, read_coded,
    stream_without_generated_duration, succeeded,
};
use nw_domain::{commands::Request, video_signaling::COMMAND};
use serde_json::{Value, json};
use std::path::Path;

async fn generate(bin: &Path, output: &Path, headers: bool) {
    let x264 = format!(
        "colorprim=bt709:transfer=bt709:colormatrix=bt709:repeat-headers={}",
        u8::from(headers)
    );
    component(
        bin,
        "ffmpeg",
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=499:sample_rate=48000:duration=1,asetnsamples=n=480:pad=0",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:rate=5:duration=1,setsar=3/2",
            "-f",
            "lavfi",
            "-i",
            "smptebars=size=64x48:rate=5:duration=1,setsar=1/1",
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-map",
            "2:v",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_range",
            "tv",
            "-x264-params",
            &x264,
            "-c:a",
            "pcm_s16le",
            "-metadata:s:v:0",
            "language=fas",
            "-metadata:s:v:1",
            "language=eng",
            "-metadata",
            "title=Sample aspect ratio fixture",
            output.to_str().unwrap(),
        ],
        4096,
    )
    .await;
}

async fn container_ratio(bin: &Path, source: &Path) -> Value {
    let output = component(
        bin,
        "ffprobe",
        &[
            "-v",
            "error",
            "-nofind_stream_info",
            "-select_streams",
            "1",
            "-i",
            source.to_str().unwrap(),
            "-show_entries",
            "stream=index,sample_aspect_ratio",
            "-of",
            "json",
        ],
        4096,
    )
    .await;
    let result: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(result["streams"].as_array().unwrap().len(), 1);
    assert_eq!(result["streams"][0]["index"], 1);
    result["streams"][0]["sample_aspect_ratio"].clone()
}

fn ratio(num: &str, den: &str) -> Value {
    json!({"num":num,"den":den})
}

fn input(asset: &Value, stream: u32, output: &Path, num: &str, den: &str) -> Value {
    json!({"asset_id":asset["id"],"output":output,"patch":{"mode":"signal_sample_aspect_ratio","stream_index":stream,"sample_aspect_ratio":ratio(num, den)}})
}

pub(super) async fn journey(directory: &Path, bin: &Path, cli: &Cli, scope: &str) {
    let original = directory.join("original-sar.mkv");
    let raw = directory.join("aspect.h264");
    generate(bin, &original, false).await;
    let original_packets = packets(bin, &original).await;
    let original_pixels = decoded(bin, &original).await;
    let original_probe = fixture::probe(bin, &original).await;
    let entries = "stream=codec_name,sample_aspect_ratio,color_range,color_space,color_transfer,color_primaries";
    let original_coded = read_coded(bin, &original, &raw, entries).await;
    assert_eq!(container_ratio(bin, &original).await, "3:2");
    assert_eq!(original_coded["sample_aspect_ratio"], "3:2");
    let mut previous = original;
    let mut before = ratio("3", "2");
    let mut evidence = Vec::new();
    for (n, d, argument, observed) in [("4", "3", "8/6", "4:3"), ("1", "1", "1/1", "1:1")] {
        let asset = accepted(
            cli,
            scope,
            &format!("sar-register-{n}"),
            "assets.register",
            json!({"path":previous}),
        )
        .await;
        let output = directory.join(format!("sar-{n}-{d}.mkv"));
        let request = input(&asset, 1, &output, n, d);
        let (response, code) = cli
            .human(&[
                "video-signaling",
                "patch-sar",
                "--asset",
                asset["id"].as_str().unwrap(),
                "--stream",
                "1",
                "--sar",
                argument,
                "--out",
                output.to_str().unwrap(),
            ])
            .await;
        assert_eq!(code, 0, "{response}");
        let review = &response["result"];
        assert_eq!(
            review["video_sample_aspect_ratio"],
            json!({"source_sample_aspect_ratio":before,"patch":request["patch"]})
        );
        assert!(review.get("video_signaling").is_none());
        let canonical = cli.query(COMMAND, request).await;
        assert_eq!(review["hash"], canonical["hash"]);
        assert_eq!(
            review["video_sample_aspect_ratio"],
            canonical["video_sample_aspect_ratio"]
        );
        let job = accepted(
            cli,
            scope,
            &format!("sar-apply-{n}"),
            "jobs.submit",
            json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
        )
        .await;
        succeeded(cli, &job).await;
        let probe = fixture::probe(bin, &output).await;
        for untouched in [0, 2] {
            assert_eq!(
                stream_without_generated_duration(&probe, untouched),
                stream_without_generated_duration(&original_probe, untouched)
            );
        }
        assert_eq!(probe["streams"][1]["tags"]["language"], "fas");
        assert_eq!(
            probe["format"]["tags"]["title"],
            "Sample aspect ratio fixture"
        );
        assert_eq!(container_ratio(bin, &output).await, observed);
        let mut expected = original_coded.clone();
        expected["sample_aspect_ratio"] = json!(observed);
        assert_eq!(read_coded(bin, &output, &raw, entries).await, expected);
        assert_eq!(packets(bin, &output).await, original_packets);
        assert_eq!(decoded(bin, &output).await, original_pixels);
        evidence.push(json!({"sample_aspect_ratio":observed,"job":job["job_id"],"matched_native_decoded_bytes":DECODED_BYTES}));
        previous = output;
        before = ratio(n, d);
    }
    let restored = accepted(
        cli,
        scope,
        "sar-register-final",
        "assets.register",
        json!({"path":previous}),
    )
    .await;
    let refusal = directory.join("sar-refused.mkv");
    for (stream, n, d, code) in [
        (0, "4", "3", "VIDEO_SIGNALING_UNSUPPORTED"),
        (1, "1", "1", "VIDEO_SIGNALING_UNCHANGED"),
        (1, "1001", "1000", "VIDEO_SIGNALING_UNSUPPORTED"),
        (1, "0", "1", "VALIDATION_ERROR"),
    ] {
        let response = cli
            .raw(&Request::query(
                COMMAND,
                input(&restored, stream, &refusal, n, d),
            ))
            .await;
        assert_eq!(response["error"]["code"], code, "{response}");
        assert!(!refusal.exists());
    }
    let in_band = directory.join("sar-in-band.mkv");
    generate(bin, &in_band, true).await;
    let in_band = accepted(
        cli,
        scope,
        "sar-register-in-band",
        "assets.register",
        json!({"path":in_band}),
    )
    .await;
    let review = cli
        .query(COMMAND, input(&in_band, 1, &refusal, "4", "3"))
        .await;
    let job = accepted(
        cli,
        scope,
        "sar-apply-in-band",
        "jobs.submit",
        json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
    )
    .await;
    let outcome = cli.completed(job["job_id"].as_str().unwrap()).await;
    assert_eq!(outcome["state"], "failed", "{outcome}");
    assert_eq!(
        outcome["error"]["code"], "VIDEO_SIGNALING_UNSUPPORTED",
        "{outcome}"
    );
    assert!(!refusal.exists());
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/owner-evidence/avc-sample-aspect-ratio.json");
    std::fs::write(path, serde_json::to_vec_pretty(&json!({"selected_stream":1,"packet_payload_and_clocks_match":true,"independent_matroska_header_and_avc_ratios":true,"in_band_sps_rejected":true,"cases":evidence})).unwrap()).unwrap();
}
