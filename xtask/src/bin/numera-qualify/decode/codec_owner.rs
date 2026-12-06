//! Observe the prepared HEVC and AV1 exports on the physical packaged owner route.
use super::{
    CASES, Case, FRAMES, HEIGHT, PathKind, WIDTH, av1_cpu_control, decode, hevc_cpu_control,
    identity, path_text,
};
use crate::{
    application_lifecycle::owner::Owner,
    application_nvenc::{Route, owner_proof},
    compute::{owner_outcome, string},
    owner_case_inputs::{
        COMPACT_PRODUCT_SUMMARY, CPU_TICKS, av1_review, hevc_main8_review, hevc_main10_review,
    },
    windows::{hash_bytes, hash_file},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    DomainError,
    avc_export::{Encode, HevcProfile, NvencProfile},
    capabilities::Observation,
    preview::nvdec::valid_sha256,
    views::{JobView, PlanReview},
};
use nw_platform::security::{private_directory, write_private};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

const MAX_REPORT: usize = 16 * 1024;
const OUTPUT_LIMIT: u64 = 1024 * 1024;
const LUMA: usize = WIDTH * HEIGHT;
const CHROMA: usize = LUMA / 4;
const HEVC_MSE_MILLI_LIMIT: [u64; 3] = [36_000, 48_000, 48_000];
const AV1_MSE_MILLI_LIMIT: [u64; 3] = [32_000, 40_000, 40_000];
const MAX_SAMPLE_ERROR: u16 = 68;
const AV1_MAX_SAMPLE_ERROR: u16 = 144;
const AV1_SAMPLES_PER_OUTLIER: usize = 1024;

#[derive(Clone, Copy)]
enum Codec {
    Hevc(HevcProfile),
    Av1(av1_review::Control),
}

struct Profile {
    case: &'static str,
    version_field: &'static str,
    version: u64,
    corpus_field: &'static str,
    source: &'static Case,
    output: &'static Case,
    codec: Codec,
    nvenc: NvencProfile,
    upload: &'static str,
    name: &'static str,
}

const PROFILES: [Profile; 4] = [
    Profile {
        case: hevc_main8_review::CASE,
        version_field: hevc_main8_review::PRODUCT_EPOCH,
        version: hevc_main8_review::PRODUCT_VERSION,
        corpus_field: hevc_main8_review::CORPUS_FIELD,
        source: &CASES[0],
        output: &CASES[1],
        codec: Codec::Hevc(HevcProfile::Main),
        nvenc: NvencProfile::HevcMainNvencCqp18,
        upload: "nv12",
        name: "hevc-main8",
    },
    Profile {
        case: hevc_main10_review::CASE,
        version_field: hevc_main10_review::PRODUCT_EPOCH,
        version: hevc_main10_review::PRODUCT_VERSION,
        corpus_field: hevc_main10_review::CORPUS_FIELD,
        source: &CASES[2],
        output: &CASES[2],
        codec: Codec::Hevc(HevcProfile::Main10),
        nvenc: NvencProfile::HevcMain10NvencCqp18,
        upload: "p010le",
        name: "hevc-main10",
    },
    Profile::av1(av1_review::CONTROLS[0], &CASES[3], "av1-main8", "nv12"),
    Profile::av1(av1_review::CONTROLS[1], &CASES[4], "av1-main10", "p010le"),
];

struct Comparison {
    mse: [u64; 3],
    peak: u16,
    outlier_threshold: u16,
    samples_per_outlier: Option<usize>,
}

impl Profile {
    const fn av1(
        control: av1_review::Control,
        picture: &'static Case,
        name: &'static str,
        upload: &'static str,
    ) -> Self {
        Self {
            case: control.case_id,
            version_field: control.product_epoch,
            version: av1_review::PRODUCT_VERSION,
            corpus_field: control.corpus_field,
            source: picture,
            output: picture,
            codec: Codec::Av1(control),
            nvenc: control.encoder_profile,
            upload,
            name,
        }
    }

    fn recipe(&self) -> Value {
        match self.codec {
            Codec::Hevc(HevcProfile::Main) => hevc_main8_review::recipe(),
            Codec::Hevc(HevcProfile::Main10) => hevc_main10_review::recipe(),
            Codec::Av1(control) => av1_review::reviewed_recipe(control),
        }
    }

    async fn check_clock(&self, ffprobe: &Path, input: &Path, case: &Case) -> Result<Value> {
        match self.codec {
            Codec::Hevc(profile) => {
                hevc_cpu_control::check_clock(ffprobe, input, case, profile).await
            }
            Codec::Av1(control) => {
                av1_cpu_control::check_clock(control, ffprobe, input, case).await
            }
        }
    }

    fn comparison(&self) -> Comparison {
        let scale = 1u16 << (self.output.depth - 8);
        let (mse, peak, samples_per_outlier) = match self.codec {
            Codec::Hevc(_) => (HEVC_MSE_MILLI_LIMIT, MAX_SAMPLE_ERROR, None),
            Codec::Av1(_) => (
                AV1_MSE_MILLI_LIMIT,
                AV1_MAX_SAMPLE_ERROR,
                Some(AV1_SAMPLES_PER_OUTLIER),
            ),
        };
        Comparison {
            mse: mse.map(|limit| limit * u64::from(scale).pow(2)),
            peak: peak * scale,
            outlier_threshold: MAX_SAMPLE_ERROR * scale,
            samples_per_outlier,
        }
    }
}

fn pending<'a>(
    profile: &Profile,
    inputs: &'a Value,
    corpus: &'a Value,
) -> Result<Option<(&'a Value, &'a Value)>> {
    let summary = &inputs["product_plan_preparation"];
    let mut selected = summary["prepared_cases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["id"] == profile.case);
    let matched = match (corpus.get(profile.version_field), selected.next()) {
        (None, None) => return Ok(None),
        (Some(epoch), Some(row)) if epoch == profile.version => row,
        _ => anyhow::bail!("Prepared codec case and protected corpus differ"),
    };
    ensure!(
        selected.next().is_none()
            && valid_sha256(string(matched, "input_sha256")?)
            && inputs["release_qualified"] == false,
        "Malformed protected codec device-bound input"
    );
    let version = summary.get("schema_version").map_or(Some(1), Value::as_u64);
    if version == Some(1) {
        ensure!(
            matched["scope"] == "packaged_application" && matched["status"] == "owner_run_pending",
            "Historical codec input has an invalid prepared scope"
        );
        return Ok(None);
    }
    ensure!(
        version == Some(COMPACT_PRODUCT_SUMMARY)
            && matched.as_object().is_some_and(|fields| fields.len() == 2)
            && summary["case_status"] == "owner_run_pending"
            && summary["case_scope"] == "packaged_application",
        "Malformed compact codec device-bound input"
    );
    let proof = corpus
        .get(profile.corpus_field)
        .context("Missing protected codec CPU reference")?;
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
        && args.iter().all(|arg| {
            !matches!(
                arg.as_str(),
                "libx265" | "libx264" | "libsvtav1" | "libaom-av1"
            )
        }))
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
    profile: &Profile,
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
            &format!("{}-owner-source", profile.name),
        ])
        .await?;
    let asset = string(&admitted, "id")?;
    ensure!(
        admitted["identity"]["sha256"] == route.fixture_sha256,
        "The packaged owner registered different codec fixture bytes"
    );
    let recipe = profile.recipe();
    let mut settings = recipe["settings"].clone();
    settings["compute"]["device"] = json!(route.device.device.as_str());
    let settings = serde_json::to_value(serde_json::from_value::<Encode>(settings)?)?;
    let request = json!({"asset_id":asset,"output":path_text(output)?,"settings":settings});
    let request_file = work.join(format!("{}-request.json", profile.name));
    write_private(&request_file, &serde_json::to_vec(&request)?, false)?;
    let (planned, _) = owner
        .call_query(
            &["media", "encode", "--file", path_text(&request_file)?],
            30,
        )
        .await?;
    if let Some(error) = planned.error {
        return Err(error.into());
    }
    let planned = planned
        .result
        .context("Missing retained native encode review")?;
    let (review, _) = owner
        .call_query(&["plans", "inspect", string(&planned, "id")?], 15)
        .await?;
    let review: PlanReview =
        serde_json::from_value(review.result.context("Missing exact native codec plan")?)?;
    let argv = review
        .argv_template
        .as_deref()
        .context("Missing native codec reviewed argv")?;
    let actual = review
        .avc_export
        .as_ref()
        .context("Missing typed native codec settings")?;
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
            && actual.nvenc_profile() == Some(profile.nvenc)
            && serde_json::to_value(actual)? == settings
            && reviewed_argv(argv, &recipe)?,
        "Retained native codec plan differs from the protected typed recipe and selected device"
    );
    let approval = owner_proof::submit(
        owner,
        &review,
        scope,
        &format!("{}-owner-approved", profile.name),
    )
    .await?;
    let id = approval.job_id.as_str();
    let (finished, _) = owner
        .call_query(&["jobs", "wait", id, "--timeout-seconds", "45"], 55)
        .await?;
    let job: JobView = serde_json::from_value(
        finished
            .result
            .context("Missing settled native codec job")?,
    )?;
    let (stage, closure) = owner_proof::settled_stage(route, state, &review, &job, id)?;
    ensure!(
        matches_native(argv, stage, work),
        "The actual native codec stage changed the reviewed recipe"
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

fn plane_errors(
    reference: &[u8],
    actual: &[u8],
    depth: usize,
    threshold: u16,
) -> Result<(u64, u16, usize)> {
    let accumulate = |(sum, peak, outliers): (u64, u16, usize), error: u16| {
        (
            sum + u64::from(error).pow(2),
            peak.max(error),
            outliers + usize::from(error > threshold),
        )
    };
    if depth == 8 {
        return Ok(reference
            .iter()
            .zip(actual)
            .map(|(a, b)| u16::from(a.abs_diff(*b)))
            .fold((0, 0, 0), accumulate));
    }
    reference
        .as_chunks::<2>()
        .0
        .iter()
        .zip(actual.as_chunks::<2>().0)
        .try_fold((0, 0, 0), |errors, (a, b)| {
            let a = u16::from_le_bytes(*a);
            let b = u16::from_le_bytes(*b);
            ensure!(a <= 1023 && b <= 1023, "Decoded sample exceeds 10 bits");
            Ok(accumulate(errors, a.abs_diff(b)))
        })
}

fn uses_native_low_bits(picture: &[u8]) -> bool {
    picture
        .as_chunks::<2>()
        .0
        .iter()
        .any(|sample| sample[0] & 3 != 0)
}

fn measure(profile: &Profile, reference: &[u8], actual: &[u8]) -> Result<Value> {
    ensure!(
        reference.len() == profile.output.byte_count() && reference.len() == actual.len(),
        "The media comparison requires every complete decoded plane"
    );
    let bytes_per_sample = profile.output.depth.div_ceil(8);
    let frame_bytes = (LUMA + CHROMA * 2) * bytes_per_sample;
    // Keep the same error allowance relative to legal code values at either depth.
    let limits = profile.comparison();
    let mut observed = Vec::with_capacity(FRAMES);
    for (expected, observed_frame) in reference
        .chunks_exact(frame_bytes)
        .zip(actual.chunks_exact(frame_bytes))
    {
        let mut measurements = Vec::with_capacity(3);
        for ((plane, offset, count), limit) in [
            ("y", 0, LUMA),
            ("cb", LUMA, CHROMA),
            ("cr", LUMA + CHROMA, CHROMA),
        ]
        .into_iter()
        .zip(limits.mse)
        {
            let range = offset * bytes_per_sample..(offset + count) * bytes_per_sample;
            let (sum, peak, outliers) = plane_errors(
                &expected[range.clone()],
                &observed_frame[range],
                profile.output.depth,
                limits.outlier_threshold,
            )?;
            let mse = (sum * 1000).div_ceil(count as u64);
            ensure!(
                mse <= limit
                    && peak <= limits.peak
                    && limits
                        .samples_per_outlier
                        .is_none_or(|divisor| outliers <= count.div_ceil(divisor)),
                "Decoded plane exceeds its profile's fixed lossy evidence bounds"
            );
            let mut result =
                json!({"plane":plane,"samples":count,"mse_milli":mse,"peak_error":peak});
            if limits.samples_per_outlier.is_some() {
                result["outlier_samples"] = json!(outliers);
            }
            measurements.push(result);
        }
        observed.push(measurements);
    }
    Ok(json!(observed))
}

async fn observe(
    profile: &Profile,
    route: &Route<'_>,
    fixture_record: &Value,
    corpus: &Value,
) -> Result<Value> {
    let work = private_directory(&route.output.join(format!("{}-owner-work", profile.name)))?;
    let state = work.join("active-owner");
    let output = work.join(format!("{}.mkv", profile.name));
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
            "The packaged codec observer input or executable changed"
        );
        Ok(())
    };
    check()?;
    profile
        .check_clock(&ffprobe, route.fixture, profile.source)
        .await?;
    let original = decode(&ffmpeg, profile.source, route.fixture, PathKind::Cpu).await?;
    let reference = hevc_cpu_control::reflected_planar(&original, profile.source)?;
    let reference_sha = hash_bytes(&reference);
    let (expected, independently_decoded) = match profile.codec {
        Codec::Hevc(_) => (
            &corpus["output"]["reflected_source_sha256"],
            &corpus["output"]["cpu_decoded_sha256"],
        ),
        Codec::Av1(_) => (
            &corpus["mirror"]["independent_sha256"],
            &corpus["mirror"]["software_filter_sha256"],
        ),
    };
    ensure!(
        hash_bytes(&original) == fixture_record["cpu_reference_sha256"]
            && corpus["source"]["cpu_decoded_sha256"] == fixture_record["cpu_reference_sha256"]
            && corpus["source"]["encoded_sha256"] == route.fixture_sha256
            && expected.as_str() == Some(reference_sha.as_str())
            && independently_decoded.as_str() == Some(reference_sha.as_str())
            && (profile.source.depth != 10 || uses_native_low_bits(&original))
            && measure(profile, &reference, &original).is_err(),
        "Independent CPU reflection differs from the protected codec comparison recipe"
    );
    let (execution, closed) = owner_outcome(route.app, route.application_sha256, &state, async {
        let owner = Owner::open(route.app, &app_sha, &state)?;
        tokio::time::timeout(
            Duration::from_secs(136),
            approved_export(profile, route, &owner, &state, &work, &output),
        )
        .await
        .context("The native codec approval and execution exceeded its bound")?
    })
    .await?;
    let (execution, encoded) = execution?;
    let application_closure = owner_proof::owner_closed(&closed)?;
    let stream = profile
        .check_clock(&ffprobe, &output, profile.output)
        .await?;
    let observed = decode(&ffmpeg, profile.output, &output, PathKind::Cpu).await?;
    ensure!(
        profile.output.depth != 10 || uses_native_low_bits(&observed),
        "The output lacks the low-bit control for eight-bit expansion"
    );
    let measurements = measure(profile, &reference, &observed)?;
    let limits = profile.comparison();
    check()?;
    ensure!(
        hash_file(&output)? == encoded,
        "The published codec output changed during readback"
    );
    let (mirror_key, rate_control) = match profile.codec {
        Codec::Hevc(_) => ("independent_hevc_mirror", "cqp18"),
        Codec::Av1(_) => ("independent_av1_mirror", "constqp"),
    };
    let mut witness = json!({
        "status":"supported_and_passed","canonical_route":"media.encode","clock":{"time_base":"1/1000","ticks_ms":CPU_TICKS},
        "application_owner_closure":application_closure,"execution":execution,
        "output":{"bytes":encoded.0,"sha256":encoded.1,"decoded_sha256":hash_bytes(&observed),"stream":stream},
        (mirror_key):{"cpu_reference_sha256":reference_sha,
            "plane_mse_milli_limit":limits.mse,"max_sample_error":limits.peak,"frames":measurements},
        "observed_profile":profile.nvenc,"reviewed_upload":profile.upload,"rate_control":rate_control,
    });
    if matches!(profile.codec, Codec::Av1(_)) {
        let native = profile
            .nvenc
            .native_profile()
            .context("The reviewed AV1 profile has no native invocation identity")?;
        witness["reviewed_native_profile_id"] = json!(native.invocation_id().into_owned());
        witness[mirror_key]["outlier_threshold"] = json!(limits.outlier_threshold);
        witness[mirror_key]["samples_per_outlier"] = json!(limits.samples_per_outlier);
    }
    Ok(witness)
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
        .context("Missing protected codec fixture directory")?;
    let corpus = owner_proof::verified_document(
        &fixtures.join("decode-fixtures.json"),
        &bundle["decode_fixtures_sha256"],
        128 * 1024,
    )?;
    for profile in &PROFILES {
        let Some((case, prepared)) = pending(profile, inputs, &corpus)? else {
            continue;
        };
        self_check(profile)?;
        record_profile(
            profile,
            route,
            prerequisite,
            bundle,
            family,
            &corpus,
            (case, prepared),
        )
        .await?;
    }
    Ok(())
}

async fn record_profile(
    profile: &Profile,
    route: &Route<'_>,
    prerequisite: Observation,
    bundle: &Value,
    family: &Value,
    corpus: &Value,
    (case, prepared): (&Value, &Value),
) -> Result<()> {
    let parent = owner_proof::verify_parent(route, bundle, family)?;
    let mut rows = corpus["fixtures"]
        .as_array()
        .context("Missing protected decode fixture inventory")?
        .iter()
        .filter(|row| row["id"] == profile.source.id);
    let fixture = rows.next().context("Missing protected codec case source")?;
    ensure!(
        rows.next().is_none(),
        "Repeated protected codec case source"
    );
    let root = route
        .fixture
        .parent()
        .context("Missing protected codec fixture directory")?;
    let fixture_path = profile.source.path(root);
    let fixture_sha256 = string(&fixture["encoded"], "sha256")?;
    ensure!(
        valid_sha256(fixture_sha256)
            && (!matches!(profile.codec, Codec::Hevc(HevcProfile::Main))
                || (route.fixture == fixture_path.as_path()
                    && route.fixture_sha256 == fixture_sha256)),
        "Protected codec fixture identity differs"
    );
    let route = Route {
        app: route.app,
        application_sha256: route.application_sha256,
        fixture: &fixture_path,
        fixture_sha256,
        output: route.output,
        bin: route.bin,
        ffmpeg_sha256: route.ffmpeg_sha256,
        ffprobe_sha256: route.ffprobe_sha256,
        device: route.device.clone(),
    };
    let observed =
        if prerequisite == Observation::Exercised || matches!(profile.codec, Codec::Av1(_)) {
            observe(profile, &route, fixture, prepared)
                .await
                .unwrap_or_else(|failure| observation_failure(profile, &failure))
        } else {
            json!({"status":"not_run","reason":"The HEVC NVENC prerequisite did not pass"})
        };
    let final_parent = owner_proof::verify_parent(&route, bundle, family)?;
    ensure!(
        parent.invocation == final_parent.invocation
            && parent.device_sha256 == final_parent.device_sha256,
        "The original private owner receipt or device changed during observation"
    );
    let scope = format!(
        "owner_packaged_{}_nvenc_observation",
        profile.name.replace('-', "_")
    );
    let report = json!({
        "schema_version":1,"case_id":profile.case,"scope":scope,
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
        "Physical codec evidence exceeds its fixed report size"
    );
    let report_name = format!("owner-application-{}-nvenc-observation.json", profile.name);
    write_private(&route.output.join(report_name), &bytes, false)?;
    Ok(())
}

fn observation_failure(profile: &Profile, failure: &anyhow::Error) -> Value {
    if matches!(profile.codec, Codec::Av1(_)) {
        if let Some(error) = failure.downcast_ref::<DomainError>()
            && error.code == "GPU_ROUTE_UNAVAILABLE"
        {
            let (status, reason) = if error.field.as_deref() == Some("settings.compute.device") {
                (
                    "unavailable_on_this_device",
                    "The selected AV1 NVIDIA device was unavailable",
                )
            } else {
                (
                    "not_run",
                    "The package did not admit the reviewed AV1 encoder and decoder",
                )
            };
            return json!({"status":status,"reason":reason,"error_code":error.code});
        }
        return json!({
            "status":"supported_but_failed",
            "reason":"The exact AV1 owner approval, closure or independent readback did not pass",
        });
    }
    json!({
        "status":"supported_but_failed",
        "reason":"The exact HEVC Main owner approval, closure or independent readback did not pass",
    })
}

fn self_check(profile: &Profile) -> Result<()> {
    ensure!(
        pending(profile, &json!({}), &json!({}))?.is_none(),
        "Historical evidence acquired a native codec case"
    );
    let summary = json!({"release_qualified":false,"product_plan_preparation":{
        "schema_version":COMPACT_PRODUCT_SUMMARY,"case_status":"owner_run_pending","case_scope":"packaged_application",
        "prepared_cases":[{"id":profile.case,"input_sha256":"a".repeat(64)}]}});
    let corpus = json!({(profile.version_field):profile.version, (profile.corpus_field):{}});
    ensure!(
        pending(profile, &summary, &corpus)?.is_some()
            && pending(profile, &summary, &json!({})).is_err(),
        "Native codec evidence must retain the protected input and corpus together"
    );
    let expanded = json!({"release_qualified":false,"product_plan_preparation":{
        "prepared_cases":[{"id":profile.case,"input_sha256":"a".repeat(64),
            "scope":"packaged_application","status":"owner_run_pending"}]}});
    ensure!(
        pending(profile, &expanded, &corpus)?.is_none(),
        "Historical expanded codec evidence acquired an owner observation"
    );
    let bps = profile.output.depth.div_ceil(8);
    let pixels = [1u8, 2][..bps].repeat(profile.output.byte_count() / bps);
    let frame_bytes = (LUMA + CHROMA * 2) * bps;
    ensure!(
        measure(profile, &pixels, &pixels)?
            .as_array()
            .is_some_and(|rows| rows.len() == FRAMES)
            && measure(profile, &pixels, &pixels[..frame_bytes]).is_err(),
        "The codec comparison requires exactly six frames"
    );
    let mut changed = pixels.clone();
    let cr = &mut changed[(LUMA + CHROMA) * bps..frame_bytes];
    for sample in cr.chunks_exact_mut(bps) {
        sample.copy_from_slice(&[255u8, 3][..bps]);
    }
    ensure!(
        measure(profile, &pixels, &changed).is_err(),
        "Wrong chroma plane passed the comparison"
    );
    if profile.output.depth == 10 {
        ensure!(
            uses_native_low_bits(&pixels) && !uses_native_low_bits(&[0, 2]),
            "The 10-bit sample control differs"
        );
        changed[1] = 4;
        ensure!(
            measure(profile, &pixels, &changed).is_err(),
            "An out-of-range 10-bit sample passed the comparison"
        );
    }
    if matches!(profile.codec, Codec::Av1(_)) {
        let mut sparse = pixels.clone();
        let allowance = CHROMA.div_ceil(AV1_SAMPLES_PER_OUTLIER);
        let start = (LUMA + CHROMA) * bps;
        let changed = if bps == 1 { 101u16 } else { 913u16 }.to_le_bytes();
        for sample in sparse[start..start + allowance * bps].chunks_exact_mut(bps) {
            sample.copy_from_slice(&changed[..bps]);
        }
        ensure!(
            measure(profile, &pixels, &sparse).is_ok(),
            "The allowed sparse AV1 sample control failed"
        );
        sparse[start + allowance * bps..start + (allowance + 1) * bps]
            .copy_from_slice(&changed[..bps]);
        ensure!(
            measure(profile, &pixels, &sparse).is_err(),
            "Excess sparse AV1 samples passed the comparison"
        );
    }
    Ok(())
}
