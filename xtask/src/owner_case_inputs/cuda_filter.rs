//! Protected preparation of the fixed clockwise CUDA product case.
use super::{
    COMPACT_PRODUCT_SUMMARY, PreparedEncode, product_case, sha256, validate_encode_profile,
};
use crate::preflight_contract::{MAX_FRAME_MSE, MAX_SAMPLE_ERROR};
use anyhow::{Context, Result, ensure};
use nw_domain::avc_export::{NativeNvencProfile, NvencProfile};
use serde_json::{Value, json};

pub(crate) const CORPUS_FIELD: &str = "packaged_cuda_transpose_preparation";
pub(crate) const FIXTURE: &str = "cuda-transpose-192x128.mkv";
pub(crate) const CASE: &str = "application_gpu_filter_render";
pub(crate) const SCOPE: &str = "candidate_fixed_cuda_transpose_cpu_input_observation";
pub(crate) const AUTHORED_SHA256: &str =
    "0369d74b7b494568bf7e971a46ce5972015d29e0144449998edeea012549f2e6";
pub(crate) const TICKS: [i64; 6] = [0, 42, 83, 125, 167, 208];
pub(crate) const FRAME_BYTES: usize = 192 * 128 * 3 / 2;
pub(crate) const DECODED_BYTES: usize = FRAME_BYTES * TICKS.len();
pub(crate) const MAX_FILE: u64 = 1024 * 1024;
pub(crate) const CPU_FILTER: &str = "transpose=clock,setsar=1/1:max=65535";
const PLANES: [(usize, usize); 3] = [(192, 128), (96, 64), (96, 64)];
const GPU_PROFILE: &str = "h264_nvenc_cqp18_cuda_transpose";
pub(crate) const ADA_COMPILER_FLAG: &str = "--nvccflags=--cuda-gpu-arch=sm_89";
pub(crate) const COMPILED_FLAGS: [&str; 6] = [
    "--enable-gpl",
    "--enable-version3",
    "--enable-cuda-llvm",
    "--enable-filter=transpose_cuda",
    "--nvcc=/ucrt64/bin/clang.exe",
    ADA_COMPILER_FLAG,
];

pub(crate) fn normalize_build_flag(line: &str) -> &str {
    match line.trim() {
        // FFmpeg's configure quotes option values containing an equals sign.
        "--nvccflags='--cuda-gpu-arch=sm_89'" => ADA_COMPILER_FLAG,
        flag => flag,
    }
}
pub(crate) const COMPILED_FILTERS: [&str; 2] = ["hwupload_cuda", "transpose_cuda"];

pub(crate) fn source_pixels() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(DECODED_BYTES);
    for frame in 0..TICKS.len() {
        for (plane, (width, height)) in PLANES.into_iter().enumerate() {
            for y in 0..height {
                for x in 0..width {
                    let accent = if x > width / 2 && y < height / 3 {
                        48
                    } else {
                        0
                    };
                    bytes.push(
                        (32 + ((19 * (x / 24) + 29 * (y / 16) + 7 * frame + 53 * plane + accent)
                            % 168)) as u8,
                    );
                }
            }
        }
    }
    bytes
}

fn rotate(source: &[u8], clockwise: bool) -> Vec<u8> {
    let mut output = Vec::with_capacity(DECODED_BYTES);
    for frame in source.as_chunks::<FRAME_BYTES>().0 {
        let mut offset = 0;
        for (width, height) in PLANES {
            let plane = &frame[offset..offset + width * height];
            for y in 0..width {
                for x in 0..height {
                    let input = if clockwise {
                        (height - 1 - x) * width + y
                    } else {
                        x * width + width - 1 - y
                    };
                    output.push(plane[input]);
                }
            }
            offset += width * height;
        }
    }
    output
}

fn differences(expected: &[u8], actual: &[u8]) -> (u64, u8) {
    expected
        .iter()
        .zip(actual)
        .fold((0, 0), |(sum, max), (&a, &b)| {
            let error = a.abs_diff(b);
            (sum + u64::from(error).pow(2), max.max(error))
        })
}

pub(crate) fn observe_pixels(source: &[u8], cpu: &[u8]) -> Result<(String, Value)> {
    ensure!(
        source.len() == DECODED_BYTES && cpu.len() == DECODED_BYTES,
        "CUDA fixture control needs the entire six frames"
    );
    let oracle = rotate(source, true);
    let wrong = rotate(source, false);
    let mut observed = Vec::new();
    for (index, frame) in oracle.as_chunks::<FRAME_BYTES>().0.iter().enumerate() {
        let range = index * FRAME_BYTES..(index + 1) * FRAME_BYTES;
        let (sum, max) = differences(frame, &cpu[range.clone()]);
        observed.push(json!({
            "frame":index, "samples":FRAME_BYTES, "squared_error":sum, "max_sample_error":max,
            "untransformed_squared_error":differences(frame, &source[range.clone()]).0,
            "counterclockwise_squared_error":differences(frame, &wrong[range]).0,
        }));
    }
    let observed = json!(observed);
    validate_pixels(&observed)?;
    Ok((sha256(&oracle), observed))
}

pub(crate) fn cpu_settings() -> Value {
    json!({
        "video_stream":0, "container":"matroska", "preset":"balanced", "crf":18,
        "audio":{"kind":"drop"}, "picture":{"rotation":"clockwise"}, "compute":{"mode":"cpu_only"},
    })
}

pub(crate) fn layout(width: usize, height: usize) -> Value {
    json!({
        "codec":"h264", "profile":"High", "width":width, "height":height,
        "pix_fmt":"yuv420p", "sar":"1:1", "field_order":"progressive", "rate":"24/1",
        "time_base":"1/1000", "color_range":"tv", "color_space":"bt709",
        "color_transfer":"bt709", "color_primaries":"bt709",
    })
}

fn recipe() -> Value {
    json!({
        "command":{"id":"media.encode","version":1},
        "fixture":FIXTURE, "authored_sha256":AUTHORED_SHA256, "ticks_ms":TICKS,
        "source_layout":layout(192,128), "output_layout":layout(128,192),
        "cpu_control":{"settings":cpu_settings(),"filter":CPU_FILTER},
        "settings":{"video_stream":0,"container":"matroska","preset":"balanced",
            "audio":{"kind":"drop"},"picture":{"rotation":"clockwise"},
            "compute":{"mode":"gpu_required","stages":["filter","encode"],"profile":GPU_PROFILE}},
        "device_selection":"verified_owner_nvidia_device","compute_capability":"8.9",
        "fixed_filter":NativeNvencProfile::CUDA_TRANSPOSE_FILTER,
        "expected_encoder":"h264_nvenc","expected_rate_control":"constqp","expected_qp":18,
        "independent_oracle":{"max_frame_mse":MAX_FRAME_MSE,"max_sample_error":MAX_SAMPLE_ERROR},
        "owner_must_close":true,"automatic_encoder_retry":false,
    })
}

fn fields(record: &Value, expected: &[&str]) -> Result<()> {
    ensure!(
        record
            .as_object()
            .is_some_and(|object| object.len() == expected.len()
                && expected.iter().all(|field| object.contains_key(*field))),
        "Unexpected protected CUDA fixture record fields"
    );
    Ok(())
}

fn digest(record: &Value, key: &str) -> Result<()> {
    let valid = record[key].as_str().is_some_and(|value| {
        value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && value.bytes().any(|b| b != b'0')
    });
    ensure!(valid, "Invalid CUDA fixture digest {key}");
    Ok(())
}

fn validate_pixels(pixels: &Value) -> Result<()> {
    let rows = pixels
        .as_array()
        .filter(|rows| rows.len() == TICKS.len())
        .context("Expected six CUDA CPU control observations")?;
    for (index, row) in rows.iter().enumerate() {
        fields(
            row,
            &[
                "frame",
                "samples",
                "squared_error",
                "max_sample_error",
                "untransformed_squared_error",
                "counterclockwise_squared_error",
            ],
        )?;
        let accepted = FRAME_BYTES as u64 * MAX_FRAME_MSE;
        let maximum = FRAME_BYTES as u64 * 255 * 255;
        let sum = row["squared_error"]
            .as_u64()
            .context("Missing CPU quality error sum")?;
        let max = row["max_sample_error"]
            .as_u64()
            .context("Missing CPU quality sample bound")?;
        ensure!(
            row["frame"] == index
                && row["samples"] == FRAME_BYTES
                && sum <= accepted
                && max <= u64::from(MAX_SAMPLE_ERROR)
                && (max * max..=max * max * FRAME_BYTES as u64).contains(&sum)
                && [
                    "untransformed_squared_error",
                    "counterclockwise_squared_error"
                ]
                .iter()
                .all(|key| row[key]
                    .as_u64()
                    .is_some_and(|value| (accepted + 1..=maximum).contains(&value))),
            "Clockwise CPU comparison or its orientation controls do not match"
        );
    }
    Ok(())
}

pub(crate) fn validate_cpu_argv(argv: &[String]) -> Result<()> {
    let suffix = argv.iter().rev().take(3).map(String::as_str);
    ensure!(
        argv.len() <= 150
            && argv
                .iter()
                .all(|arg| arg.len() <= 512 && !arg.chars().any(char::is_control))
            && suffix.eq(["@owned_staging@", "matroska", "-f"])
            && !argv.iter().any(|arg| {
                arg.contains("nvenc")
                    || arg.contains("hwupload")
                    || arg.contains("transpose_cuda")
                    || matches!(arg.as_str(), "-init_hw_device" | "-filter_hw_device")
            }),
        "CUDA preparation CPU argv crossed its software or staging boundary"
    );
    for pair in [
        ["-i", "fd:"],
        ["-c:v", "libx264"],
        ["-crf", "18"],
        ["-filter:v", CPU_FILTER],
        ["-bf", "0"],
        ["-pix_fmt", "yuv420p"],
        ["-fps_mode:v", "passthrough"],
        ["-enc_time_base:v", "1/1000"],
    ] {
        ensure!(
            argv.windows(2).filter(|actual| *actual == pair).count() == 1
                && argv.iter().filter(|arg| arg.as_str() == pair[0]).count() == 1,
            "CUDA preparation CPU review omitted or repeated fixed option {pair:?}"
        );
    }
    Ok(())
}

pub(crate) fn source_archive(candidate: &Value) -> Result<Value> {
    let assets = candidate["assets"]
        .as_array()
        .context("Missing immutable candidate assets")?;
    let mut sources = assets.iter().filter(|row| {
        row["name"]
            .as_str()
            .is_some_and(|name| name.ends_with("-windows-x64-ffmpeg-source.tar"))
    });
    let record = sources
        .next()
        .context("Missing immutable Windows x64 source archive")?;
    ensure!(
        sources.next().is_none() && record["bytes"].as_u64().is_some_and(|bytes| bytes > 0),
        "Unexpected immutable Windows x64 source archive identity"
    );
    digest(record, "sha256")?;
    Ok(json!({"bytes":record["bytes"],"sha256":record["sha256"]}))
}

fn validate_record(record: &Value, document: &Value, fixtures: &Value) -> Result<()> {
    fields(
        record,
        &[
            "schema_version",
            "scope",
            "candidate_sha256",
            "application_sha256",
            "profile_sha256",
            "ffmpeg_sha256",
            "ffprobe_sha256",
            "source_archive",
            "compiled_filter",
            "source",
            "cpu_control",
            "owner_closure",
            "device_bound_plan_pending",
            "release_qualified",
        ],
    )?;
    let identities = &document["cpu_reference"]["input"]["identities"];
    for key in [
        "candidate_sha256",
        "application_sha256",
        "profile_sha256",
        "ffmpeg_sha256",
        "ffprobe_sha256",
    ] {
        digest(record, key)?;
    }
    ensure!(
        record["schema_version"] == 1
            && record["scope"] == SCOPE
            && record["candidate_sha256"] == document["candidate_sha256"]
            && record["candidate_sha256"] == fixtures["candidate_sha256"]
            && record["application_sha256"] == identities["application_sha256"]
            && record["profile_sha256"] == identities["profile_sha256"]
            && record["device_bound_plan_pending"] == true
            && record["release_qualified"] == false,
        "CUDA preparation does not match the pending candidate"
    );
    let archive = &record["source_archive"];
    fields(archive, &["bytes", "sha256"])?;
    digest(archive, "sha256")?;
    ensure!(
        archive["bytes"].as_u64().is_some_and(|bytes| bytes > 0),
        "Missing bounded source archive identity"
    );
    let declared = &record["compiled_filter"];
    fields(
        declared,
        &[
            "filters",
            "required_flags",
            "registry_sha256",
            "buildconf_sha256",
        ],
    )?;
    digest(declared, "registry_sha256")?;
    digest(declared, "buildconf_sha256")?;
    ensure!(
        declared["filters"] == json!(COMPILED_FILTERS)
            && declared["required_flags"] == json!(COMPILED_FLAGS),
        "Measured CUDA registry or component build flags differ"
    );
    let source = &record["source"];
    fields(
        source,
        &[
            "file",
            "bytes",
            "sha256",
            "authored_sha256",
            "layout",
            "ticks_ms",
            "decoded_sha256",
            "oracle_sha256",
        ],
    )?;
    for key in ["sha256", "decoded_sha256", "oracle_sha256"] {
        digest(source, key)?;
    }
    ensure!(
        source["file"] == FIXTURE
            && source["bytes"]
                .as_u64()
                .is_some_and(|bytes| (1..=MAX_FILE).contains(&bytes))
            && source["authored_sha256"] == AUTHORED_SHA256
            && source["layout"] == layout(192, 128)
            && source["ticks_ms"] == json!(TICKS),
        "CUDA source does not bind the fixed authored corpus"
    );
    let cpu = &record["cpu_control"];
    fields(
        cpu,
        &[
            "plan_sha256",
            "artifact_sha256",
            "artifact_bytes",
            "decoded_sha256",
            "layout",
            "ticks_ms",
            "argv",
            "actual_arguments_verified",
            "pixels",
        ],
    )?;
    for key in ["plan_sha256", "artifact_sha256", "decoded_sha256"] {
        digest(cpu, key)?;
    }
    ensure!(
        cpu["artifact_bytes"]
            .as_u64()
            .is_some_and(|bytes| (1..=MAX_FILE).contains(&bytes))
            && cpu["layout"] == layout(128, 192)
            && cpu["ticks_ms"] == json!(TICKS)
            && cpu["actual_arguments_verified"] == true,
        "CUDA preparation CPU output or owner execution differs"
    );
    let cpu_argv: Vec<String> = serde_json::from_value(cpu["argv"].clone())?;
    validate_cpu_argv(&cpu_argv)?;
    validate_pixels(&cpu["pixels"])?;
    let closure = &record["owner_closure"];
    let required = [
        "child_spawned",
        "child_reaped",
        "outputs_joined",
        "namespace_cleaned",
        "coordinator_joined",
    ];
    fields(closure, &required)?;
    ensure!(
        required.iter().all(|key| closure[key] == true),
        "CUDA CPU control owner was not closed"
    );
    Ok(())
}

pub(super) fn add_if_present(
    document: &mut Value,
    policy: &Value,
    fixtures: &Value,
    summary_version: u64,
    products: &mut Vec<PreparedEncode>,
) -> Result<()> {
    let Some(record) = fixtures.get(CORPUS_FIELD) else {
        return Ok(());
    };
    ensure!(
        summary_version == COMPACT_PRODUCT_SUMMARY,
        "CUDA preparation needs compact owner inputs"
    );
    let case = product_case(policy, CASE, "nvidia-cuda")?;
    validate_record(record, document, fixtures)?;
    let recipe = recipe();
    validate_encode_profile(&recipe, NvencProfile::H264NvencCqp18CudaTranspose)?;
    let input = json!({"input_sha256":sha256(&serde_json::to_vec(&json!({
        "case":case,"record":record,"identities":document["cpu_reference"]["input"]["identities"],
    }))?)});
    products.push(PreparedEncode::for_backend(
        CASE,
        "nvidia-cuda",
        1,
        SCOPE,
        &input,
        recipe,
    )?);
    document["unresolved_product_input_ids"]
        .as_array_mut()
        .context("Missing unresolved owner case inventory")?
        .retain(|case| case != CASE);
    Ok(())
}

pub(crate) fn self_check() -> Result<()> {
    ensure!(
        normalize_build_flag("  --nvccflags='--cuda-gpu-arch=sm_89'  ") == ADA_COMPILER_FLAG
            && normalize_build_flag(ADA_COMPILER_FLAG) == ADA_COMPILER_FLAG
            && normalize_build_flag("--nvccflags='--cuda-gpu-arch=sm_90'") != ADA_COMPILER_FLAG,
        "The exact CUDA build flag normalization differs"
    );
    let pixels = source_pixels();
    ensure!(
        sha256(&pixels) == AUTHORED_SHA256,
        "Authored CUDA source bytes changed"
    );
    let clockwise = rotate(&pixels, true);
    let counterclockwise = rotate(&pixels, false);
    ensure!(
        observe_pixels(&pixels, &clockwise).is_ok()
            && observe_pixels(&pixels, &counterclockwise).is_err()
            && observe_pixels(&pixels, &pixels).is_err(),
        "CUDA fixture oracle does not distinguish the requested rotation"
    );
    validate_encode_profile(&recipe(), NvencProfile::H264NvencCqp18CudaTranspose)?;
    let args = [
        "-f",
        "matroska",
        "-i",
        "fd:",
        "-c:v",
        "libx264",
        "-crf",
        "18",
        "-filter:v",
        CPU_FILTER,
        "-bf",
        "0",
        "-pix_fmt",
        "yuv420p",
        "-fps_mode:v",
        "passthrough",
        "-enc_time_base:v",
        "1/1000",
        "-f",
        "matroska",
        "@owned_staging@",
    ]
    .map(str::to_owned);
    validate_cpu_argv(&args)?;
    let mut hardware = args.clone();
    hardware[9] = NativeNvencProfile::CUDA_TRANSPOSE_FILTER.into();
    ensure!(
        validate_cpu_argv(&hardware).is_err(),
        "CPU preparation accepted a CUDA graph"
    );
    check_pending_fixture(&args)?;
    Ok(())
}

fn check_pending_fixture(argv: &[String]) -> Result<()> {
    let pixels = source_pixels();
    let (oracle, quality) = observe_pixels(&pixels, &rotate(&pixels, true))?;
    let identity = "a".repeat(64);
    let rows = json!({
        "candidate_sha256":identity,"cpu_reference":{"input":{"identities":{
            "application_sha256":identity,"profile_sha256":identity,
        }}},"unresolved_product_input_ids":[CASE, "another_case"],
    });
    let fixture = json!({
        "candidate_sha256":identity,(CORPUS_FIELD):{
            "schema_version":1,"scope":SCOPE,"candidate_sha256":identity,
            "application_sha256":identity,"profile_sha256":identity,"ffmpeg_sha256":identity,
            "ffprobe_sha256":identity,"source_archive":{"bytes":1234,"sha256":identity},
            "compiled_filter":{"filters":COMPILED_FILTERS,"required_flags":COMPILED_FLAGS,
                "registry_sha256":identity,"buildconf_sha256":identity},
            "source":{"file":FIXTURE,"bytes":123,"sha256":identity,"authored_sha256":AUTHORED_SHA256,
                "layout":layout(192,128),"ticks_ms":TICKS,"decoded_sha256":identity,
                "oracle_sha256":oracle},
            "cpu_control":{"plan_sha256":identity,"artifact_sha256":identity,"artifact_bytes":123,
                "decoded_sha256":identity,"layout":layout(128,192),"ticks_ms":TICKS,
                "argv":argv,"actual_arguments_verified":true,"pixels":quality},
            "owner_closure":{"child_spawned":true,"child_reaped":true,"outputs_joined":true,
                "namespace_cleaned":true,"coordinator_joined":true},
            "device_bound_plan_pending":true,"release_qualified":false
        }
    });
    let policy = nw_domain::commands::decode_json(super::CASE_POLICY)?;
    let mut output = rows.clone();
    let mut products = Vec::new();
    let absent = json!({"candidate_sha256":identity});
    add_if_present(
        &mut output,
        &policy,
        &absent,
        COMPACT_PRODUCT_SUMMARY,
        &mut products,
    )?;
    ensure!(
        output == rows && products.is_empty(),
        "Missing corpus must leave the previous preparation intact"
    );
    for (path, replacement) in [
        ("/release_qualified", json!(true)),
        ("/candidate_sha256", json!("b".repeat(64))),
        ("/cpu_control/ticks_ms/2", json!(84)),
        ("/cpu_control/actual_arguments_verified", json!(false)),
        ("/cpu_control/pixels/0/squared_error", json!(1)),
        ("/owner_closure/child_reaped", json!(false)),
        ("/compiled_filter/filters/1", json!("hwupload")),
        ("/source/file", json!("../cuda.mkv")),
        ("/source/layout/width", json!(128)),
    ] {
        let mut mismatched = fixture.clone();
        *mismatched[CORPUS_FIELD]
            .pointer_mut(path)
            .context("CUDA validation control field")? = replacement;
        ensure!(
            add_if_present(
                &mut output,
                &policy,
                &mismatched,
                COMPACT_PRODUCT_SUMMARY,
                &mut products
            )
            .is_err()
                && output == rows
                && products.is_empty(),
            "Contradictory CUDA preparation was accepted"
        );
    }
    ensure!(
        add_if_present(&mut output, &policy, &fixture, 1, &mut products).is_err(),
        "CUDA preparation accepted the historical summary schema"
    );
    add_if_present(
        &mut output,
        &policy,
        &fixture,
        COMPACT_PRODUCT_SUMMARY,
        &mut products,
    )?;
    ensure!(
        products.len() == 1
            && products[0].case == CASE
            && products[0].backend == "nvidia-cuda"
            && products[0].binding["status"] == "owner_run_pending"
            && output["unresolved_product_input_ids"] == json!(["another_case"]),
        "Fixed CUDA fixture did not add exactly one pending binding"
    );
    let compact = json!({"id":CASE,"input_sha256":products[0].binding["input_sha256"]});
    ensure!(
        serde_json::to_vec(&compact)?.len() <= 128,
        "The pending CUDA row exceeded its compact budget"
    );
    Ok(())
}
