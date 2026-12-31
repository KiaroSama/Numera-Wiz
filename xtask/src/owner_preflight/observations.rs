use super::{digest, fields, policy, read_file, sha256, text};
use anyhow::{Context, Result, bail, ensure};
use nw_domain::avc_export::H264Profile;
use serde_json::{Value, json};
use std::path::Path;

mod overlap;

const STATUS_PASSED: &str = "supported_and_passed";
const FAIL: &str = "supported_but_failed";
const NOT_RUN: &str = "not_run";
const UNAVAILABLE: &str = "unavailable_on_this_device";
const FRAME_BYTES: usize = policy::WIDTH * policy::HEIGHT * 3 / 2;

fn list<'a>(object: &'a Value, name: &str, count: usize) -> Result<&'a [Value]> {
    object[name]
        .as_array()
        .filter(|rows| rows.len() == count)
        .map(Vec::as_slice)
        .with_context(|| format!("Unexpected observation count in {name}"))
}

fn size(object: &Value, key: &str) -> Result<u64> {
    object[key]
        .as_u64()
        .with_context(|| format!("Missing bounded numeric field {key}"))
}

fn known_status<'a>(row: &'a Value, allowed: &[&str]) -> Result<&'a str> {
    let status = text(row, "status", 64)?;
    ensure!(
        allowed.contains(&status),
        "Unknown source-owned preflight case status"
    );
    Ok(status)
}

pub(super) fn stream(row: &Value, codec: &str, depth: usize, frames: usize) -> Result<()> {
    fields(
        row,
        &[
            "codec_name",
            "codec_type",
            "profile",
            "width",
            "height",
            "pix_fmt",
            "avg_frame_rate",
            "nb_read_packets",
            "color_range",
            "color_space",
            "color_transfer",
            "color_primaries",
        ],
    )?;
    let pixel_format = if depth == 8 { "yuv420p" } else { "yuv420p10le" };
    let packet_count = frames.to_string();
    ensure!(
        row["codec_name"] == codec
            && row["codec_type"] == "video"
            && row["width"] == policy::WIDTH
            && row["height"] == policy::HEIGHT
            && row["pix_fmt"] == pixel_format
            && row["avg_frame_rate"] == "24/1"
            && row["nb_read_packets"].as_str() == Some(packet_count.as_str())
            && row["color_range"] == "tv"
            && row["color_space"] == "bt709"
            && row["color_transfer"] == "bt709"
            && row["color_primaries"] == "bt709",
        "Preflight stream codec, pixel format, cadence or color facts differ"
    );
    text(row, "profile", 128)?;
    Ok(())
}

pub(super) fn validate_fixtures(root: &Path, manifest: &Value) -> Result<()> {
    let rows = list(manifest, "fixtures", policy::DECODE_CASES.len())?;
    for (row, (id, codec, depth)) in rows.iter().zip(policy::DECODE_CASES) {
        fields(
            row,
            &[
                "id",
                "encoded",
                "stream",
                "cpu_reference_sha256",
                "decoded_bytes",
            ],
        )?;
        fields(&row["encoded"], &["bytes", "sha256"])?;
        let bytes = read_file(&root.join(format!("{id}.mkv")), 1024 * 1024)?;
        ensure!(
            row["id"] == id
                && row["encoded"]["bytes"] == bytes.len() as u64
                && digest(&row["encoded"], "sha256")? == sha256(&bytes)
                && row["decoded_bytes"] == FRAME_BYTES * policy::FRAMES * depth.div_ceil(8),
            "Encoded fixture or decoded byte identity differs: {id}"
        );
        digest(row, "cpu_reference_sha256")?;
        stream(&row["stream"], codec, depth, policy::FRAMES)?;
    }
    Ok(())
}

fn validate_device(report: &Value) -> Result<()> {
    let device = &report["device"];
    fields(
        device,
        &[
            "os",
            "os_build",
            "os_sku",
            "cpu",
            "ram_bytes",
            "gpu",
            "reported_vram_mib",
            "driver",
        ],
    )?;
    text(device, "os", 128)?;
    text(device, "cpu", 512)?;
    let driver = text(device, "driver", 32)?;
    ensure!(
        device["os_sku"] == policy::OS_SKU
            && size(device, "os_build")? >= policy::MIN_BUILD
            && size(device, "ram_bytes")? > 0
            && device["gpu"] == policy::GPU
            && (policy::MIN_VRAM..=policy::MAX_VRAM).contains(&size(device, "reported_vram_mib")?)
            && driver
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'.'))
            && digest(report, "device_sha256")? == sha256(&serde_json::to_vec(device)?),
        "The owner device facts do not fit the source policy or their claimed checksum"
    );
    Ok(())
}

fn decode_case(
    row: &Value,
    fixture: &Value,
    (id, codec, depth): (&str, &str, usize),
) -> Result<()> {
    let status = known_status(row, &[STATUS_PASSED, FAIL, NOT_RUN])?;
    ensure!(
        row["id"] == id && row["fixture_sha256"] == fixture["encoded"]["sha256"],
        "NVDEC observation differs from the selected encoded fixture"
    );
    size(row, "elapsed_ms")?;
    if status != STATUS_PASSED {
        fields(
            row,
            &["id", "status", "reason", "fixture_sha256", "elapsed_ms"],
        )?;
        text(row, "reason", 256)?;
        return Ok(());
    }
    fields(
        row,
        &[
            "status",
            "codec",
            "bit_depth",
            "stream",
            "native_preview_rgba_sha256",
            "cpu_reference_sha256",
            "cuda_frame_sha256",
            "decoded_bytes",
            "software_surface_rejected",
            "cuda_command_plan_sha256",
            "id",
            "fixture_sha256",
            "elapsed_ms",
        ],
    )?;
    ensure!(
        row["codec"] == codec
            && row["bit_depth"] == depth
            && row["stream"] == fixture["stream"]
            && row["decoded_bytes"] == fixture["decoded_bytes"]
            && row["cpu_reference_sha256"] == fixture["cpu_reference_sha256"]
            && row["cuda_frame_sha256"] == fixture["cpu_reference_sha256"]
            && row["software_surface_rejected"] == true,
        "An NVDEC pass does not match the retained CPU frame oracles"
    );
    digest(row, "native_preview_rgba_sha256")?;
    let plan = policy::cuda_decode_args(codec, depth, "<verified-fixture>");
    ensure!(
        digest(row, "cuda_command_plan_sha256")? == sha256(&serde_json::to_vec(&plan)?),
        "The CUDA command digest differs from the fixed source plan"
    );
    Ok(())
}

pub(super) fn mirror_frames(frames: &[Value]) -> Result<()> {
    for frame in frames {
        fields(frame, &["squared_error", "max_sample_error", "samples"])?;
        ensure!(
            frame["samples"] == FRAME_BYTES
                && size(frame, "squared_error")? <= FRAME_BYTES as u64 * policy::MAX_FRAME_MSE
                && size(frame, "max_sample_error")? <= u64::from(policy::MAX_SAMPLE_ERROR),
            "Retained mirror sample errors exceed the source-owned bounds"
        );
    }
    Ok(())
}

fn component_case(row: &Value, fixture: &Value) -> Result<()> {
    let status = known_status(row, &[STATUS_PASSED, FAIL, NOT_RUN])?;
    ensure!(
        row["id"] == policy::COMPONENT_ENCODE,
        "Missing fixed component encode case"
    );
    if status != STATUS_PASSED {
        fields(row, &["id", "status", "reason"])?;
        text(row, "reason", 256)?;
        return Ok(());
    }
    fields(
        row,
        &[
            "id",
            "status",
            "scope",
            "fixture_sha256",
            "command_plan_sha256",
            "compute_stages",
            "output",
            "independent_mirror_oracle",
            "missing_cuda_device_rejected",
            "elapsed_ms",
        ],
    )?;
    let output = &row["output"];
    fields(output, &["bytes", "sha256", "decoded_sha256", "stream"])?;
    let oracle = &row["independent_mirror_oracle"];
    fields(oracle, &["max_frame_mse", "max_sample_error", "frames"])?;
    ensure!(
        row["scope"] == "embedded_ffmpeg_component"
            && row["fixture_sha256"] == fixture["encoded"]["sha256"]
            && row["compute_stages"]
                == json!([
                    "cpu_h264_decode",
                    "cpu_hflip",
                    "cuda_nv12_upload",
                    "h264_nvenc_constqp",
                    "matroska_mux"
                ])
            && oracle["max_frame_mse"] == policy::MAX_FRAME_MSE
            && oracle["max_sample_error"] == policy::MAX_SAMPLE_ERROR
            && row["missing_cuda_device_rejected"] == true
            && H264Profile::from_probe(&output["stream"]["profile"]) == Some(H264Profile::High)
            && size(output, "bytes")? > 0,
        "Component encode pass differs from its fixed scope or bounded oracle"
    );
    mirror_frames(list(oracle, "frames", policy::FRAMES)?)?;
    stream(&output["stream"], "h264", 8, policy::FRAMES)?;
    digest(output, "sha256")?;
    digest(output, "decoded_sha256")?;
    let plan =
        policy::component_encode_args("<verified-fixture>", "<new-output>", "cuda=qualified:0");
    ensure!(
        digest(row, "command_plan_sha256")? == sha256(&serde_json::to_vec(&plan)?),
        "The component encode command digest differs from the fixed source plan"
    );
    size(row, "elapsed_ms")?;
    Ok(())
}

fn cpu_output(row: &Value) -> Result<()> {
    fields(row, &["bytes", "sha256", "plan_sha256", "output_stream"])?;
    ensure!(
        size(row, "bytes")? > 0
            && row["output_stream"]
                == json!({"codec_name":"h264","width":policy::WIDTH,
                "height":policy::HEIGHT,"nb_read_packets":policy::FRAMES.to_string()}),
        "Native CPU export does not retain its fixed H.264 output observations"
    );
    digest(row, "sha256")?;
    digest(row, "plan_sha256")?;
    Ok(())
}

fn cpu_cancellation(active: &Value) -> Result<&str> {
    let status = known_status(active, &[STATUS_PASSED, NOT_RUN])?;
    match active["native_cancellation"].as_str() {
        Some("active_verification") => {
            fields(
                active,
                &[
                    "status",
                    "terminal",
                    "published",
                    "native_cancellation",
                    "accepted_state",
                    "terminal_code",
                    "prepared_stage_count",
                ],
            )?;
            ensure!(
                status == STATUS_PASSED
                    && active["accepted_state"] == "verifying"
                    && active["terminal"] == "cancelled"
                    && active["published"] == false
                    && active["terminal_code"] == "CANCELLED"
                    && size(active, "prepared_stage_count")? > 0,
                "Active CPU cancellation lacks its verified execution and closure evidence"
            );
            Ok(STATUS_PASSED)
        }
        Some(phase @ ("queued" | "dispatcher_admitted")) => {
            fields(
                active,
                &[
                    "status",
                    "terminal",
                    "published",
                    "native_cancellation",
                    "accepted_state",
                ],
            )?;
            let accepted = if phase == "queued" {
                "cancelled"
            } else {
                "running"
            };
            ensure!(
                status == NOT_RUN
                    && active["accepted_state"] == accepted
                    && active["terminal"] == "cancelled"
                    && active["published"] == false,
                "CPU cancellation was reported active without an execution witness"
            );
            Ok(NOT_RUN)
        }
        Some("already_completed" | "publication_fenced") => {
            fields(
                active,
                &["status", "terminal", "output", "native_cancellation"],
            )?;
            ensure!(
                status == NOT_RUN && active["terminal"] == "succeeded",
                "Unaccepted CPU cancellation requires successful terminal output"
            );
            cpu_output(&active["output"])?;
            Ok(NOT_RUN)
        }
        None if status == STATUS_PASSED => {
            fields(active, &["status", "terminal", "published"])?;
            ensure!(
                active["terminal"] == "cancelled" && active["published"] == false,
                "Legacy CPU cancellation lacks its original terminal evidence"
            );
            // Older receipts establish closure but do not identify the accepted phase.
            Ok(NOT_RUN)
        }
        None => {
            fields(active, &["status", "reason", "terminal", "output"])?;
            ensure!(
                active["terminal"] == "succeeded",
                "Missing legacy CPU terminal observation"
            );
            text(active, "reason", 256)?;
            cpu_output(&active["output"])?;
            Ok(NOT_RUN)
        }
        _ => bail!("Unknown native CPU cancellation observation"),
    }
}

fn cpu_case(row: &Value, fixture: &Value) -> Result<Value> {
    let status = known_status(row, &[STATUS_PASSED, FAIL])?;
    if status == FAIL {
        fields(row, &["status", "reason"])?;
        text(row, "reason", 256)?;
        return Ok(json!({"status": status, "active_cancellation": null}));
    }
    fields(
        row,
        &[
            "status",
            "fixture_sha256",
            "canonical_route",
            "reviewed_encoder",
            "cpu_output",
            "concurrent_request_admission",
            "active_cancellation",
            "completed_job_cancel_retained_output",
            "unavailable_required_gpu_rejected",
            "pending_gpu_cases",
        ],
    )?;
    ensure!(
        row["fixture_sha256"] == fixture["encoded"]["sha256"]
            && row["canonical_route"] == "media.encode"
            && row["reviewed_encoder"] == "libx264"
            && row["completed_job_cancel_retained_output"] == true
            && row["unavailable_required_gpu_rejected"] == true
            && row["concurrent_request_admission"] == "two_distinct_accepted_jobs",
        "Native CPU observation differs from its admitted route or control checks"
    );
    cpu_output(&row["cpu_output"])?;
    let cancellation = cpu_cancellation(&row["active_cancellation"])?;
    for (pending, id) in list(row, "pending_gpu_cases", policy::GPU_PENDING.len())?
        .iter()
        .zip(policy::GPU_PENDING)
    {
        fields(pending, &["id", "status", "reason"])?;
        ensure!(
            pending["id"] == id && pending["status"] == NOT_RUN,
            "The CPU preflight cannot close the application GPU cases"
        );
        text(pending, "reason", 256)?;
    }
    Ok(json!({"status": status, "active_cancellation": cancellation}))
}

pub(super) fn validate_report(report: &Value, fixtures: &Value) -> Result<Value> {
    validate_device(report)?;
    ensure!(
        size(report, "recorded_epoch_seconds")? > 0,
        "Invalid owner preflight timestamp"
    );
    size(report, "elapsed_ms")?;
    let corpus = list(fixtures, "fixtures", policy::DECODE_CASES.len())?;
    let cases = list(
        report,
        "cases",
        policy::PROBES.len() + policy::DECODE_CASES.len() + 3,
    )?;
    let (probes, media) = cases.split_at(policy::PROBES.len());
    let (decode_cases, component_cases) = media.split_at(policy::DECODE_CASES.len());
    let [component, overlap, usage] = component_cases else {
        anyhow::bail!("Missing source-owned component observations");
    };
    for (row, id) in probes.iter().zip(policy::PROBES) {
        fields(row, &["id", "status"])?;
        ensure!(
            row["id"] == id,
            "The owner probe case ID differs from source"
        );
        known_status(row, &[STATUS_PASSED, FAIL, NOT_RUN, UNAVAILABLE])?;
    }
    for ((row, fixture), definition) in decode_cases.iter().zip(corpus).zip(policy::DECODE_CASES) {
        decode_case(row, fixture, definition)?;
    }
    component_case(component, &corpus[0])?;
    overlap::validate(overlap, usage, component, &corpus[0], report)?;
    let cpu = cpu_case(&report["native_cpu_compute"], &corpus[0])?;
    let all =
        cases.iter().all(|row| row["status"] == STATUS_PASSED) && cpu["status"] == STATUS_PASSED;
    let case_status = cases
        .iter()
        .map(|row| {
            let scope = match row["id"].as_str() {
                Some(policy::COMPONENT_OVERLAP) => Some(policy::OVERLAP_SCOPE),
                Some(policy::COMPONENT_MEMORY) => Some(policy::MEMORY_SCOPE),
                _ => None,
            };
            let mut observed = json!({"id": row["id"], "status": row["status"]});
            if let Some(scope) = scope {
                observed["scope"] = json!(scope);
            }
            observed
        })
        .collect::<Vec<_>>();
    Ok(json!({"all_observed_cases_passed":all,"case_status":case_status,"native_cpu_compute":cpu}))
}

// Synthetic input exercises comparison only. Hosted imports require real retained receipts.
pub(super) fn self_check() -> Result<()> {
    let device = json!({
        "os":"Microsoft Windows 11 Enterprise","os_build":policy::MIN_BUILD,"os_sku":policy::OS_SKU,
        "cpu":"Validation fixture","ram_bytes":1024,"gpu":policy::GPU,
        "reported_vram_mib":policy::MAX_VRAM,"driver":"999.01"
    });
    let matching_digest = sha256(&serde_json::to_vec(&device)?);
    let mut probe = json!({"device":device,"device_sha256":matching_digest});
    validate_device(&probe)?;
    probe["device"]["driver"] = json!("999.02");
    ensure!(
        validate_device(&probe).is_err(),
        "Changed device evidence kept an old checksum"
    );
    probe["device"]["reported_vram_mib"] = json!(policy::MAX_VRAM + 1);
    probe["device_sha256"] = json!(sha256(&serde_json::to_vec(&probe["device"])?));
    ensure!(
        validate_device(&probe).is_err(),
        "Unexpected hardware was admitted by a matching checksum"
    );
    let legacy = json!({"status":STATUS_PASSED,"terminal":"cancelled","published":false});
    ensure!(
        cpu_cancellation(&legacy)? == NOT_RUN,
        "A legacy receipt acquired active credit"
    );
    let mut accepted = json!({"status":STATUS_PASSED,"terminal":"cancelled","published":false,
        "native_cancellation":"active_verification","accepted_state":"verifying",
        "terminal_code":"CANCELLED","prepared_stage_count":1});
    ensure!(
        cpu_cancellation(&accepted)? == STATUS_PASSED,
        "Verified active cancellation was refused"
    );
    accepted["terminal"] = json!("succeeded");
    ensure!(
        cpu_cancellation(&accepted).is_err(),
        "Expected a rejected success after accepted cancellation"
    );
    for (disposition, phase) in [("queued", "cancelled"), ("dispatcher_admitted", "running")] {
        let mut row = json!({"status":NOT_RUN,"terminal":"cancelled","published":false,
            "native_cancellation":disposition,"accepted_state":phase});
        ensure!(
            cpu_cancellation(&row)? == NOT_RUN,
            "An uncertain execution acquired active credit"
        );
        row["status"] = json!(STATUS_PASSED);
        ensure!(
            cpu_cancellation(&row).is_err(),
            "An uncertain execution claimed active cancellation"
        );
    }
    overlap::self_check()
}
