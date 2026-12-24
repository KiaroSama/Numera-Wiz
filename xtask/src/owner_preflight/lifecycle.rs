//! Authenticate one reviewed packaged lifecycle observation without promotion credit.
use super::{
    Origin, decimal, digest, env_hash, fields, is_hex, observations, read_file, read_json, sha256,
    text,
};
use crate::preflight_contract as policy;
use anyhow::{Context, Result, ensure};
use nw_domain::{
    avc_export::H264Profile, commands::decode_json, execution::NativeNvidiaClosure,
    projects::validate_id,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{env, fs, fs::File, io::Read, path::Path};

const CASE: &str = "application_gpu_concurrency_and_cancel";
const REPORT: &str = "owner-application-nvenc-lifecycle-observation.json";
const CONTENDER: &str = "application-contender-h264-720p.mkv";
const MAX_INPUT: u64 = 62 * 1024 * 1024;
const FRAMES: u64 = 4800;
const MAX_OBSERVATION_MS: u64 = 180_000;
const TRACE_FIELDS: &[&str] = &[
    "long_plan_sha256",
    "short_plan_sha256",
    "roots_distinct",
    "restricted_profile_device_selection_denied",
    "submission_error_code",
    "long_submission",
    "active_before_contention",
    "contender_submission",
    "active_after_contention",
    "contender_outcome",
    "active_before_cancel",
    "cancel_outcome",
    "retry_submission",
    "retry_outcome",
    "elapsed_ms",
    "long_root_terminal_jobs",
    "short_root_terminal_jobs",
];

fn bounded_size(row: &Value, field: &str, min: u64, max: u64) -> Result<u64> {
    row[field]
        .as_u64()
        .filter(|value| (min..=max).contains(value))
        .with_context(|| format!("Invalid lifecycle numeric field {field}"))
}

fn identity<'a>(row: &'a Value, field: &str) -> Result<&'a str> {
    let value = text(row, field, 36)?;
    validate_id(value)?;
    Ok(value)
}

pub(super) fn contender(
    work: &Path,
    owner: &Value,
    ffmpeg: &Value,
    ffprobe: &Value,
) -> Result<(String, String)> {
    let (bundle, _, _) = read_json(
        &work.join("bundle/owner-preflight-manifest.json"),
        16 * 1024,
    )?;
    let folder = work.join("lifecycle-fixture");
    let (manifest, _, manifest_sha) =
        read_json(&folder.join("owner-application-fixtures.json"), 16 * 1024)?;
    fields(
        &manifest,
        &[
            "schema_version",
            "scope",
            "source_sha",
            "candidate_sha256",
            "application_sha256",
            "profile_sha256",
            "hardware_exercised",
            "fixture",
        ],
    )?;
    ensure!(
        manifest_sha == digest(&bundle, "application_fixtures_sha256")?
            && manifest["schema_version"] == 1
            && manifest["hardware_exercised"] == false
            && manifest["scope"] == "hosted_cpu_prepared_packaged_nvenc_contender"
            && [
                "source_sha",
                "candidate_sha256",
                "application_sha256",
                "profile_sha256"
            ]
            .into_iter()
            .all(|key| manifest[key] == owner[key]),
        "The long fixture manifest does not identify the protected candidate"
    );
    let fixture = &manifest["fixture"];
    fields(
        fixture,
        &[
            "id",
            "filename",
            "encoded",
            "recipe_sha256",
            "ffmpeg_sha256",
            "ffprobe_sha256",
            "stream",
            "clock",
        ],
    )?;
    digest(fixture, "recipe_sha256")?;
    ensure!(
        fixture["id"] == "application_nvenc_contender_h264_720p"
            && fixture["filename"] == CONTENDER
            && fixture["ffmpeg_sha256"] == *ffmpeg
            && fixture["ffprobe_sha256"] == *ffprobe
            && fixture["stream"]
                == json!({"index":0,"codec_type":"video","codec_name":"h264","width":1280,
            "height":720,"pix_fmt":"yuv420p","color_range":"tv","color_space":"bt709",
            "color_transfer":"bt709","color_primaries":"bt709","r_frame_rate":"24/1","time_base":"1/1000","start_pts":0}),
        "The long fixture stream does not match the protected H.264 input contract"
    );
    let mut pts = String::new();
    for frame in 0..FRAMES {
        pts.push_str(&((frame * 1000 + 12) / 24).to_string());
        pts.push('\n');
    }
    ensure!(
        fixture["clock"]
            == json!({"packet_count":FRAMES,"first_pts":0,"last_pts":199958,
        "time_base":"1/1000","packet_pts_sha256":sha256(pts.as_bytes())}),
        "The protected contender does not use the exact reviewed clock"
    );
    let path = folder.join(CONTENDER);
    ensure!(
        fs::symlink_metadata(&path)?.is_file(),
        "Expected ordinary contender media"
    );
    fields(&fixture["encoded"], &["bytes", "sha256"])?;
    let declared = bounded_size(&fixture["encoded"], "bytes", 1, MAX_INPUT)?;
    let mut hasher = Sha256::new();
    let mut reader = File::open(path)?.take(MAX_INPUT + 1);
    let mut buf = [0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        bytes += n as u64;
    }
    let fixture_sha = hex::encode(hasher.finalize());
    ensure!(
        bytes == declared && fixture_sha == digest(&fixture["encoded"], "sha256")?,
        "The contender media differs from the protected manifest"
    );
    Ok((manifest_sha, fixture_sha))
}

struct Progress {
    frames: u64,
    elapsed_ms: u64,
}

fn progress(value: &Value) -> Result<Progress> {
    fields(value, &["frames", "elapsed_ms", "process_progress_ended"])?;
    ensure!(
        value["process_progress_ended"].as_bool() == Some(false),
        "The lifecycle sample does not show an active encode"
    );
    Ok(Progress {
        frames: bounded_size(value, "frames", 1, FRAMES - 1)?,
        elapsed_ms: bounded_size(value, "elapsed_ms", 0, MAX_OBSERVATION_MS)?,
    })
}

fn same_session(value: &Value, job: &str, plan: &str, cancelled: bool) -> Result<()> {
    let closed: NativeNvidiaClosure = serde_json::from_value(value.clone())?;
    ensure!(
        closed.job_id == job
            && closed.plan_sha256 == plan
            && closed.active_processes == 0
            && closed.outputs_joined
            && closed.coordinator_joined
            && closed.reservation_released
            && closed.native_cancellation == cancelled,
        "The exact native Job reservation did not prove closure"
    );
    Ok(())
}

fn verified_output(value: &Value, short_sha: &str, short_plan: &str) -> Result<()> {
    fields(
        value,
        &[
            "status",
            "fixture_sha256",
            "canonical_route",
            "reviewed_profile",
            "plan_sha256",
            "tested_settings",
            "output",
            "independent_mirror_oracle",
        ],
    )?;
    ensure!(
        value["status"] == "supported_and_passed"
            && value["fixture_sha256"] == short_sha
            && value["canonical_route"] == "media.encode"
            && value["reviewed_profile"] == "h264_nvenc_cqp18"
            && value["plan_sha256"] == short_plan
            && value["tested_settings"]
                == json!({"compute":"gpu_required","stages":["encode"],"cpu_filter":"hflip",
            "profile":"h264_nvenc_cqp18","container":"matroska","audio":"drop"}),
        "Re-admission verification differs from the reviewed packaged encode profile"
    );
    let output = &value["output"];
    fields(output, &["bytes", "sha256", "stream", "decoded_sha256"])?;
    bounded_size(output, "bytes", 1, MAX_INPUT)?;
    digest(output, "sha256")?;
    digest(output, "decoded_sha256")?;
    observations::stream(&output["stream"], "h264", 8, policy::FRAMES)?;
    ensure!(
        H264Profile::from_probe(&output["stream"]["profile"]) == Some(H264Profile::High),
        "The re-admitted H.264 profile differs"
    );
    let mirror = &value["independent_mirror_oracle"];
    fields(mirror, &["max_frame_mse", "max_sample_error", "frames"])?;
    let frames = mirror["frames"]
        .as_array()
        .context("Missing independent decoded mirror samples")?;
    ensure!(
        mirror["max_frame_mse"] == policy::MAX_FRAME_MSE
            && mirror["max_sample_error"] == policy::MAX_SAMPLE_ERROR
            && frames.len() == policy::FRAMES,
        "The source-owned mirror comparison limits differ"
    );
    observations::mirror_frames(frames)
}

fn require_pass(value: &Value, short_sha: &str) -> Result<Value> {
    fields(
        value,
        &["status", "evidence", "both_owner_job_trees_closed"],
    )?;
    ensure!(
        value["both_owner_job_trees_closed"] == true,
        "Both packaged owner Jobs must close"
    );
    let trace = &value["evidence"];
    let scopes = TRACE_FIELDS
        .iter()
        .copied()
        .filter(|field| *field != "submission_error_code")
        .collect::<Vec<_>>();
    fields(trace, &scopes)?;
    ensure!(
        trace["roots_distinct"] == true
            && trace["restricted_profile_device_selection_denied"] == true
            && trace["contender_outcome"]
                == json!({"state":"failed","error_code":"GPU_DEVICE_BUSY","retryable":true,"published":false}),
        "Missing protected cross-root busy and restricted principal observations"
    );
    let long = digest(trace, "long_plan_sha256")?;
    let short = digest(trace, "short_plan_sha256")?;
    let before = progress(&trace["active_before_contention"])?;
    let after = progress(&trace["active_after_contention"])?;
    let cancel = progress(&trace["active_before_cancel"])?;
    let elapsed = bounded_size(trace, "elapsed_ms", 1, MAX_OBSERVATION_MS)?;
    ensure!(
        long != short
            && before.frames < after.frames
            && after.frames <= cancel.frames
            && before.elapsed_ms <= after.elapsed_ms
            && after.elapsed_ms <= cancel.elapsed_ms
            && cancel.elapsed_ms <= elapsed,
        "The contention was not bracketed by advancing live native encode progress"
    );
    let first = &trace["long_submission"];
    let busy = &trace["contender_submission"];
    let retry = &trace["retry_submission"];
    fields(first, &["job_id", "receipt_id"])?;
    fields(busy, &["job_id", "receipt_id"])?;
    fields(retry, &["job_id", "receipt_id", "busy_replay_preserved"])?;
    let ids = [
        identity(first, "job_id")?,
        identity(busy, "job_id")?,
        identity(retry, "job_id")?,
    ];
    let cancelled = &trace["cancel_outcome"];
    fields(
        cancelled,
        &[
            "state",
            "error_code",
            "published",
            "cancellation_receipt_id",
            "native_closure",
        ],
    )?;
    let receipts = [
        identity(first, "receipt_id")?,
        identity(busy, "receipt_id")?,
        identity(retry, "receipt_id")?,
        identity(cancelled, "cancellation_receipt_id")?,
    ];
    ensure!(
        all_distinct(&ids)
            && all_distinct(&receipts)
            && retry["busy_replay_preserved"] == true
            && cancelled["state"] == "cancelled"
            && cancelled["error_code"] == "CANCELLED"
            && cancelled["published"] == false,
        "The accepted jobs or their durable cancellation/replay receipts differ"
    );
    same_session(&cancelled["native_closure"], ids[0], long, true)?;
    let result = &trace["retry_outcome"];
    fields(
        result,
        &["native_closure", "verification", "success_replay_preserved"],
    )?;
    ensure!(
        result["success_replay_preserved"] == true,
        "Re-admission replay changed the successful receipt"
    );
    same_session(&result["native_closure"], ids[2], short, false)?;
    verified_output(&result["verification"], short_sha, short)?;
    let cancelled_job =
        json!({"job_id":ids[0],"state":"cancelled","error_code":"CANCELLED","published":false});
    let busy_job =
        json!({"job_id":ids[1],"state":"failed","error_code":"GPU_DEVICE_BUSY","published":false});
    let retry_job = json!({"job_id":ids[2],"state":"succeeded","error_code":null,"published":true});
    ensure!(
        trace["long_root_terminal_jobs"] == json!([cancelled_job])
            && (trace["short_root_terminal_jobs"] == json!([busy_job, retry_job])
                || trace["short_root_terminal_jobs"] == json!([retry_job, busy_job])),
        "The fixture roots have unexpected retained terminal jobs"
    );
    Ok(
        json!({"status":"supported_and_passed","long_plan_sha256":long,"short_plan_sha256":short,
        "job_ids":ids,"accepted_and_cancel_receipt_ids":receipts,"elapsed_ms":elapsed,
        "verified_output_sha256":result["verification"]["output"]["sha256"]}),
    )
}

fn all_distinct(ids: &[&str]) -> bool {
    ids.iter()
        .enumerate()
        .all(|(index, value)| !ids[..index].contains(value))
}

fn observation(value: &Value, short_sha: &str) -> Result<Value> {
    let status = text(value, "status", 32)?;
    if status == "supported_and_passed" {
        return require_pass(value, short_sha);
    }
    let reason = text(value, "reason", 192)?;
    ensure!(
        match status {
            "not_run" => [
                "Product GPU submission is unavailable",
                "No active packaged encode window was observed",
                "The first encode completed before contention could be bracketed",
                "No new active frame progress bracketed the contention",
                "The first encode completed before cancellation could be issued",
                "Cancellation did not reach the active job before publication",
                "The encode completed before cancellation settled",
                "The H.264 NVENC prerequisite did not pass"
            ]
            .contains(&reason),
            "supported_but_failed" => [
                "Could not settle and observe both packaged owner roots",
                "Packaged contention, cancellation, re-admission or verification failed"
            ]
            .contains(&reason),
            _ => false,
        },
        "Unexpected source-owned lifecycle outcome"
    );
    if value.get("evidence").is_some() {
        fields(
            value,
            &[
                "status",
                "reason",
                "evidence",
                "both_owner_job_trees_closed",
            ],
        )?;
        let trace = &value["evidence"];
        ensure!(
            value["both_owner_job_trees_closed"] == true
                && trace.as_object().is_some_and(|object| object
                    .keys()
                    .all(|key| TRACE_FIELDS.contains(&key.as_str()))),
            "Invalid bounded partial lifecycle trace"
        );
        if reason == "Product GPU submission is unavailable" {
            ensure!(
                trace["submission_error_code"] == "GPU_ROUTE_UNAVAILABLE"
                    && trace["long_root_terminal_jobs"] == json!([])
                    && trace["short_root_terminal_jobs"] == json!([]),
                "Guarded lifecycle falsely retained an accepted GPU attempt"
            );
        }
    } else {
        fields(value, &["status", "reason"])?;
        ensure!(
            [
                "The H.264 NVENC prerequisite did not pass",
                "Could not settle and observe both packaged owner roots"
            ]
            .contains(&reason),
            "The skipped hardware route omitted required partial evidence"
        );
    }
    Ok(json!({"status":status,"reason":reason}))
}

pub(super) fn optional_import(
    work: &Path,
    origin: &Origin,
    preflight: &Value,
) -> Result<Option<Value>> {
    let expected = env::var("OWNER_LIFECYCLE_SHA256").unwrap_or_default();
    if expected.is_empty() {
        return Ok(None);
    }
    ensure!(
        is_hex(&expected, 64),
        "A pinned lifecycle report SHA-256 is required"
    );
    let fixture_artifact = decimal("LIFECYCLE_FIXTURE_ARTIFACT_ID")?;
    let producer_job = decimal("LIFECYCLE_BUNDLE_JOB_ID")?;
    let fixture_archive_sha = env_hash("LIFECYCLE_FIXTURE_SHA256", 64)?;
    ensure!(
        fixture_artifact != origin.bundle_artifact,
        "The separate contender archive reused the bundle ID"
    );
    let report_bytes = read_file(&work.join("receipt").join(REPORT), 32 * 1024)?;
    let report_sha = sha256(&report_bytes);
    ensure!(
        report_sha == expected,
        "The reviewed lifecycle report bytes differ from the pinned SHA-256"
    );
    let report = decode_json(&report_bytes).context("Invalid reviewed lifecycle JSON")?;
    fields(
        &report,
        &[
            "schema_version",
            "scope",
            "case_id",
            "source_sha",
            "candidate_sha256",
            "owner_preflight_receipt_sha256",
            "owner_preflight_report_sha256",
            "bundle_manifest_sha256",
            "application_sha256",
            "profile_sha256",
            "harness_sha256",
            "fixtures_sha256",
            "short_fixture_sha256",
            "contender_manifest_sha256",
            "contender_sha256",
            "device_sha256",
            "device_policy_sha256",
            "ffmpeg_sha256",
            "ffprobe_sha256",
            "recorded_epoch_seconds",
            "observation",
            "qualifies_release",
        ],
    )?;
    ensure!(
        report["schema_version"] == 1
            && report["qualifies_release"] == false
            && report["scope"] == "packaged_application_nvenc_lifecycle_observation"
            && report["case_id"] == CASE
            && [
                "source_sha",
                "candidate_sha256",
                "bundle_manifest_sha256",
                "application_sha256",
                "profile_sha256",
                "harness_sha256",
                "device_sha256",
                "device_policy_sha256"
            ]
            .into_iter()
            .all(|key| report[key] == preflight[key])
            && report["fixtures_sha256"] == preflight["decode_fixtures_sha256"]
            && report["owner_preflight_receipt_sha256"] == preflight["owner_receipt_sha256"]
            && report["owner_preflight_report_sha256"] == preflight["owner_report_sha256"],
        "The reviewed lifecycle report differs from its exact protected preflight family"
    );
    let (owner, _, _) = read_json(&work.join("receipt/owner-preflight.json"), 256 * 1024)?;
    let ffmpeg = &owner["ffmpeg"]["sha256"];
    let ffprobe = &owner["ffprobe"]["sha256"];
    ensure!(
        report["ffmpeg_sha256"] == *ffmpeg && report["ffprobe_sha256"] == *ffprobe,
        "The lifecycle media tools differ from the package"
    );
    let (short_manifest, _, _) = read_json(
        &work.join("bundle/fixtures/decode-fixtures.json"),
        128 * 1024,
    )?;
    let short = &short_manifest["fixtures"][0];
    let short_sha = digest(&short["encoded"], "sha256")?;
    let (contender_manifest, contender_sha) = contender(work, preflight, ffmpeg, ffprobe)?;
    ensure!(
        short["id"] == "h264_8bit"
            && report["short_fixture_sha256"] == short_sha
            && report["contender_manifest_sha256"] == contender_manifest
            && report["contender_sha256"] == contender_sha,
        "The lifecycle observation did not use the verified short and long inputs"
    );
    let epoch = bounded_size(&report, "recorded_epoch_seconds", 1, u64::MAX)?;
    let preflight_epoch = bounded_size(preflight, "recorded_epoch_seconds", 1, u64::MAX)?;
    ensure!(
        (preflight_epoch..=preflight_epoch.saturating_add(60)).contains(&epoch),
        "The lifecycle and preflight reports were not recorded together"
    );
    let observed = observation(&report["observation"], short_sha)?;
    Ok(Some(json!({
        "schema_version":1,"scope":"verified_packaged_lifecycle_observation","case_id":CASE,"release_qualified":false,
        "source_sha":origin.source,"candidate_sha256":preflight["candidate_sha256"],
        "candidate_run_id":origin.candidate_run,"candidate_manifest_artifact_id":origin.candidate_artifact,
        "bundle_run_id":origin.bundle_run,"bundle_run_attempt":origin.bundle_attempt,"bundle_job_id":producer_job,
        "bundle_artifact_id":origin.bundle_artifact,"bundle_archive_sha256":origin.bundle_archive_sha256,
        "bundle_manifest_sha256":preflight["bundle_manifest_sha256"],"fixture_artifact_id":fixture_artifact,
        "fixture_archive_sha256":fixture_archive_sha,"contender_manifest_sha256":contender_manifest,"contender_sha256":contender_sha,
        "application_sha256":preflight["application_sha256"],"profile_sha256":preflight["profile_sha256"],
        "harness_sha256":preflight["harness_sha256"],"ffmpeg_sha256":ffmpeg,"ffprobe_sha256":ffprobe,
        "decode_fixtures_sha256":preflight["decode_fixtures_sha256"],"short_fixture_sha256":short_sha,
        "device_sha256":preflight["device_sha256"],"device_policy_sha256":preflight["device_policy_sha256"],
        "receipt_commit":origin.receipt_commit,"owner_preflight_receipt_sha256":preflight["owner_receipt_sha256"],
        "owner_preflight_report_sha256":preflight["owner_report_sha256"],"lifecycle_report_sha256":report_sha,
        "import_run_id":decimal("GITHUB_RUN_ID")?,"import_run_attempt":decimal("GITHUB_RUN_ATTEMPT")?,"observation":observed,
    })))
}
