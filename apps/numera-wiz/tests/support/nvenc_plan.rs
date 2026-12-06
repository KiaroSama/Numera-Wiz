//! Hosted checks of reviewed encode plans without GPU execution.
#[path = "nvenc_plan/av1.rs"]
mod av1;

use super::{Cli, accepted};
use nw_domain::{
    avc_export::{ComputePolicy, HevcProfile, NativeNvencProfile, NvencProfile, VideoCodec},
    commands::Request,
    records::{Job, JobState, Plan},
};
use nw_service::Service;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) async fn strict_nvenc_plan(cli: &Cli, scope: &str, directory: &Path) {
    let path = directory.join("nvenc-planner-source.mkv");
    let ffmpeg = cli.components.join("ffmpeg");
    let generate = [
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=256x256:rate=25",
        "-frames:v",
        "6",
        "-vf",
        "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        "-c:v",
        "libx264",
        "-threads",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        path.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let token = CancellationToken::new();
    nw_platform::process::run(
        &ffmpeg,
        &generate,
        Duration::from_secs(30),
        4096,
        token.clone(),
    )
    .await
    .unwrap();
    let observed = super::fixture::probe(&cli.components, &path).await;
    for (field, expected) in [
        ("codec_name", "h264"),
        ("color_range", "tv"),
        ("color_space", "bt709"),
        ("color_primaries", "bt709"),
        ("color_transfer", "bt709"),
    ] {
        assert_eq!(
            observed["streams"][0][field], expected,
            "Original NVENC fixture {field}"
        );
    }
    let original = accepted(
        cli,
        scope,
        "register-nvenc-planner",
        "assets.register",
        json!({"path":path}),
    )
    .await;
    let destination = directory.join("required-device.mkv");
    let request = json!({"asset_id":original["id"],"output":destination,"settings":{
        "video_stream":0,"container":"matroska","preset":"balanced","audio":{"kind":"drop"},
        "picture":{"flip_horizontal":true},
        "compute":{"mode":"gpu_required","device":"GPU-8932f937-d72c-4106-c12f-20bd9faed9f6",
            "stages":["encode"],"profile":"h264_nvenc_cqp18"}
    }});
    let denied = cli
        .raw(&Request::query("media.encode", request.clone()))
        .await;
    assert_eq!(denied["error"]["code"], "GPU_ROUTE_UNAVAILABLE", "{denied}");
    let document = directory.join("required-device.json");
    std::fs::write(&document, serde_json::to_vec(&request).unwrap()).unwrap();
    let (typed_denied, code) = cli
        .human(&["media", "encode", "--file", document.to_str().unwrap()])
        .await;
    assert_ne!(code, 0);
    assert_eq!(typed_denied["error"], denied["error"]);

    let expected_compute = request["settings"]["compute"].clone();
    let settings = serde_json::from_value::<nw_domain::avc_export::EncodeInput>(request)
        .unwrap()
        .settings;
    assert_eq!(
        serde_json::to_value(&settings).unwrap()["compute"],
        expected_compute
    );
    let engine = nw_engine::Engine::new(ffmpeg, cli.components.join("ffprobe"))
        .await
        .unwrap();
    let asset = engine
        .register(path, "owner".into(), token.clone())
        .await
        .unwrap();
    let plan = engine
        .avc_plan_at(
            asset,
            &destination,
            settings,
            "owner",
            nw_platform::epoch_seconds(),
        )
        .unwrap();
    for pair in [
        ["-init_hw_device", "cuda=qualified:0"],
        ["-filter_hw_device", "qualified"],
        ["-hwaccel", "none"],
        ["-c:0", "h264"],
        ["-c:v", "h264_nvenc"],
        ["-pix_fmt", "cuda"],
        ["-rc", "constqp"],
        ["-qp", "18"],
        [
            "-filter:v",
            "hflip,setsar=1/1:max=65535,format=nv12,hwupload",
        ],
        ["-enc_time_base:v", "1/1000"],
    ] {
        assert!(
            plan.argv_template.windows(2).any(|args| args == pair),
            "{pair:?}"
        );
    }
    let mut tampered = plan.clone();
    let encoder = tampered
        .argv_template
        .iter_mut()
        .find(|arg| arg.as_str() == "h264_nvenc")
        .unwrap();
    *encoder = "libx264".into();
    tampered.hash = nw_engine::plan_digest(&tampered).unwrap();
    assert_eq!(
        engine.validate_plan(&tampered).unwrap_err().code,
        "INVALID_PLAN"
    );
    assert_eq!(
        engine.execute(&plan, token.clone()).await.unwrap_err().code,
        "GPU_ROUTE_UNAVAILABLE"
    );
    assert!(!destination.exists());
    cuda_transpose_review(cli, scope, &engine, &plan, directory, token.clone()).await;
    hevc_main_review(&engine, &plan, directory, token.clone()).await;
    av1::review(cli, scope, &engine, &plan, directory, token.clone()).await;
    hevc_main10_review(
        &engine,
        &cli.components.join("ffmpeg"),
        &plan,
        directory,
        token,
    )
    .await;
    reopened_owner_retains_gpu_charge(directory, plan).await;
}

async fn cuda_transpose_review(
    cli: &Cli,
    scope: &str,
    engine: &nw_engine::Engine,
    legacy: &Plan,
    directory: &Path,
    cancel: CancellationToken,
) {
    let source = directory.join("cuda-transpose-source.mkv");
    let output = directory.join("cuda-transpose-output.mkv");
    let fixture = [
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=192x128:rate=24",
        "-frames:v",
        "6",
        "-vf",
        "setsar=1,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        "-c:v",
        "libx264",
        "-profile:v",
        "high",
        "-bf",
        "0",
        "-threads",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        source.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &cli.components.join("ffmpeg"),
        &fixture,
        Duration::from_secs(30),
        4096,
        cancel.clone(),
    )
    .await
    .unwrap();
    let registered = accepted(
        cli,
        scope,
        "register-cuda-transpose-planner",
        "assets.register",
        json!({"path":source}),
    )
    .await;
    let request = json!({"asset_id":registered["id"],"output":output,"settings":{
        "video_stream":0,"container":"matroska","preset":"balanced","audio":{"kind":"drop"},
        "picture":{"rotation":"clockwise"},
        "compute":{"mode":"gpu_required","device":"GPU-8932f937-d72c-4106-c12f-20bd9faed9f6",
            "stages":["filter","encode"],"profile":"h264_nvenc_cqp18_cuda_transpose"}
    }});
    let typed = |value| {
        serde_json::from_value::<nw_domain::avc_export::EncodeInput>(value)
            .unwrap()
            .settings
    };
    let asset = engine
        .register(source, "owner".into(), cancel.clone())
        .await
        .unwrap();
    let now = nw_platform::epoch_seconds();
    let plan = engine
        .avc_plan_at(asset, &output, typed(request.clone()), "owner", now)
        .unwrap();
    engine.validate_plan(&plan).unwrap();
    for pair in [
        ["-filter:v", NativeNvencProfile::CUDA_TRANSPOSE_FILTER],
        ["-map", "0:0"],
        ["-v", "repeat+level+info"],
        ["-reinit_filter:0", "1"],
        ["-drop_changed:0", "0"],
        ["-c:v", "h264_nvenc"],
        ["-enc_time_base:v", "1/1000"],
        ["-qp", "18"],
    ] {
        assert!(
            plan.argv_template.windows(2).any(|args| args == pair),
            "{pair:?}"
        );
    }
    let mut tampered = plan.clone();
    let graph = tampered
        .argv_template
        .iter_mut()
        .find(|arg| arg.as_str() == NativeNvencProfile::CUDA_TRANSPOSE_FILTER)
        .unwrap();
    *graph = "format=nv12,hwupload".into();
    tampered.hash = nw_engine::plan_digest(&tampered).unwrap();
    assert_eq!(
        engine.validate_plan(&tampered).unwrap_err().code,
        "INVALID_PLAN"
    );
    let mut weakened = plan.clone();
    let observe = weakened
        .argv_template
        .iter_mut()
        .find(|arg| *arg == "repeat+level+info")
        .unwrap();
    *observe = "error".into();
    weakened.hash = nw_engine::plan_digest(&weakened).unwrap();
    assert_eq!(
        engine.validate_plan(&weakened).unwrap_err().code,
        "INVALID_PLAN"
    );
    let mut reversed = request.clone();
    reversed["settings"]["compute"]["stages"] = json!(["encode", "filter"]);
    assert_eq!(
        typed(reversed).validate().unwrap_err().code,
        "GPU_PROFILE_UNSUPPORTED"
    );
    assert_eq!(
        engine
            .avc_plan_at(
                legacy.source.clone(),
                &output,
                typed(request.clone()),
                "owner",
                now
            )
            .unwrap_err()
            .code,
        "GPU_PROFILE_UNSUPPORTED"
    );
    let denied = cli
        .raw(&Request::query("media.encode", request.clone()))
        .await;
    assert_eq!(denied["error"]["code"], "GPU_ROUTE_UNAVAILABLE", "{denied}");
    let file = directory.join("cuda-transpose-review.json");
    std::fs::write(&file, serde_json::to_vec(&request).unwrap()).unwrap();
    let (typed_denied, code) = cli
        .human(&["media", "encode", "--file", file.to_str().unwrap()])
        .await;
    assert_ne!(code, 0);
    assert_eq!(typed_denied["error"], denied["error"]);
    assert_eq!(
        engine.execute(&plan, cancel).await.unwrap_err().code,
        "GPU_ROUTE_UNAVAILABLE"
    );
    assert!(!output.exists());
}

async fn hevc_main_review(
    engine: &nw_engine::Engine,
    h264: &Plan,
    directory: &Path,
    cancel: CancellationToken,
) {
    let mut settings = h264.avc_export.clone().unwrap();
    let Some(ComputePolicy::GpuRequired { profile, .. }) = &mut settings.compute else {
        panic!("The frozen H.264 plan must carry a required NVIDIA profile");
    };
    *profile = NvencProfile::HevcMainNvencCqp18;
    assert_eq!(
        settings.validate().unwrap_err().code,
        "GPU_PROFILE_UNSUPPORTED"
    );
    settings.codec = VideoCodec::Hevc;
    let wire = serde_json::to_value(&settings).unwrap();
    assert_eq!(wire["codec"], "hevc");
    assert_eq!(wire["compute"]["profile"], "hevc_main_nvenc_cqp18");
    assert!(
        NvencProfile::HevcMainNvencCqp18.native_profile()
            == Some(NativeNvencProfile::HevcMainCqp18)
    );
    for unmapped in [
        NvencProfile::Av1MainNvencCqp { qindex: 18 },
        NvencProfile::Av1Main10NvencCqp { qindex: 18 },
    ] {
        assert!(unmapped.native_profile().is_none());
    }
    assert_gpu_mp4_refused(&settings);
    let destination = directory.join("required-hevc-main.mkv");
    let plan = engine
        .avc_plan_at(
            h264.source.clone(),
            &destination,
            settings.clone(),
            &h264.creator,
            nw_platform::epoch_seconds(),
        )
        .unwrap();
    for (field, rejected) in [
        ("field_order", json!("unknown")),
        ("sample_aspect_ratio", json!("2:1")),
        ("color_range", json!("pc")),
    ] {
        let mut original = h264.source.clone();
        original.probe.stream_details.get_mut(&0).unwrap()[field] = rejected;
        assert_eq!(
            engine
                .avc_plan_at(
                    original,
                    &destination,
                    settings.clone(),
                    &h264.creator,
                    nw_platform::epoch_seconds(),
                )
                .unwrap_err()
                .code,
            "GPU_PROFILE_UNSUPPORTED"
        );
    }
    let mut expected = h264.argv_template.clone();
    for (flag, original, replacement) in [
        ("-c:v", "h264_nvenc", "hevc_nvenc"),
        ("-profile:v", "high", "main"),
    ] {
        let position = expected
            .windows(2)
            .position(|pair| pair == [flag, original])
            .unwrap();
        expected[position + 1] = replacement.into();
    }
    assert_eq!(plan.argv_template, expected);
    for (flag, original, replacement) in [
        ("-c:v", "hevc_nvenc", "libx265"),
        ("-profile:v", "main", "main10"),
    ] {
        let mut tampered = plan.clone();
        let position = tampered
            .argv_template
            .windows(2)
            .position(|pair| pair == [flag, original])
            .unwrap();
        tampered.argv_template[position + 1] = replacement.into();
        tampered.hash = nw_engine::plan_digest(&tampered).unwrap();
        assert_eq!(
            engine.validate_plan(&tampered).unwrap_err().code,
            "INVALID_PLAN"
        );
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

    // The qualified software component independently checks the HEVC Main verifier.
    settings.compute = Some(ComputePolicy::CpuOnly {});
    settings.crf = Some(18);
    let control = directory.join("hevc-main-cpu-control.mkv");
    let cpu = engine
        .avc_plan_at(
            h264.source.clone(),
            &control,
            settings,
            &h264.creator,
            nw_platform::epoch_seconds(),
        )
        .unwrap();
    let (artifact, verification, _) = engine.execute(&cpu, cancel.clone()).await.unwrap();
    assert!(artifact.is_some());
    assert!(
        verification.contains("Verified 6 original picture presentation times"),
        "{verification}"
    );
    let probe = engine.probe(&control, cancel).await.unwrap();
    let fact = &probe.stream_details[&0];
    assert_eq!(probe.streams[0].codec, "hevc");
    assert_eq!(
        HevcProfile::from_probe(&fact["profile"]),
        Some(HevcProfile::Main)
    );
    for (field, expected) in [
        ("pix_fmt", "yuv420p"),
        ("color_range", "tv"),
        ("color_space", "bt709"),
        ("color_transfer", "bt709"),
        ("color_primaries", "bt709"),
    ] {
        assert_eq!(fact[field], expected, "{field}");
    }
    for main_10 in [json!("Main 10"), json!("2"), json!(2)] {
        assert_eq!(HevcProfile::from_probe(&main_10), Some(HevcProfile::Main10));
    }
}

fn native_ten_bit_samples() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(256 * 256 * 3 * 6);
    for frame in 0..6 {
        for (size, base, x_scale, y_scale, frame_scale, modulus) in [
            (256u16, 64, 3, 2, 17, 877),
            (128, 192, 1, 2, 7, 640),
            (128, 224, 2, 1, 11, 576),
        ] {
            for y in 0..size {
                for x in 0..size {
                    let sample = base + (x * x_scale + y * y_scale + frame * frame_scale) % modulus;
                    bytes.extend_from_slice(&sample.to_le_bytes());
                }
            }
        }
    }
    bytes
}

async fn hevc_main10_review(
    engine: &nw_engine::Engine,
    ffmpeg: &Path,
    h264: &Plan,
    directory: &Path,
    cancel: CancellationToken,
) {
    let authored = directory.join("native-main10.yuv");
    let encoded = directory.join("native-main10.mkv");
    let samples = native_ten_bit_samples();
    std::fs::write(&authored, &samples).unwrap();
    let generate = [
        "-v",
        "error",
        "-xerror",
        "-filter_threads",
        "1",
        "-f",
        "rawvideo",
        "-pixel_format",
        "yuv420p10le",
        "-video_size",
        "256x256",
        "-framerate",
        "25",
        "-i",
        authored.to_str().unwrap(),
        "-an",
        "-frames:v",
        "6",
        "-c:v",
        "libx265",
        "-profile:v",
        "main10",
        "-preset",
        "ultrafast",
        "-threads:v",
        "1",
        "-pix_fmt",
        "yuv420p10le",
        "-vf",
        "setsar=1/1,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-x265-params",
        "lossless=1:pools=none:frame-threads=1:bframes=0:colorprim=bt709:transfer=bt709:colormatrix=bt709:range=limited",
        "-fps_mode:v",
        "passthrough",
        "-enc_time_base:v",
        "1/1000",
        "-f",
        "matroska",
        encoded.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        ffmpeg,
        &generate,
        Duration::from_secs(30),
        4096,
        cancel.clone(),
    )
    .await
    .unwrap();
    assert!(std::fs::metadata(&encoded).unwrap().len() < 1024 * 1024);
    for (filter, exact) in [
        ("null", true),
        ("format=p010le,format=yuv420p10le", true),
        ("format=yuv420p,format=yuv420p10le", false),
    ] {
        let args = [
            "-v",
            "error",
            "-xerror",
            "-filter_threads",
            "1",
            "-hwaccel",
            "none",
            "-c:v",
            "hevc",
            "-i",
            encoded.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-an",
            "-vf",
            filter,
            "-frames:v",
            "6",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "yuv420p10le",
            "-threads",
            "1",
            "-c:v",
            "rawvideo",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(str::to_owned);
        let decoded = nw_platform::process::run(
            ffmpeg,
            &args,
            Duration::from_secs(15),
            samples.len() + 1,
            cancel.clone(),
        )
        .await
        .unwrap()
        .stdout;
        assert_eq!(decoded.len(), samples.len());
        assert_eq!(
            decoded == samples,
            exact,
            "Native precision check for {filter}"
        );
    }

    let asset = engine
        .register(encoded, "owner".into(), cancel.clone())
        .await
        .unwrap();
    let mut settings = h264.avc_export.clone().unwrap();
    settings.codec = VideoCodec::Hevc;
    let Some(ComputePolicy::GpuRequired { profile, .. }) = &mut settings.compute else {
        panic!("The frozen H.264 plan must carry a required NVIDIA profile");
    };
    *profile = NvencProfile::HevcMain10NvencCqp18;
    assert!(
        NvencProfile::HevcMain10NvencCqp18.native_profile()
            == Some(NativeNvencProfile::HevcMain10Cqp18)
    );
    assert_eq!(
        serde_json::to_value(&settings).unwrap()["compute"]["profile"],
        "hevc_main10_nvenc_cqp18"
    );
    assert_gpu_mp4_refused(&settings);
    let destination = directory.join("required-hevc-main10.mkv");
    let review = |asset| {
        engine.avc_plan_at(
            asset,
            &destination,
            settings.clone(),
            &h264.creator,
            nw_platform::epoch_seconds(),
        )
    };
    assert_eq!(
        review(h264.source.clone()).unwrap_err().code,
        "AVC_EXPORT_UNQUALIFIED"
    );
    for (field, value, code) in [
        ("profile", "Main", "GPU_PROFILE_UNSUPPORTED"),
        ("pix_fmt", "yuv420p", "AVC_EXPORT_UNQUALIFIED"),
        ("sample_aspect_ratio", "2:1", "GPU_PROFILE_UNSUPPORTED"),
    ] {
        let mut changed = asset.clone();
        changed.probe.stream_details.get_mut(&0).unwrap()[field] = json!(value);
        assert_eq!(review(changed).unwrap_err().code, code);
    }
    let plan = review(asset).unwrap();
    for pair in [
        ["-c:0", "hevc"],
        ["-c:v", "hevc_nvenc"],
        ["-profile:v", "main10"],
        ["-pix_fmt", "cuda"],
        ["-enc_time_base:v", "1/1000"],
        [
            "-filter:v",
            "hflip,setsar=1/1:max=65535,format=p010le,hwupload",
        ],
    ] {
        assert!(
            plan.argv_template.windows(2).any(|args| args == pair),
            "{pair:?}"
        );
    }
    for (flag, before, after) in [
        ("-profile:v", "main10", "main"),
        ("-filter:v", "format=p010le", "format=nv12"),
    ] {
        let mut tampered = plan.clone();
        let position = tampered
            .argv_template
            .windows(2)
            .position(|pair| pair[0] == flag && pair[1].contains(before))
            .unwrap();
        let argument = &mut tampered.argv_template[position + 1];
        *argument = argument.replace(before, after);
        tampered.hash = nw_engine::plan_digest(&tampered).unwrap();
        assert_eq!(
            engine.validate_plan(&tampered).unwrap_err().code,
            "INVALID_PLAN"
        );
    }
    assert_eq!(
        engine.execute(&plan, cancel).await.unwrap_err().code,
        "GPU_ROUTE_UNAVAILABLE"
    );
    assert!(!destination.exists());
}

fn assert_gpu_mp4_refused(settings: &nw_domain::avc_export::Encode) {
    let mut mp4 = settings.clone();
    mp4.container = nw_domain::avc_export::Container::Mp4;
    assert_eq!(mp4.validate().unwrap_err().code, "GPU_PROFILE_UNSUPPORTED");
}

async fn reopened_owner_retains_gpu_charge(directory: &Path, mut plan: Plan) {
    let root = directory.join("retained-gpu-state");
    let first = Service::open(root.clone(), None).await.unwrap();
    let creator = first.owner().principal;
    plan.creator.clone_from(&creator);
    plan.creation_audit
        .as_mut()
        .unwrap()
        .principal
        .clone_from(&creator);
    plan.required_rights.as_mut().unwrap().data_root = first.store.root_id().to_owned();
    plan.hash = nw_engine::plan_digest(&plan).unwrap();
    let job = Job {
        native_nvidia_closure: None,
        remux_progress: None,
        progress: None,
        file_times: None,
        id: uuid::Uuid::new_v4().to_string(),
        creator,
        plan,
        state: JobState::Running,
        prepared_argv: None,
        prepared_stages: Vec::new(),
        owned_staging: None,
        artifact: None,
        verification: None,
        error: None,
    };
    first
        .store
        .put(&format!("plan/{}", job.plan.id), &job.plan)
        .unwrap();
    first.store.put(&format!("job/{}", job.id), &job).unwrap();
    drop(first);

    let recovered = Service::open(root, None).await.unwrap();
    let owner = recovered.owner();
    let scope = recovered
        .store
        .issue_scope(&owner.principal, nw_platform::epoch_seconds())
        .unwrap();
    let mut request = Request::query(
        "jobs.submit",
        json!({"plan_id":job.plan.id,"plan_hash":job.plan.hash}),
    );
    request.replay_scope = Some(scope);
    request.idempotency_key = Some("while-gpu-reserved".into());
    let rejected = recovered.dispatch(owner, request).await;
    assert_eq!(rejected.error.unwrap().code, "RESOURCE_LIMIT");
    let retained = recovered.store.inspect_job(&job.id).unwrap();
    assert_eq!(retained.state, JobState::Running);
    assert!(retained.artifact.is_none());
}

pub(super) async fn legacy_cpu_plan(cli: &Cli, input: &Value, plan: &Value) {
    assert!(plan["avc_export"].get("compute").is_none());
    for mode in ["auto", "cpu_only"] {
        let mut explicit = input.clone();
        explicit["settings"]["compute"] = json!({"mode":mode});
        let explicit = cli.query("media.encode", explicit).await;
        assert_eq!(explicit["avc_export"]["compute"]["mode"], mode);
        assert_eq!(explicit["argv_template"], plan["argv_template"]);
        assert_ne!(explicit["hash"], plan["hash"]);
    }
}
