//! Validate the direct component and device-wide observations within their own scopes.

use super::{
    FAIL, NOT_RUN, STATUS_PASSED, digest, fields, known_status, list, mirror_frames, policy,
    sha256, size, stream, text,
};
use anyhow::{Context, Result, ensure};
use nw_domain::avc_export::H264Profile;
use serde_json::Value;

const MIB: u64 = 1024 * 1024;

fn closure(row: &Value) -> Result<u64> {
    let facts = [
        "child_spawned",
        "child_reaped",
        "outputs_joined",
        "namespace_cleaned",
        "coordinator_joined",
    ];
    fields(
        row,
        &[
            "session_id",
            facts[0],
            facts[1],
            facts[2],
            facts[3],
            facts[4],
        ],
    )?;
    let session_id = size(row, "session_id")?;
    ensure!(
        session_id > 0 && facts.iter().all(|fact| row[*fact] == true),
        "The owner report lacks the native Job closure facts"
    );
    Ok(session_id)
}

fn component(row: &Value, fixture: &Value, report: &Value) -> Result<()> {
    fields(
        row,
        &[
            "id",
            "status",
            "scope",
            "ffmpeg_sha256",
            "input_transport",
            "fixture_sha256",
            "command_plan_sha256",
            "cancellation",
            "control",
        ],
    )?;
    let cancellation = &row["cancellation"];
    let control = &row["control"];
    fields(
        cancellation,
        &[
            "requested_ms",
            "cancelled_frames_observed",
            "control_frames_observed",
            "code",
            "native_windows_job_closure",
            "discarded_private_bytes",
            "cancelled_output_retained",
        ],
    )?;
    fields(
        control,
        &[
            "bytes",
            "sha256",
            "stream",
            "packet_count",
            "native_windows_job_closure",
            "first_six_frames_mirror_oracle",
        ],
    )?;
    let argument_plan = policy::overlap_encode_args("<private-stage>");
    let frames = 1..=policy::OVERLAP_FRAMES as u64;
    ensure!(
        row["scope"] == policy::OVERLAP_SCOPE
            && row["input_transport"] == policy::OVERLAP_INPUT
            && row["ffmpeg_sha256"] == report["ffmpeg"]["sha256"]
            && row["fixture_sha256"] == fixture["encoded"]["sha256"]
            && digest(row, "command_plan_sha256")? == sha256(&serde_json::to_vec(&argument_plan)?)
            && cancellation["code"] == "CANCELLED"
            && cancellation["cancelled_output_retained"] == false
            && size(cancellation, "discarded_private_bytes")? <= policy::OVERLAP_FILE_LIMIT
            && frames.contains(&size(cancellation, "cancelled_frames_observed")?)
            && frames.contains(&size(cancellation, "control_frames_observed")?)
            && (1..=policy::OVERLAP_FILE_LIMIT).contains(&size(control, "bytes")?)
            && control["packet_count"] == policy::OVERLAP_FRAMES
            && H264Profile::from_probe(&control["stream"]["profile"]) == Some(H264Profile::High),
        "An overlap observation differs from its fixed fixture, process route or output boundaries"
    );
    size(cancellation, "requested_ms")?;
    ensure!(
        closure(&cancellation["native_windows_job_closure"])?
            != closure(&control["native_windows_job_closure"])?,
        "Cancellation and control observations must identify separate Windows Jobs"
    );
    digest(control, "sha256")?;
    stream(&control["stream"], "h264", 8, policy::OVERLAP_FRAMES)?;
    mirror_frames(list(
        control,
        "first_six_frames_mirror_oracle",
        policy::FRAMES,
    )?)
}

fn sample_bytes(row: &Value, name: &str, capacity: u64) -> Result<Option<u64>> {
    if row[name].is_null() {
        return Ok(None);
    }
    let bytes = size(row, name)?;
    ensure!(
        bytes <= capacity && bytes.is_multiple_of(MIB),
        "An owner device-wide sample exceeds the observed device bounds"
    );
    Ok(Some(bytes))
}

fn memory(row: &Value, cancellation: &Value, fixture: &Value, report: &Value) -> Result<()> {
    fields(
        row,
        &[
            "id",
            "status",
            "scope",
            "fixture_sha256",
            "device_total_bytes",
            "device_before_bytes",
            "device_after_bytes",
            "overlap_device_used_bytes",
            "device_samples",
            "sampled_staged_file_bytes_max",
            "control_process_ffmpeg_benchmark_bytes",
            "control_process_ffmpeg_benchmark_counter",
            "whole_process_tree_rss_bytes",
            "reason",
        ],
    )?;
    let capacity = size(&report["device"], "reported_vram_mib")? * MIB;
    ensure!(
        row["scope"] == policy::MEMORY_SCOPE
            && row["fixture_sha256"] == fixture["encoded"]["sha256"]
            && row["device_total_bytes"] == capacity
            && row["control_process_ffmpeg_benchmark_counter"] == policy::MEMORY_COUNTER
            && row["whole_process_tree_rss_bytes"].is_null(),
        "Device-wide samples cannot describe a different capacity, counter or release resource scope"
    );
    if !row["control_process_ffmpeg_benchmark_bytes"].is_null() {
        let bytes = size(row, "control_process_ffmpeg_benchmark_bytes")?;
        ensure!(
            bytes > 0 && bytes.is_multiple_of(1024),
            "Invalid FFmpeg component counter"
        );
    }
    let before = sample_bytes(row, "device_before_bytes", capacity)?;
    let after = sample_bytes(row, "device_after_bytes", capacity)?;
    let at_overlap = sample_bytes(row, "overlap_device_used_bytes", capacity)?;
    let complete = before.is_some() && after.is_some() && at_overlap.is_some();
    let status = known_status(row, &[STATUS_PASSED, NOT_RUN])?;
    ensure!(
        (status == STATUS_PASSED) == complete && row["reason"].is_null() == complete,
        "An incomplete device-wide sample was reported as a pass"
    );
    if !complete {
        text(row, "reason", 256)?;
    }

    let samples = row["device_samples"]
        .as_array()
        .filter(|samples| (1..=policy::OVERLAP_SAMPLE_LIMIT).contains(&samples.len()))
        .context("Invalid bounded device sample count")?;
    let mut previous_ms = 0;
    let mut maximum_staged = 0;
    let mut first_overlap = None;
    for sample in samples {
        fields(
            sample,
            &[
                "elapsed_ms",
                "device_used_bytes",
                "staged_file_bytes",
                "both_encodes_active",
                "cancel_frames",
                "control_frames",
            ],
        )?;
        let elapsed_ms = size(sample, "elapsed_ms")?;
        let staged = size(sample, "staged_file_bytes")?;
        let cancel_frames = size(sample, "cancel_frames")?;
        let control_frames = size(sample, "control_frames")?;
        let active = sample["both_encodes_active"]
            .as_bool()
            .context("Missing overlap marker")?;
        let used = sample_bytes(sample, "device_used_bytes", capacity)?;
        ensure!(
            elapsed_ms >= previous_ms
                && staged <= policy::OVERLAP_FILE_LIMIT * 2
                && cancel_frames <= policy::OVERLAP_FRAMES as u64
                && control_frames <= policy::OVERLAP_FRAMES as u64,
            "An overlap sample exceeds the bounded timeline, frame or staging facts"
        );
        if active && first_overlap.is_none() {
            first_overlap = Some((elapsed_ms, cancel_frames, control_frames, used));
        }
        previous_ms = elapsed_ms;
        maximum_staged = maximum_staged.max(staged);
    }
    let observed = (
        size(cancellation, "requested_ms")?,
        size(cancellation, "cancelled_frames_observed")?,
        size(cancellation, "control_frames_observed")?,
        at_overlap,
    );
    ensure!(
        first_overlap == Some(observed) && row["sampled_staged_file_bytes_max"] == maximum_staged,
        "Device-wide samples differ from the first observed overlap or staged byte maximum"
    );
    Ok(())
}

pub(super) fn validate(
    overlap: &Value,
    usage: &Value,
    profile: &Value,
    fixture: &Value,
    report: &Value,
) -> Result<()> {
    ensure!(
        overlap["id"] == policy::COMPONENT_OVERLAP && usage["id"] == policy::COMPONENT_MEMORY,
        "Missing source-owned component extension case IDs"
    );
    let overlap_status = known_status(overlap, &[STATUS_PASSED, FAIL, NOT_RUN])?;
    ensure!(
        (profile["status"] == STATUS_PASSED) == (overlap_status != NOT_RUN),
        "The overlap status does not follow the observed component prerequisite"
    );
    if overlap_status == STATUS_PASSED {
        component(overlap, fixture, report)?;
        memory(usage, &overlap["cancellation"], fixture, report)?;
    } else {
        for row in [overlap, usage] {
            fields(row, &["id", "status", "reason"])?;
            text(row, "reason", 256)?;
        }
        ensure!(
            usage["status"] == NOT_RUN,
            "Device samples lack a verified overlap observation"
        );
    }
    Ok(())
}

pub(super) fn self_check() -> Result<()> {
    use nw_domain::avc_export::{NvidiaBinding, NvidiaDeviceId};
    use serde_json::json;

    let selected = "GPU-8932f937-d72c-4106-af2f-20bd9faed9f6";
    let other = "GPU-8932f937-d72c-4106-af2f-20bd9faed9f7";
    let device = NvidiaBinding {
        device: NvidiaDeviceId::parse(selected)?,
        driver: "999.01".into(),
        memory_mib: 12_282,
    };
    let query = policy::device_memory_args(&device);
    ensure!(
        query.each_ref().map(String::as_str)
            == [
                "--id=GPU-8932f937-d72c-4106-af2f-20bd9faed9f6",
                "--query-gpu=uuid,name,memory.used,memory.total",
                "--format=csv,noheader,nounits",
            ],
        "Device memory must query one selected UUID and use a fixed column order"
    );
    let gpu = policy::GPU;
    let sample = format!("{selected}, {gpu}, 600, 12282");
    let cases = [
        (format!("\r\n {sample} \r\n"), Some(600 * MIB)),
        (format!("{selected},{gpu},0,12282"), Some(0)),
        (format!("{selected},{gpu},12282,12282"), Some(12_282 * MIB)),
        (format!("{other}, {gpu}, 600, 12282"), None),
        (format!("{sample}\r\n{sample}"), None),
        (format!("{selected}, {gpu}, 600, 12288"), None),
        (format!("{selected}, {gpu}, 12283, 12282"), None),
        (format!("{selected}, {gpu}, N/A, 12282"), None),
        (format!("{gpu}, {selected}, 600, 12282"), None),
        (format!("{selected}, Other GPU, 600, 12282"), None),
        (format!("{gpu}, 600, 12282"), None),
        (String::new(), None),
    ];
    for (row, expected) in cases {
        ensure!(
            policy::parse_device_memory(&row, &device).ok() == expected,
            "Unexpected outcome for a device memory CSV fixture"
        );
    }

    let mut native = json!({"session_id":1,"child_spawned":true,"child_reaped":true,
        "outputs_joined":true,"namespace_cleaned":true,"coordinator_joined":true});
    ensure!(closure(&native)? == 1, "The native closure facts changed");
    native["coordinator_joined"] = json!(false);
    ensure!(
        closure(&native).is_err(),
        "An open coordinator was accepted as closed"
    );
    ensure!(
        closure(&json!({"confirmed_by_windows_job_supervisor":true})).is_err(),
        "A former boolean marker was accepted without closure facts"
    );

    let denied = json!({"status":FAIL});
    let overlap =
        json!({"id":policy::COMPONENT_OVERLAP,"status":NOT_RUN,"reason":"prerequisite failed"});
    let mut usage =
        json!({"id":policy::COMPONENT_MEMORY,"status":NOT_RUN,"reason":"prerequisite failed"});
    validate(&overlap, &usage, &denied, &Value::Null, &Value::Null)?;
    usage["status"] = json!(STATUS_PASSED);
    ensure!(
        validate(&overlap, &usage, &denied, &Value::Null, &Value::Null).is_err(),
        "An unobserved device sample was accepted as passed"
    );
    Ok(())
}
