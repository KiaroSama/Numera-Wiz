//! Hosted AV1 Main review controls using authored planar sample fixtures.
use super::{Cli, Plan, accepted, native_ten_bit_samples};
use nw_domain::{
    avc_export::{EncodeInput, NativeNvencProfile, VideoCodec},
    commands::Request,
    preview::nvdec::Profile as NvdecProfile,
    records::Asset,
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

async fn av1_main_source(
    cli: &Cli,
    directory: &Path,
    depth: u8,
    cancel: CancellationToken,
) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};

    let planar = if depth == 8 { "yuv420p" } else { "yuv420p10le" };
    let samples = if depth == 8 {
        let mut samples = Vec::with_capacity(256 * 256 * 9);
        for frame in 0..6 {
            for (size, base, x_scale, y_scale, frame_scale, modulus) in [
                (256u16, 16, 3, 2, 17, 220),
                (128, 48, 1, 2, 7, 160),
                (128, 56, 2, 1, 11, 144),
            ] {
                for y in 0..size {
                    for x in 0..size {
                        let sample =
                            base + (x * x_scale + y * y_scale + frame * frame_scale) % modulus;
                        samples.push(u8::try_from(sample).unwrap());
                    }
                }
            }
        }
        samples
    } else {
        native_ten_bit_samples()
    };
    let raw = directory.join(format!("native-av1-{depth}.yuv"));
    let encoded = directory.join(format!("native-av1-{depth}.mkv"));
    let digest = if depth == 8 {
        "e4b0f9e343388fad7a99b25f6ff59d34342c58da1f8e0f09a7d339b93a0b6198"
    } else {
        "2a542c8486132e77b0f233ecf20ca8b034ec69d73cdcb9bce322e3347a1ca24d"
    };
    assert_eq!(hex::encode(Sha256::digest(&samples)), digest);
    std::fs::write(&raw, samples).unwrap();
    let encode = [
        "-v",
        "error",
        "-xerror",
        "-filter_threads",
        "1",
        "-f",
        "rawvideo",
        "-pixel_format",
        planar,
        "-video_size",
        "256x256",
        "-framerate",
        "24",
        "-i",
        raw.to_str().unwrap(),
        "-an",
        "-frames:v",
        "6",
        "-c:v",
        "libsvtav1",
        "-preset",
        "12",
        "-threads",
        "2",
        "-pix_fmt",
        planar,
        "-vf",
        "setsar=1/1,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        "-svtav1-params",
        "lp=1",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-fps_mode:v",
        "passthrough",
        "-f",
        "matroska",
        encoded.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &cli.components.join("ffmpeg"),
        &encode,
        Duration::from_secs(30),
        4096,
        cancel.clone(),
    )
    .await
    .unwrap();
    assert!(std::fs::metadata(&encoded).unwrap().len() < 1024 * 1024);
    let probe = [
        "-v", "error", "-c:v", "libdav1d", "-select_streams", "v:0",
        "-show_streams", "-show_frames", "-show_entries",
        "stream=profile,mime_codec_string,pix_fmt,field_order,time_base:frame=pts,pix_fmt,interlaced_frame",
        "-of", "json", encoded.to_str().unwrap(),
    ].map(str::to_owned);
    let result = nw_platform::process::run(
        &cli.components.join("ffprobe"),
        &probe,
        Duration::from_secs(15),
        32768,
        cancel,
    )
    .await
    .unwrap();
    let probe: Value = serde_json::from_slice(&result.stdout).unwrap();
    let stream = &probe["streams"][0];
    let profile = if depth == 8 {
        NvdecProfile::Av1MainMatroska
    } else {
        NvdecProfile::Av1Main10Matroska
    };
    assert!(profile.accepts_probe_details(stream), "{stream}");
    assert_eq!(stream["field_order"], "progressive");
    assert_eq!(stream["time_base"], "1/1000");
    let frames = probe["frames"].as_array().unwrap();
    let pts: Vec<i64> = frames
        .iter()
        .map(|frame| {
            assert_eq!(frame["pix_fmt"], planar);
            assert_eq!(frame["interlaced_frame"], 0);
            frame["pts"].as_i64().unwrap()
        })
        .collect();
    assert_eq!(pts, [0, 42, 83, 125, 167, 208]);
    encoded
}

pub(super) async fn review(
    cli: &Cli,
    scope: &str,
    engine: &nw_engine::Engine,
    h264: &Plan,
    directory: &Path,
    cancel: CancellationToken,
) {
    let original = av1_main_source(cli, directory, 8, cancel.clone()).await;
    let deeper_source = av1_main_source(cli, directory, 10, cancel.clone()).await;
    let asset = engine
        .register(original.clone(), "owner".into(), cancel.clone())
        .await
        .unwrap();
    let deeper = engine
        .register(deeper_source.clone(), "owner".into(), cancel.clone())
        .await
        .unwrap();
    for case in [
        ReviewCase {
            source: &original,
            asset: &asset,
            wrong_depth: &deeper,
            tag: "av1_main_nvenc_cqp",
            upload: "nv12",
        },
        ReviewCase {
            source: &deeper_source,
            asset: &deeper,
            wrong_depth: &asset,
            tag: "av1_main10_nvenc_cqp",
            upload: "p010le",
        },
    ] {
        review_case(cli, scope, engine, h264, directory, cancel.clone(), case).await;
    }
}

struct ReviewCase<'a> {
    source: &'a Path,
    asset: &'a Asset,
    wrong_depth: &'a Asset,
    tag: &'static str,
    upload: &'static str,
}

async fn review_case(
    cli: &Cli,
    scope: &str,
    engine: &nw_engine::Engine,
    h264: &Plan,
    directory: &Path,
    cancel: CancellationToken,
    case: ReviewCase<'_>,
) {
    let registered = accepted(
        cli,
        scope,
        &format!("register-{}", case.tag),
        "assets.register",
        json!({"path":case.source}),
    )
    .await;
    let destination = directory.join(format!("required-{}.mkv", case.tag));
    let mut settings = serde_json::to_value(h264.avc_export.as_ref().unwrap()).unwrap();
    let field = "/compute/profile";
    assert_eq!(settings.pointer(field).unwrap(), "h264_nvenc_cqp18");
    settings["codec"] = json!("av1");
    let wire = |qindex| json!({(case.tag):{"qindex":qindex}});
    let schema = serde_json::to_value(schemars::schema_for!(EncodeInput)).unwrap();
    let choices = schema["$defs"]["NvencProfile"]["oneOf"].as_array().unwrap();
    let properties = choices
        .iter()
        .find_map(|choice| choice["properties"].get(case.tag))
        .unwrap();
    assert_eq!(properties["required"], json!(["qindex"]));
    assert_eq!(properties["additionalProperties"], false);
    assert_eq!(properties["properties"]["qindex"]["type"], "integer");
    assert_eq!(
        properties["properties"]["qindex"]["minimum"].as_f64(),
        Some(0.0)
    );
    assert_eq!(
        properties["properties"]["qindex"]["maximum"].as_f64(),
        Some(255.0)
    );
    for invalid in [
        json!(case.tag),
        json!({(case.tag):{}}),
        wire(json!(null)),
        wire(json!(-1)),
        wire(json!(256)),
        wire(json!(0.5)),
        json!({(case.tag):{"qindex":0,"cq":0}}),
    ] {
        *settings.pointer_mut(field).unwrap() = invalid;
        assert!(serde_json::from_value::<nw_domain::avc_export::Encode>(settings.clone()).is_err());
    }
    let document = directory.join(format!("required-{}.json", case.tag));
    let mut first_plan_arguments = None;
    for qindex in [0u8, 255] {
        *settings.pointer_mut(field).unwrap() = wire(json!(qindex));
        let request = json!({"asset_id":registered["id"],"output":destination,"settings":settings});
        let denied = cli
            .raw(&Request::query("media.encode", request.clone()))
            .await;
        assert_eq!(denied["error"]["code"], "GPU_ROUTE_UNAVAILABLE", "{denied}");
        std::fs::write(&document, serde_json::to_vec(&request).unwrap()).unwrap();
        let (typed_denied, code) = cli
            .human(&["media", "encode", "--file", document.to_str().unwrap()])
            .await;
        assert_ne!(code, 0);
        assert_eq!(typed_denied["error"], denied["error"]);
        let typed = serde_json::from_value::<EncodeInput>(request).unwrap();
        assert_eq!(serde_json::to_value(&typed.settings).unwrap(), settings);
        let native = typed
            .settings
            .nvenc_profile()
            .unwrap()
            .native_profile()
            .unwrap();
        let expected_native = if case.upload == "nv12" {
            NativeNvencProfile::Av1MainCqp { qindex }
        } else {
            NativeNvencProfile::Av1Main10Cqp { qindex }
        };
        assert!(native == expected_native);
        let suffix = format!("-qindex-{qindex}");
        assert!(native.invocation_id().ends_with(suffix.as_str()));
        let mut conflicting = typed.settings.clone();
        conflicting.codec = VideoCodec::H264;
        assert_eq!(
            conflicting.validate().unwrap_err().code,
            "GPU_PROFILE_UNSUPPORTED"
        );
        conflicting.codec = VideoCodec::Av1;
        conflicting.crf = Some(18);
        assert_eq!(
            conflicting.validate().unwrap_err().code,
            "GPU_PROFILE_UNSUPPORTED"
        );
        let review = |asset| {
            engine.avc_plan_at(
                asset,
                &destination,
                typed.settings.clone(),
                &h264.creator,
                nw_platform::epoch_seconds(),
            )
        };
        assert_eq!(
            review(case.wrong_depth.clone()).unwrap_err().code,
            "AVC_EXPORT_UNQUALIFIED"
        );
        let mut wrong_sequence_depth = case.asset.clone();
        wrong_sequence_depth
            .probe
            .stream_details
            .get_mut(&0)
            .unwrap()["mime_codec_string"] =
            case.wrong_depth.probe.stream_details[&0]["mime_codec_string"].clone();
        assert_eq!(
            review(wrong_sequence_depth).unwrap_err().code,
            "GPU_PROFILE_UNSUPPORTED"
        );
        let mut wrong_sar = case.asset.clone();
        wrong_sar.probe.stream_details.get_mut(&0).unwrap()["sample_aspect_ratio"] = json!("2:1");
        assert_eq!(
            review(wrong_sar).unwrap_err().code,
            "GPU_PROFILE_UNSUPPORTED"
        );
        let plan = review(case.asset.clone()).unwrap();
        let qindex = qindex.to_string();
        let filter = format!("hflip,setsar=1/1:max=65535,format={},hwupload", case.upload);
        for pair in [
            ["-c:0", "libdav1d"],
            ["-c:v", "av1_nvenc"],
            ["-b:v", "0"],
            ["-rc", "constqp"],
            ["-init_qpI", &qindex],
            ["-init_qpP", &qindex],
            ["-init_qpB", &qindex],
            ["-highbitdepth", "0"],
            ["-enc_time_base:v", "1/1000"],
            ["-filter:v", &filter],
        ] {
            assert!(
                plan.argv_template.windows(2).any(|args| args == pair),
                "{pair:?}"
            );
        }
        assert!(
            plan.argv_template
                .iter()
                .all(|arg| !matches!(arg.as_str(), "-profile:v" | "-qp" | "-cq"))
        );
        let mut tampered = plan.clone();
        let index = tampered
            .argv_template
            .iter()
            .position(|arg| arg == "-init_qpI")
            .unwrap();
        tampered.argv_template[index + 1] = "1".into();
        tampered.hash = nw_engine::plan_digest(&tampered).unwrap();
        assert_eq!(
            engine.validate_plan(&tampered).unwrap_err().code,
            "INVALID_PLAN"
        );
        if let Some(first) = &first_plan_arguments {
            assert_ne!(first, &plan.argv_template);
        } else {
            first_plan_arguments = Some(plan.argv_template.clone());
        }
        assert_eq!(
            engine
                .execute(&plan, cancel.clone())
                .await
                .unwrap_err()
                .code,
            "GPU_ROUTE_UNAVAILABLE"
        );
        assert!(!destination.exists());
    }
}
