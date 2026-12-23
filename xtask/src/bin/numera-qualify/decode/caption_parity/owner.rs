//! Supplemental caption parity from an actual candidate and owner-local NVIDIA device.
use super::{
    CUE, FILTER, FONT_SHA256, Observation as CaptionInputs, TICKS_MS, bounded_identity,
    escaped_option, field, h264_pixels, h264_stream, observe_pixels, path_text, timestamps,
};
use crate::{
    application_lifecycle::owner::Owner,
    application_nvenc::{Route, owner_proof},
    compute::owner_outcome,
    owner_case_inputs::{COMPACT_PRODUCT_SUMMARY, caption_parity::CORPUS_FIELD},
    preflight_contract::FRAMES,
    windows::{hash_bytes, hash_file, write_report},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    capabilities::Observation,
    subtitle_burn::{Audio, Color, Quality},
    views::{JobView, PlanReview},
};
use nw_platform::security::{private_directory, write_private};
use serde_json::{Value, json};
use std::path::Path;

const CASE: &str = "application_cpu_subtitles_nvenc_parity";
const REPORT: &str = "owner-application-caption-parity-observation.json";
const MAX_REPORT: usize = 16 * 1024;
const MAX_TWIN_MSE_MILLI: u64 = 32_000;
const UPLOAD: &str = ",setsar=1/1:max=65535,format=nv12,hwupload";

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn prepared<'a>(inputs: &'a Value, corpus: &'a Value) -> Result<Option<(&'a Value, &'a Value)>> {
    let rows = &inputs["product_plan_preparation"]["prepared_cases"];
    let mut selected = rows
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["id"] == CASE);
    match (selected.next(), corpus.get(CORPUS_FIELD)) {
        (None, None) => Ok(None),
        (Some(row), Some(facts)) => {
            let product = &inputs["product_plan_preparation"];
            ensure!(
                selected.next().is_none()
                    && product["schema_version"] == COMPACT_PRODUCT_SUMMARY
                    && product["case_status"] == "owner_run_pending"
                    && row.as_object().is_some_and(|keys| keys.len() == 2)
                    && is_digest(field(row, "input_sha256")?)
                    && facts["release_qualified"] == false
                    && facts["device_bound_plan_pending"] == true
                    && inputs["release_qualified"] == false,
                "Malformed protected pending caption identity"
            );
            Ok(Some((row, facts)))
        }
        _ => anyhow::bail!("Protected caption corpus and compact input inventory differ"),
    }
}

fn reviewed_gpu_argv(args: &[String]) -> bool {
    let unique = |flag: &str, value: &str| {
        let mut occurrences = args.windows(2).filter(|pair| pair[0] == flag);
        occurrences.next().is_some_and(|pair| pair[1] == value) && occurrences.next().is_none()
    };
    args.len() <= 150
        && args
            .iter()
            .all(|arg| arg.len() <= 512 && !arg.contains("libx264"))
        && args
            .iter()
            .filter(|arg| arg.as_str() == "-noautoscale")
            .count()
            == 1
        && args
            .iter()
            .rev()
            .take(3)
            .map(String::as_str)
            .eq(["@owned_staging@", "matroska", "-f"])
        && [
            ("-i", "fd:"),
            ("-map", "0:0"),
            ("-hwaccel", "none"),
            ("-init_hw_device", "cuda=qualified:0"),
            ("-filter_hw_device", "qualified"),
            ("-reinit_filter:0", "0"),
            ("-drop_changed:0", "0"),
            ("-c:v", "h264_nvenc"),
            ("-profile:v", "high"),
            ("-rc", "constqp"),
            ("-qp", "18"),
            ("-bf", "0"),
            ("-pix_fmt", "cuda"),
            ("-filter:v", FILTER),
            ("-fps_mode:v", "passthrough"),
            ("-enc_time_base:v", "1/1000"),
        ]
        .into_iter()
        .all(|(flag, value)| unique(flag, value))
}

fn matches_native(reviewed: &[String], actual: &[String], work: &Path) -> Result<bool> {
    let Some(payload) = owner_proof::owned_payload(actual, work) else {
        return Ok(false);
    };
    let directory = payload.with_file_name("caption-input");
    let cue = escaped_option(path_text(&directory.join("captions.srt"))?);
    let fonts = escaped_option(path_text(&directory.join("fonts"))?);
    let style = escaped_option("FontName=DejaVu Sans,Encoding=-1");
    let filter = format!(
        "subtitles=filename={cue}:fontsdir={fonts}:force_style={style}:wrap_unicode=1{UPLOAD}"
    );
    Ok(reviewed.len() == actual.len()
        && reviewed
            .iter()
            .zip(actual)
            .all(|(before, after)| match before.as_str() {
                FILTER => after == &filter,
                "@owned_staging@" => payload == Path::new(after),
                _ => before == after,
            }))
}

async fn gpu_export(
    route: &Route<'_>,
    fixture: &CaptionInputs<'_>,
    owner: &Owner<'_>,
    output: &Path,
) -> Result<Value> {
    route.device.validate_for(&route.device.device)?;
    let scope = owner
        .required(&["access", "replay-scope", "create", "--json"])
        .await?;
    let scope = field(&scope, "replay_scope")?;
    let video = fixture
        .register(
            scope,
            fixture.original,
            "caption-owner-nvidia-source",
            route.fixture_sha256,
        )
        .await?;
    let cue_sha = hash_bytes(CUE);
    let cue = fixture
        .register(scope, fixture.cue, "caption-owner-nvidia-cue", &cue_sha)
        .await?;
    let request = json!({
        "asset_id":video, "output":path_text(output)?, "video_stream":0,
        "subtitle":{"kind":"external","asset_id":cue},
        "audio":{"kind":"none"}, "color":{"kind":"preserve_sdr"}, "quality":"h264_nvenc_cqp18",
        "compute":{"mode":"gpu_required","device":route.device.device.as_str(),
            "stages":["encode"],"profile":"h264_nvenc_cqp18"},
    });
    let document = fixture.work.join("caption-owner-nvenc-request.json");
    write_private(&document, &serde_json::to_vec(&request)?, false)?;
    let (planned, _) = owner
        .call_query(
            &["media", "burn-subtitles", "--file", path_text(&document)?],
            30,
        )
        .await?;
    let planned = planned
        .result
        .context("Missing retained NVIDIA caption plan")?;
    let (review, _) = owner
        .call_query(&["plans", "inspect", field(&planned, "id")?], 15)
        .await?;
    let review: PlanReview =
        serde_json::from_value(review.result.context("Missing caption plan review")?)?;
    let burn = review
        .subtitle_burn
        .as_ref()
        .context("Missing typed NVIDIA caption recipe")?;
    let args = review
        .argv_template
        .as_ref()
        .context("Missing canonical NVIDIA caption arguments")?;
    ensure!(
        planned["id"] == review.id
            && planned["hash"] == review.hash
            && review.source.id == video
            && review.source_sha256 == route.fixture_sha256
            && review.ffmpeg.sha256 == route.ffmpeg_sha256
            && review.ffprobe.sha256 == route.ffprobe_sha256
            && review.output_path.as_deref() == Some(path_text(output)?)
            && review.nvidia_binding.as_ref() == Some(&route.device)
            && burn.quality == Quality::H264NvencCqp18
            && burn.video_stream == 0
            && burn.embedded_subtitle_stream.is_none()
            && burn.external_subtitle_asset.as_deref() == Some(cue.as_str())
            && matches!(burn.audio, Audio::None {})
            && matches!(burn.color, Color::PreserveSdr {})
            && burn.font_sha256 == FONT_SHA256
            && reviewed_gpu_argv(args),
        "Retained caption review differs from the fixed selected NVIDIA route"
    );
    let approval = owner_proof::submit(owner, &review, scope, "caption-owner-nvenc-accept").await?;
    let id = approval.job_id.as_str();
    let (finished, _) = owner
        .call_query(&["jobs", "wait", id, "--timeout-seconds", "45"], 55)
        .await?;
    let job: JobView = serde_json::from_value(
        finished
            .result
            .context("Missing settled NVIDIA caption job")?,
    )?;
    let (stage, closure) = owner_proof::settled_stage(route, fixture.root, &review, &job, id)?;
    ensure!(
        matches_native(args, stage, fixture.work)?,
        "Finished caption work differs from the exact reviewed native caption graph"
    );
    let (bytes, digest) =
        owner_proof::artifact(owner, id, &review, &job, output, 1024 * 1024).await?;
    Ok(json!({
        "plan_sha256":review.hash,"reviewed_argv_sha256":hash_bytes(&serde_json::to_vec(args)?),
        "job_id":id,"approval_receipt_id":approval.receipt_id,"replay_verified":true,
        "bound_device_sha256":hash_bytes(&serde_json::to_vec(&route.device)?),
        "native_closure":closure,"bytes":bytes,"sha256":digest,"verified_publisher":true,
    }))
}

fn twin_mse(cpu: &[u8], gpu: &[u8]) -> Result<Vec<u64>> {
    let frame_bytes = super::FRAME_BYTES;
    ensure!(
        cpu.len() == gpu.len() && cpu.len() == frame_bytes * FRAMES,
        "Caption twins do not both contain the complete planar readback"
    );
    let mse = cpu
        .chunks_exact(frame_bytes)
        .zip(gpu.chunks_exact(frame_bytes))
        .map(|(left, right)| {
            let sum = left
                .iter()
                .zip(right)
                .map(|(l, r)| u64::from(l.abs_diff(*r)).pow(2))
                .sum::<u64>();
            (sum * 1000).div_ceil(frame_bytes as u64)
        })
        .collect::<Vec<_>>();
    ensure!(
        mse.iter().all(|&value| value <= MAX_TWIN_MSE_MILLI),
        "The two caption exports differ beyond the fixed pixel tolerance"
    );
    Ok(mse)
}

async fn exercise(route: &Route<'_>, directory: &Path, prepared: &Value) -> Result<Value> {
    let work = private_directory(&directory.join("caption-owner-work"))?;
    let state = work.join("active-owner");
    let cue = work.join("fixed-captions.srt");
    write_private(&cue, CUE, false)?;
    let ffmpeg = route.bin.join("ffmpeg.exe");
    let ffprobe = route.bin.join("ffprobe.exe");
    let font = route
        .bin
        .parent()
        .context("Missing packaged caption font directory")?
        .join("fonts");
    let fixture = CaptionInputs {
        app: route.app,
        root: &state,
        work: &work,
        original: route.fixture,
        cue: &cue,
        ffmpeg: &ffmpeg,
        ffprobe: &ffprobe,
        font: &font,
    };
    let check_source = || -> Result<()> {
        ensure!(
            hash_file(route.app)?.1 == hex::encode(route.application_sha256)
                && bounded_identity(route.fixture)?.1 == route.fixture_sha256
                && hash_file(&ffmpeg)?.1 == route.ffmpeg_sha256
                && hash_file(&ffprobe)?.1 == route.ffprobe_sha256
                && hash_file(&cue)?.1 == hash_bytes(CUE)
                && hash_file(&font.join("DejaVuSans.ttf"))?.1 == FONT_SHA256,
            "The selected normalized caption input or package identities changed"
        );
        Ok(())
    };
    check_source()?;
    let app_digest = hex::encode(route.application_sha256);
    let (result, closed) = owner_outcome(route.app, route.application_sha256, &state, async {
        let owner = Owner::open(route.app, &app_digest, &state)?;
        let original = h264_pixels(&ffmpeg, route.fixture).await?;
        let reference = fixture.composited().await?;
        ensure!(
            hash_bytes(&original) == prepared["decoded_source_sha256"]
                && hash_bytes(&reference) == prepared["composited_sha256"],
            "The actual owner's independent caption oracle differs from the protected one"
        );
        let cpu = work.join("caption-owner-cpu.mkv");
        let gpu = work.join("caption-owner-nvenc.mkv");
        let cpu_plan = fixture.export(
            route.fixture_sha256, route.ffmpeg_sha256, route.ffprobe_sha256, &cpu,
        ).await?;
        let gpu_result = gpu_export(route, &fixture, &owner, &gpu).await?;
        let gpu_identity = bounded_identity(&gpu)?;
        ensure!(
            gpu_result["plan_sha256"] != cpu_plan.plan
                && gpu_result["sha256"] == gpu_identity.1 && gpu_result["bytes"] == gpu_identity.0
                && cpu_plan.encoded == bounded_identity(&cpu)?,
            "CPU and required GPU did not retain distinct reviews and exact outputs"
        );
        let clocks = [timestamps(&ffprobe, route.fixture).await?,
            timestamps(&ffprobe, &cpu).await?, timestamps(&ffprobe, &gpu).await?];
        ensure!(clocks.iter().all(|ticks| ticks.as_slice() == TICKS_MS), "The fixed subtitle presentation ticks changed");
        let cpu_stream = h264_stream(&ffprobe, &cpu, FRAMES).await?;
        let gpu_stream = h264_stream(&ffprobe, &gpu, FRAMES).await?;
        ensure!(cpu_stream == gpu_stream, "Caption twins differ in their verified picture stream");
        let cpu_pixels = h264_pixels(&ffmpeg, &cpu).await?;
        let gpu_pixels = h264_pixels(&ffmpeg, &gpu).await?;
        let cpu_measurements = observe_pixels(&original, &reference, &cpu_pixels)?;
        let gpu_measurements = observe_pixels(&original, &reference, &gpu_pixels)?;
        let twin_mse = twin_mse(&cpu_pixels, &gpu_pixels)?;
        check_source()?;
        ensure!(cpu_plan.encoded == bounded_identity(&cpu)? && gpu_identity == bounded_identity(&gpu)?,
            "Owner caption output changed after independent readback");
        Ok(json!({
            "status":"supported_and_passed","ticks_ms":TICKS_MS,
            "canonical_route":"subtitles.burn","audio":"none","font_sha256":FONT_SHA256,
            "cue_sha256":hash_bytes(CUE),"original_decoded_sha256":hash_bytes(&original),
            "composited_sha256":hash_bytes(&reference),"video":gpu_stream,
            "cpu":{"plan_sha256":cpu_plan.plan,"bytes":cpu_plan.encoded.0,"sha256":cpu_plan.encoded.1,
                "decoded_sha256":hash_bytes(&cpu_pixels),"pixels":cpu_measurements},
            "nvidia":gpu_result,"nvidia_decoded_sha256":hash_bytes(&gpu_pixels),
            "nvidia_pixels":gpu_measurements,"cpu_gpu_mse_milli":twin_mse,
        }))
    }).await?;
    let mut observation = result?;
    observation["application_owner_closure"] = owner_proof::owner_closed(&closed)?;
    Ok(observation)
}

pub(crate) async fn record(
    route: &Route<'_>,
    prerequisite: Observation,
    bundle: &Value,
    inputs: &Value,
    family: &Value,
) -> Result<()> {
    let fixtures_root = route
        .fixture
        .parent()
        .context("Missing authenticated caption source root")?;
    let corpus = owner_proof::verified_document(
        &fixtures_root.join("decode-fixtures.json"),
        &bundle["decode_fixtures_sha256"],
        128 * 1024,
    )?;
    let Some((case, prepared)) = prepared(inputs, &corpus)? else {
        return Ok(());
    };
    let root = route.output;
    self_check()?;
    let parent = owner_proof::verify_parent(route, bundle, family)?;
    ensure!(
        prepared["candidate_sha256"] == family["candidate_sha256"]
            && prepared["application_sha256"] == family["application_sha256"]
            && prepared["profile_sha256"] == family["profile_sha256"]
            && prepared["fixture_sha256"] == route.fixture_sha256
            && prepared["ffmpeg_sha256"] == route.ffmpeg_sha256
            && prepared["ffprobe_sha256"] == route.ffprobe_sha256
            && prepared["font_sha256"] == FONT_SHA256
            && prepared["cue_sha256"] == hash_bytes(CUE),
        "The caption observer does not match the protected parent, device and corpus"
    );
    let observed = if prerequisite == Observation::Exercised {
        exercise(route, root, prepared).await.unwrap_or_else(|_| json!({
            "status":"supported_but_failed","reason":"The owner caption approval, settlement or independent comparisons did not pass"
        }))
    } else {
        json!({"status":"not_run","reason":"The NVIDIA H.264 prerequisite did not pass"})
    };
    let observation = json!({
        "schema_version":1, "case_id":CASE, "scope":"owner_packaged_caption_nvenc_observation",
        "identity":family, "invocation_id":parent.invocation, "device_sha256":parent.device_sha256,
        "owner_case_inputs_sha256":bundle["owner_case_inputs_sha256"],
        "case_input_sha256":case["input_sha256"], "corpus_sha256":bundle["decode_fixtures_sha256"],
        "prepared_caption_sha256":hash_bytes(&serde_json::to_vec(prepared)?),
        "fixture_sha256":route.fixture_sha256, "observation":observed, "release_qualified":false,
    });
    ensure!(
        serde_json::to_vec_pretty(&observation)?.len() < MAX_REPORT,
        "Physical caption evidence exceeds its bounded report size"
    );
    write_report(&root.join(REPORT), &observation)
}

fn self_check() -> Result<()> {
    let report = json!({});
    ensure!(
        prepared(&report, &report)?.is_none(),
        "Historical preflight acquired caption observation credit"
    );
    let inputs = json!({"release_qualified":false,
        "product_plan_preparation":{"schema_version":COMPACT_PRODUCT_SUMMARY,
            "case_status":"owner_run_pending",
            "prepared_cases":[{"id":CASE,"input_sha256":"a".repeat(64)}]}});
    let mut corpus = json!({});
    ensure!(
        prepared(&inputs, &corpus).is_err(),
        "A caption case stub without actual preparation was accepted"
    );
    corpus[CORPUS_FIELD] = json!({"device_bound_plan_pending":true,"release_qualified":false});
    ensure!(
        prepared(&inputs, &corpus)?.is_some(),
        "The exact pending binder was not recognized"
    );
    corpus[CORPUS_FIELD]["release_qualified"] = json!(true);
    ensure!(
        prepared(&inputs, &corpus).is_err(),
        "Unobserved caption prep acquired release credit"
    );
    let bytes = vec![0; super::FRAME_BYTES * FRAMES];
    ensure!(
        twin_mse(&bytes, &bytes)? == [0; 6],
        "Identical caption twins failed"
    );
    let mut changed = bytes.clone();
    changed[..super::FRAME_BYTES].fill(255);
    ensure!(
        twin_mse(&bytes, &changed).is_err(),
        "Changed caption frame escaped the full comparison"
    );
    Ok(())
}
