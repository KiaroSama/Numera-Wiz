//! Observe the prepared HEVC Main 8-bit export on the physical packaged owner route.
use super::{
    CASES, FRAMES, HEIGHT, PathKind, WIDTH, decode, hevc_cpu_control, identity, path_text,
};
use crate::{
    application_lifecycle::owner::Owner,
    application_nvenc::{Route, owner_proof},
    compute::{owner_outcome, string},
    owner_case_inputs::{COMPACT_PRODUCT_SUMMARY, CPU_TICKS, hevc_main8_review as prepared},
    windows::{hash_bytes, hash_file},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    avc_export::{Encode, HevcProfile, NvencProfile},
    capabilities::Observation,
    preview::nvdec::valid_sha256,
    views::{JobView, PlanReview},
};
use nw_platform::security::{private_directory, write_private};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

const REPORT: &str = "owner-application-hevc-main8-nvenc-observation.json";
const MAX_REPORT: usize = 16 * 1024;
const OUTPUT_LIMIT: u64 = 1024 * 1024;
const LUMA: usize = WIDTH * HEIGHT;
const CHROMA: usize = LUMA / 4;
const FRAME_BYTES: usize = LUMA + CHROMA * 2;
const MSE_MILLI_LIMIT: [u64; 3] = [36_000, 48_000, 48_000];
const MAX_SAMPLE_ERROR: u8 = 68;

fn pending<'a>(inputs: &'a Value, corpus: &'a Value) -> Result<Option<(&'a Value, &'a Value)>> {
    let summary = &inputs["product_plan_preparation"];
    let mut selected = summary["prepared_cases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["id"] == prepared::CASE);
    let matched = match (corpus.get(prepared::PRODUCT_EPOCH), selected.next()) {
        (None, None) => return Ok(None),
        (Some(epoch), Some(row)) if epoch == prepared::PRODUCT_VERSION => row,
        _ => anyhow::bail!("Prepared HEVC Main case and protected corpus differ"),
    };
    ensure!(
        selected.next().is_none()
            && valid_sha256(string(matched, "input_sha256")?)
            && inputs["release_qualified"] == false,
        "Malformed protected HEVC Main device-bound input"
    );
    let version = summary.get("schema_version").map_or(Some(1), Value::as_u64);
    if version == Some(1) {
        ensure!(
            matched["scope"] == "packaged_application" && matched["status"] == "owner_run_pending",
            "Historical HEVC Main input has an invalid prepared scope"
        );
        return Ok(None);
    }
    ensure!(
        version == Some(COMPACT_PRODUCT_SUMMARY)
            && matched.as_object().is_some_and(|fields| fields.len() == 2)
            && summary["case_status"] == "owner_run_pending"
            && summary["case_scope"] == "packaged_application",
        "Malformed compact HEVC Main device-bound input"
    );
    let proof = corpus
        .get(prepared::CORPUS_FIELD)
        .context("Missing protected HEVC Main CPU oracle")?;
    Ok(Some((matched, proof)))
}

fn reviewed_argv(args: &[String], recipe: &Value) -> Result<bool> {
    let pairs: Vec<[String; 2]> =
        serde_json::from_value(recipe["reviewed_argument_pairs"].clone())?;
    Ok(args.len() <= 150
        && args.iter().all(|arg| arg.len() <= 512)
        && args.iter().filter(|arg| arg.as_str() == "-xerror").count() == 1
        && args
            .iter()
            .rev()
            .take(3)
            .map(String::as_str)
            .eq(["@owned_staging@", "matroska", "-f"])
        && pairs.iter().all(|pair| {
            let mut found = args.windows(2).filter(|args| args[0] == pair[0]);
            if pair[0] == "-f" {
                return args.windows(2).any(|args| args == pair);
            }
            found.next().is_some_and(|args| args == pair) && found.next().is_none()
        })
        && args.windows(2).any(|pair| pair == ["-map", "0:0"])
        && args
            .windows(2)
            .any(|pair| pair == ["-fps_mode:v", "passthrough"])
        && args
            .windows(2)
            .any(|pair| pair == ["-enc_time_base:v", "1/1000"])
        && args.iter().all(|arg| arg != "libx265" && arg != "libx264"))
}

fn matches_native(reviewed: &[String], actual: &[String], work: &Path) -> bool {
    owner_proof::owned_payload(actual, work).is_some_and(|payload| {
        reviewed.len() == actual.len()
            && reviewed.iter().zip(actual).all(|(before, after)| {
                if before == "@owned_staging@" {
                    payload == Path::new(after)
                } else {
                    before == after
                }
            })
    })
}

async fn approved_export(
    route: &Route<'_>,
    owner: &Owner<'_>,
    state: &Path,
    work: &Path,
    output: &Path,
) -> Result<(Value, (u64, String))> {
    let scope = owner
        .required(&["access", "replay-scope", "create", "--json"])
        .await?;
    let scope = string(&scope, "replay_scope")?;
    let admitted = owner
        .required(&[
            "assets",
            "register",
            path_text(route.fixture)?,
            "--replay-scope",
            scope,
            "--idempotency-key",
            "hevc-main8-owner-source",
        ])
        .await?;
    let asset = string(&admitted, "id")?;
    ensure!(
        admitted["identity"]["sha256"] == route.fixture_sha256,
        "HEVC owner registered different bytes"
    );
    let recipe = prepared::recipe();
    let mut settings = recipe["settings"].clone();
    settings["compute"]["device"] = json!(route.device.device.as_str());
    let settings = serde_json::to_value(serde_json::from_value::<Encode>(settings)?)?;
    let request = json!({"asset_id":asset,"output":path_text(output)?,"settings":settings});
    let request_file = work.join("hevc-main8-request.json");
    write_private(&request_file, &serde_json::to_vec(&request)?, false)?;
    let (planned, _) = owner
        .call_query(
            &["media", "encode", "--file", path_text(&request_file)?],
            30,
        )
        .await?;
    let planned = planned
        .result
        .context("Missing retained HEVC Main review")?;
    let (review, _) = owner
        .call_query(&["plans", "inspect", string(&planned, "id")?], 15)
        .await?;
    let review: PlanReview =
        serde_json::from_value(review.result.context("Missing exact HEVC Main plan")?)?;
    let argv = review
        .argv_template
        .as_deref()
        .context("Missing HEVC Main reviewed argv")?;
    let actual = review
        .avc_export
        .as_ref()
        .context("Missing typed HEVC Main settings")?;
    ensure!(
        review.schema_version == 2
            && planned["id"] == review.id
            && planned["hash"] == review.hash
            && valid_sha256(&review.hash)
            && review.source.id == asset
            && review.source_sha256 == route.fixture_sha256
            && review.output_path.as_deref() == Some(path_text(output)?)
            && review.nvidia_binding.as_ref() == Some(&route.device)
            && review.ffmpeg.sha256 == route.ffmpeg_sha256
            && review.ffprobe.sha256 == route.ffprobe_sha256
            && actual.nvenc_profile() == Some(NvencProfile::HevcMainNvencCqp18)
            && serde_json::to_value(actual)? == settings
            && reviewed_argv(argv, &recipe)?,
        "Retained HEVC Main plan differs from the protected typed recipe and selected device"
    );
    let approval = owner_proof::submit(owner, &review, scope, "hevc-main8-owner-approved").await?;
    let id = approval.job_id.as_str();
    let (finished, _) = owner
        .call_query(&["jobs", "wait", id, "--timeout-seconds", "45"], 55)
        .await?;
    let job: JobView =
        serde_json::from_value(finished.result.context("Missing settled HEVC Main job")?)?;
    let (stage, closure) = owner_proof::settled_stage(route, state, &review, &job, id)?;
    ensure!(
        matches_native(argv, stage, work),
        "The actual HEVC Main native stage changed the reviewed recipe"
    );
    let output_identity =
        owner_proof::artifact(owner, id, &review, &job, output, OUTPUT_LIMIT).await?;
    Ok((
        json!({
            "plan_sha256":review.hash,"plan_id":review.id,"reviewed_argv_sha256":hash_bytes(&serde_json::to_vec(argv)?),
            "native_argv_sha256":hash_bytes(&serde_json::to_vec(stage)?),"bound_device_sha256":hash_bytes(&serde_json::to_vec(&route.device)?),
            "job_id":id,"approval_receipt_id":approval.receipt_id,"original_approval_response_sha256":approval.response_sha256,
            "replay_verified":true,"native_closure":closure,"published_artifact_verified":true,
        }),
        output_identity,
    ))
}

fn measure(reference: &[u8], actual: &[u8]) -> Result<Value> {
    ensure!(
        reference.len() == FRAME_BYTES * FRAMES && reference.len() == actual.len(),
        "HEVC Main requires all six complete decoded 8-bit planes"
    );
    let mut observed = Vec::with_capacity(FRAMES);
    for (expected, observed_frame) in reference
        .as_chunks::<FRAME_BYTES>()
        .0
        .iter()
        .zip(actual.as_chunks::<FRAME_BYTES>().0)
    {
        let mut measurements = Vec::with_capacity(3);
        for ((plane, offset, count), limit) in [
            ("y", 0, LUMA),
            ("cb", LUMA, CHROMA),
            ("cr", LUMA + CHROMA, CHROMA),
        ]
        .into_iter()
        .zip(MSE_MILLI_LIMIT)
        {
            let range = offset..offset + count;
            let (sum, peak) = expected[range.clone()]
                .iter()
                .zip(&observed_frame[range])
                .fold((0u64, 0u8), |(sum, peak), (reference, actual)| {
                    let d = reference.abs_diff(*actual);
                    (sum + u64::from(d).pow(2), peak.max(d))
                });
            let mse = (sum * 1000).div_ceil(count as u64);
            ensure!(
                mse <= limit && peak <= MAX_SAMPLE_ERROR,
                "HEVC Main decoded plane exceeds the fixed lossy evidence bounds"
            );
            measurements
                .push(json!({"plane":plane,"samples":count,"mse_milli":mse,"peak_error":peak}));
        }
        observed.push(measurements);
    }
    Ok(json!(observed))
}

async fn observe(route: &Route<'_>, fixture_record: &Value, corpus: &Value) -> Result<Value> {
    let work = private_directory(&route.output.join("hevc-main8-owner-work"))?;
    let state = work.join("active-owner");
    let output = work.join("hevc-main8.mkv");
    let ffmpeg = route.bin.join("ffmpeg.exe");
    let ffprobe = route.bin.join("ffprobe.exe");
    let app_sha = hex::encode(route.application_sha256);
    let check = || -> Result<()> {
        ensure!(
            hash_file(route.app)?.1 == app_sha
                && identity(route.fixture)? == fixture_record["encoded"]
                && fixture_record["encoded"]["sha256"] == route.fixture_sha256
                && hash_file(&ffmpeg)?.1 == route.ffmpeg_sha256
                && hash_file(&ffprobe)?.1 == route.ffprobe_sha256,
            "The packaged HEVC observer input or executable changed"
        );
        Ok(())
    };
    check()?;
    hevc_cpu_control::check_clock(&ffprobe, route.fixture, &CASES[0], HevcProfile::Main).await?;
    let original = decode(&ffmpeg, &CASES[0], route.fixture, PathKind::Cpu).await?;
    let reference = hevc_cpu_control::reflected_planar(&original, &CASES[0])?;
    let reference_sha = hash_bytes(&reference);
    ensure!(
        hash_bytes(&original) == fixture_record["cpu_reference_sha256"]
            && corpus["source"]["cpu_decoded_sha256"] == fixture_record["cpu_reference_sha256"]
            && corpus["source"]["encoded_sha256"] == route.fixture_sha256
            && reference_sha == corpus["output"]["reflected_source_sha256"]
            && reference_sha == corpus["output"]["cpu_decoded_sha256"]
            && measure(&reference, &original).is_err(),
        "Independent CPU reflection differs from the protected HEVC comparison recipe"
    );
    let (execution, closed) = owner_outcome(route.app, route.application_sha256, &state, async {
        let owner = Owner::open(route.app, &app_sha, &state)?;
        tokio::time::timeout(
            Duration::from_secs(136),
            approved_export(route, &owner, &state, &work, &output),
        )
        .await
        .context("The owner HEVC Main approval and execution exceeded its bound")?
    })
    .await?;
    let (execution, encoded) = execution?;
    let application_closure = owner_proof::owner_closed(&closed)?;
    let stream =
        hevc_cpu_control::check_clock(&ffprobe, &output, &CASES[1], HevcProfile::Main).await?;
    let observed = decode(&ffmpeg, &CASES[1], &output, PathKind::Cpu).await?;
    let measurements = measure(&reference, &observed)?;
    check()?;
    ensure!(
        hash_file(&output)? == encoded,
        "The published HEVC Main output changed during readback"
    );
    Ok(json!({
        "status":"supported_and_passed","canonical_route":"media.encode","clock":{"time_base":"1/1000","ticks_ms":CPU_TICKS},
        "application_owner_closure":application_closure,"execution":execution,
        "output":{"bytes":encoded.0,"sha256":encoded.1,"decoded_sha256":hash_bytes(&observed),"stream":stream},
        "independent_hevc_mirror":{"cpu_reference_sha256":reference_sha,
            "plane_mse_milli_limit":MSE_MILLI_LIMIT,"max_sample_error":MAX_SAMPLE_ERROR,"frames":measurements},
        "observed_profile":"hevc_main_nvenc_cqp18","reviewed_upload":"nv12","rate_control":"cqp18",
    }))
}

pub(crate) async fn record(
    route: &Route<'_>,
    prerequisite: Observation,
    bundle: &Value,
    inputs: &Value,
    family: &Value,
) -> Result<()> {
    let fixtures = route
        .fixture
        .parent()
        .context("Missing protected HEVC fixture directory")?;
    let corpus = owner_proof::verified_document(
        &fixtures.join("decode-fixtures.json"),
        &bundle["decode_fixtures_sha256"],
        128 * 1024,
    )?;
    let Some((case, prepared)) = pending(inputs, &corpus)? else {
        return Ok(());
    };
    self_check()?;
    let parent = owner_proof::verify_parent(route, bundle, family)?;
    let mut rows = corpus["fixtures"]
        .as_array()
        .context("Missing protected decode fixture inventory")?
        .iter()
        .filter(|row| row["id"] == CASES[0].id);
    let fixture = rows.next().context("Missing protected H.264 source")?;
    ensure!(rows.next().is_none(), "Repeated protected H.264 source");
    let observed = if prerequisite == Observation::Exercised {
        observe(route, fixture, prepared).await.unwrap_or_else(|_| json!({
            "status":"supported_but_failed","reason":"The exact HEVC Main owner approval, closure or independent readback did not pass",
        }))
    } else {
        json!({"status":"not_run","reason":"The HEVC NVENC prerequisite did not pass"})
    };
    let final_parent = owner_proof::verify_parent(route, bundle, family)?;
    ensure!(
        parent.invocation == final_parent.invocation
            && parent.device_sha256 == final_parent.device_sha256,
        "The original private owner receipt or device changed during observation"
    );
    let report = json!({
        "schema_version":1,"case_id":prepared::CASE,"scope":"owner_packaged_hevc_main8_nvenc_observation",
        "identity":family,"invocation_id":parent.invocation,"device_sha256":parent.device_sha256,
        "device_policy_sha256":bundle["device_policy_sha256"],"fixture_sha256":route.fixture_sha256,
        "owner_case_inputs_sha256":bundle["owner_case_inputs_sha256"],"case_input_sha256":case["input_sha256"],
        "corpus_sha256":bundle["decode_fixtures_sha256"],"prepared_cpu_oracle_sha256":hash_bytes(&serde_json::to_vec(prepared)?),
        "ffmpeg_sha256":route.ffmpeg_sha256,"ffprobe_sha256":route.ffprobe_sha256,
        "recorded_epoch_seconds":nw_platform::epoch_seconds(),"observation":observed,"release_qualified":false,
    });
    let mut bytes = serde_json::to_vec_pretty(&report)?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() <= MAX_REPORT,
        "Physical HEVC Main evidence exceeds its fixed report size"
    );
    write_private(&route.output.join(REPORT), &bytes, false)?;
    Ok(())
}

fn self_check() -> Result<()> {
    ensure!(
        pending(&json!({}), &json!({}))?.is_none(),
        "Historical evidence acquired a HEVC Main case"
    );
    let summary = json!({"release_qualified":false,"product_plan_preparation":{
        "schema_version":COMPACT_PRODUCT_SUMMARY,"case_status":"owner_run_pending","case_scope":"packaged_application",
        "prepared_cases":[{"id":prepared::CASE,"input_sha256":"a".repeat(64)}]}});
    let corpus =
        json!({(prepared::PRODUCT_EPOCH):prepared::PRODUCT_VERSION, (prepared::CORPUS_FIELD):{}});
    ensure!(
        pending(&summary, &corpus)?.is_some() && pending(&summary, &json!({})).is_err(),
        "HEVC Main evidence must retain the protected input and corpus together"
    );
    let expanded = json!({"release_qualified":false,"product_plan_preparation":{
        "prepared_cases":[{"id":prepared::CASE,"input_sha256":"a".repeat(64),
            "scope":"packaged_application","status":"owner_run_pending"}]}});
    ensure!(
        pending(&expanded, &corpus)?.is_none(),
        "Historical expanded HEVC Main evidence acquired an owner observation"
    );
    let pixels = vec![8u8; FRAME_BYTES * FRAMES];
    ensure!(
        measure(&pixels, &pixels)?
            .as_array()
            .is_some_and(|rows| rows.len() == FRAMES)
            && measure(&pixels, &pixels[..FRAME_BYTES]).is_err(),
        "HEVC Main comparison must admit and require exactly six frames"
    );
    let mut changed = pixels.clone();
    changed[LUMA + CHROMA..FRAME_BYTES].fill(48);
    ensure!(
        measure(&pixels, &changed).is_err(),
        "Wrong HEVC chroma plane passed the oracle"
    );
    Ok(())
}
