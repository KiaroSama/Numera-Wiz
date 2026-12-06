//! Candidate-owned policy for the fixed, completion-neutral hardware preflight.

use anyhow::{Context, Result, ensure};
use nw_domain::{
    DomainError, avc_export::NvidiaBinding, execution::NativeNvidiaClosure, preview::nvdec,
};
use serde_json::{Value, json};

#[path = "preflight_contract/owner_observation.rs"]
pub(crate) mod owner_observation;

pub(crate) const SCOPE: &str = "owner_nvenc_nvdec_preflight";
pub(crate) const GPU: &str = "NVIDIA GeForce RTX 4070 Ti";
pub(crate) const MIN_VRAM: u64 = 11_500;
pub(crate) const MAX_VRAM: u64 = 12_288;
pub(crate) const MIN_BUILD: u64 = 22_000;
pub(crate) const OS_SKU: u64 = 4;
pub(crate) const WIDTH: usize = 256;
pub(crate) const HEIGHT: usize = 256;
pub(crate) const FRAMES: usize = 6;
pub(crate) const MAX_FRAME_MSE: u64 = 40;
pub(crate) const MAX_SAMPLE_ERROR: u8 = 54;

pub(crate) const PROBES: [&str; 3] = [
    "cpu_ffv1_round_trip",
    "h264_nvenc_round_trip",
    "hevc_nvenc_round_trip",
];
pub(crate) const DECODE_CASES: [(&str, &str, usize); 5] = [
    ("h264_8bit", "h264", 8),
    ("hevc_8bit", "hevc", 8),
    ("hevc_10bit", "hevc", 10),
    ("av1_8bit", "av1", 8),
    ("av1_10bit", "av1", 10),
];
pub(crate) struct PackagedNvdecCase {
    pub(crate) profile: nvdec::Profile,
    pub(crate) fixture_id: &'static str,
    pub(crate) product_case_id: &'static str,
    pub(crate) case_id: &'static str,
    pub(crate) report: &'static str,
    pub(crate) graph_sha256: &'static str,
}

pub(crate) const PACKAGED_NVDEC_SCOPE: &str = "packaged_application_nvdec_observation";
pub(crate) const PACKAGED_NVDEC_CLOCK: [i64; FRAMES] = [0, 42, 83, 125, 167, 208];
pub(crate) const PACKAGED_NVDEC_CASES: [PackagedNvdecCase; 5] = [
    PackagedNvdecCase {
        profile: nvdec::Profile::H264Matroska,
        fixture_id: DECODE_CASES[0].0,
        product_case_id: "application_nvdec_h264_8bit",
        case_id: "application_nvdec_h264_8bit_first_frame",
        report: "owner-application-nvdec-observation.json",
        graph_sha256: "116836157d6062c5f8d410fd8b679caf81eef6be73fc26486dc883f28720e81c",
    },
    PackagedNvdecCase {
        profile: nvdec::Profile::HevcMainMatroska,
        fixture_id: DECODE_CASES[1].0,
        product_case_id: "application_nvdec_hevc_8bit",
        case_id: "application_nvdec_hevc_main_8bit_first_frame",
        report: "owner-application-nvdec-hevc-observation.json",
        graph_sha256: "460b49a48a409547d07a7cc8dfd8eda26fb80552cc1ea0896bab489d276bd183",
    },
    PackagedNvdecCase {
        profile: nvdec::Profile::Av1MainMatroska,
        fixture_id: DECODE_CASES[3].0,
        product_case_id: "application_nvdec_av1_8bit",
        case_id: "application_nvdec_av1_main_8bit_first_frame",
        report: "owner-application-nvdec-av1-observation.json",
        graph_sha256: "7fe7529b361359978a862c24dca2736193c3f23f26cabd9a5eb9fdb97b962c9f",
    },
    PackagedNvdecCase {
        profile: nvdec::Profile::HevcMain10Matroska,
        fixture_id: DECODE_CASES[2].0,
        product_case_id: "application_nvdec_hevc_10bit",
        case_id: "application_nvdec_hevc_main10_10bit_first_frame",
        report: "owner-application-nvdec-hevc-main10-observation.json",
        graph_sha256: "a64e4ca7bd3ee98ce2aee165e470a498e1b8f5c7100926a9d95144b20dacec6d",
    },
    PackagedNvdecCase {
        profile: nvdec::Profile::Av1Main10Matroska,
        fixture_id: DECODE_CASES[4].0,
        product_case_id: "application_nvdec_av1_10bit",
        case_id: "application_nvdec_av1_main_10bit_first_frame",
        report: "owner-application-nvdec-av1-main10-observation.json",
        graph_sha256: "c58898e49be29878692b1726c4f3e955e6311bd9a4dc242f010bde45ec0bd2b1",
    },
];

pub(crate) fn require_native_nvidia_closure<'a>(
    closure: Option<&'a NativeNvidiaClosure>,
    job_id: &str,
    plan_sha256: &str,
    native_cancellation: bool,
) -> nw_domain::Result<&'a NativeNvidiaClosure> {
    let proof = closure.ok_or_else(|| {
        DomainError::new(
            "GPU_RESERVATION_UNCERTAIN",
            "No same-session native NVIDIA closure receipt",
        )
    })?;
    if proof.job_id != job_id
        || proof.plan_sha256 != plan_sha256
        || proof.active_processes != 0
        || !proof.outputs_joined
        || !proof.coordinator_joined
        || !proof.reservation_released
        || proof.native_cancellation != native_cancellation
    {
        return Err(DomainError::new(
            "GPU_RESERVATION_UNCERTAIN",
            "The retained native NVIDIA closure differs from its accepted job",
        ));
    }
    Ok(proof)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NvencOutputBuffers {
    pub(crate) slots: u8,
    pub(crate) async_depth: u8,
}

pub(crate) fn nvenc_output_buffers(
    stderr: &str,
    diagnostic_bytes: u64,
) -> Option<NvencOutputBuffers> {
    const MARKER: &str = "numera_nvenc_output_buffers_v1";
    // The held Windows native supervisor keeps the last 4096 diagnostic bytes.
    if diagnostic_bytes > 4096 || diagnostic_bytes != stderr.len() as u64 || !stderr.ends_with('\n')
    {
        return None;
    }
    let mut observations = stderr.lines().filter(|line| line.contains(MARKER));
    let line = observations.next()?;
    if observations.next().is_some() {
        return None;
    }
    let (prefix, payload) = line.rsplit_once("] ")?;
    let (_, address) = prefix.rsplit_once("[h264_nvenc @ ")?;
    let address = address.strip_prefix("0x").unwrap_or(address);
    if !(1..=16).contains(&address.len()) || !address.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let (slots_text, depth_text) = payload
        .strip_prefix(MARKER)?
        .strip_prefix(" slots=")?
        .split_once(" async_depth=")?;
    let slots: u8 = slots_text.parse().ok()?;
    let async_depth: u8 = depth_text.parse().ok()?;
    // This pinned FFmpeg clamps surfaces to MAX_REGISTERED_FRAMES and async depth to slots minus one.
    if !(1..=64).contains(&slots)
        || async_depth >= slots
        || slots.to_string() != slots_text
        || async_depth.to_string() != depth_text
    {
        return None;
    }
    Some(NvencOutputBuffers { slots, async_depth })
}

pub(crate) const COMPONENT_ENCODE: &str = "component_h264_cpu_filter_cuda_nvenc_cqp18";
pub(crate) const COMPONENT_OVERLAP: &str = "component_nvenc_overlap_and_active_cancellation";
pub(crate) const COMPONENT_MEMORY: &str = "component_nvenc_device_memory_observation";
pub(crate) const OVERLAP_SCOPE: &str = "embedded_ffmpeg_component_processes";
pub(crate) const MEMORY_SCOPE: &str = "device_wide_sampled_memory";
pub(crate) const OVERLAP_INPUT: &str = "independent_read_only_seekable_stdin";
pub(crate) const OVERLAP_FRAMES: usize = 120;
pub(crate) const OVERLAP_FILE_LIMIT: u64 = 8 * 1024 * 1024;
pub(crate) const OVERLAP_SAMPLE_LIMIT: usize = 32;
pub(crate) const MEMORY_COUNTER: &str = "ffmpeg_windows_maxrss_label";

pub(crate) const GPU_PENDING: [&str; 4] = [
    "application_gpu_required",
    "application_auto_gpu_to_cpu",
    "application_gpu_filter_render",
    "application_gpu_concurrency_and_cancel",
];

pub(crate) fn device_memory_args(device: &NvidiaBinding) -> [String; 3] {
    [
        format!("--id={}", device.device.as_str()),
        "--query-gpu=uuid,name,memory.used,memory.total".into(),
        "--format=csv,noheader,nounits".into(),
    ]
}

pub(crate) fn parse_device_memory(raw: &str, device: &NvidiaBinding) -> Result<u64> {
    let mut rows = raw.lines().filter(|line| !line.trim_ascii().is_empty());
    let row = rows.next().context("NVIDIA telemetry returned no device")?;
    ensure!(
        rows.next().is_none(),
        "NVIDIA telemetry returned more than one device row"
    );
    let fields: Vec<_> = row.split(',').map(str::trim_ascii).collect();
    let [uuid, name, used, total] = fields.as_slice() else {
        anyhow::bail!("NVIDIA device telemetry is malformed");
    };
    let total = total.parse::<u64>()?;
    let used = used.parse::<u64>()?;
    ensure!(
        *uuid == device.device.as_str()
            && *name == GPU
            && total == device.memory_mib
            && used <= total,
        "NVIDIA telemetry no longer describes the selected owner device"
    );
    used.checked_mul(1024 * 1024)
        .context("NVIDIA device memory exceeds the byte range")
}

pub(crate) fn policy() -> Value {
    json!({
        "schema_version": 1,
        "scope": SCOPE,
        "device": {"os_sku": OS_SKU, "minimum_os_build": MIN_BUILD, "gpu": GPU,
                   "minimum_reported_vram_mib": MIN_VRAM, "maximum_reported_vram_mib": MAX_VRAM},
        "probe_cases": PROBES,
        "decode_cases": DECODE_CASES.map(|(id, codec, depth)| json!({
            "id": id, "codec": codec, "bit_depth": depth, "width": WIDTH, "height": HEIGHT, "frames": FRAMES,
        })),
        "component_encode": {"id": COMPONENT_ENCODE, "max_frame_mse": MAX_FRAME_MSE,
                             "max_sample_error": MAX_SAMPLE_ERROR},
        "component_overlap": {"id": COMPONENT_OVERLAP, "scope": OVERLAP_SCOPE,
                              "input_transport": OVERLAP_INPUT, "control_frames": OVERLAP_FRAMES,
                              "private_output_limit_bytes": OVERLAP_FILE_LIMIT},
        "component_memory": {"id": COMPONENT_MEMORY, "scope": MEMORY_SCOPE,
                             "sample_limit": OVERLAP_SAMPLE_LIMIT, "ffmpeg_counter": MEMORY_COUNTER},
        "native_application_gpu_pending": GPU_PENDING,
    })
}

pub(crate) fn component_encode_args(input: &str, output: &str, cuda: &str) -> Vec<String> {
    encode_args(input, output, cuda, false)
}

pub(crate) fn overlap_encode_args(output: &str) -> Vec<String> {
    encode_args("fd:", output, "cuda=qualified:0", true)
}

fn encode_args(input: &str, output: &str, cuda: &str, paced: bool) -> Vec<String> {
    let frames = if paced { OVERLAP_FRAMES } else { FRAMES }.to_string();
    let file_limit = OVERLAP_FILE_LIMIT.to_string();
    let mut sequence = vec![
        "-hide_banner",
        "-nostdin",
        "-v",
        if paced { "info" } else { "error" },
        "-xerror",
        "-n",
        "-init_hw_device",
        cuda,
        "-filter_hw_device",
        "qualified",
        "-hwaccel",
        "none",
        "-c:v",
        "h264",
        "-threads",
        "2",
    ];
    if paced {
        sequence.extend([
            "-stream_loop",
            "19",
            "-re",
            "-protocol_whitelist",
            "fd",
            "-f",
            "matroska",
        ]);
    }
    sequence.extend([
        "-i",
        input,
        "-map",
        "0:v:0",
        "-an",
        "-filter_threads",
        "1",
        "-vf",
        "hflip,format=nv12,hwupload",
        "-frames:v",
        &frames,
        "-fps_mode",
        "passthrough",
        "-c:v",
        "h264_nvenc",
        "-pix_fmt",
        "cuda",
        "-profile:v",
        "high",
        "-preset",
        "p4",
        "-tune",
        "hq",
        "-rc",
        "constqp",
        "-qp",
        "18",
        "-g",
        "12",
        "-bf",
        "0",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_range",
        "tv",
        "-f",
        "matroska",
    ]);
    if paced {
        sequence.extend([
            "-progress",
            "pipe:1",
            "-stats_period",
            "0.20",
            "-nostats",
            "-benchmark",
            "-fs",
            &file_limit,
        ]);
    }
    sequence.push(output);
    sequence.into_iter().map(String::from).collect()
}

pub(crate) fn cuda_decode_args(codec: &str, depth: usize, input: &str) -> Vec<String> {
    let (download, planar) = if depth == 8 {
        ("hwdownload,format=nv12,format=yuv420p", "yuv420p")
    } else {
        ("hwdownload,format=p010le,format=yuv420p10le", "yuv420p10le")
    };
    [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-filter_threads",
        "1",
        "-init_hw_device",
        "cuda=qualified:0",
        "-hwaccel",
        "cuda",
        "-hwaccel_device",
        "qualified",
        "-hwaccel_output_format",
        "cuda",
        "-threads",
        "2",
        "-c:v",
        codec,
        "-i",
        input,
        "-map",
        "0:v:0",
        "-an",
        "-vf",
        download,
        "-frames:v",
        "6",
        "-fps_mode",
        "passthrough",
        "-pix_fmt",
        planar,
        "-threads",
        "1",
        "-c:v",
        "rawvideo",
        "-f",
        "rawvideo",
        "pipe:1",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}
