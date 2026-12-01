//! An isolated CPU-only application export with an independent clock and decode oracle.
use super::{Queue, register, text, with_owner_closed};
use crate::{
    decode::{HEIGHT, WIDTH, h264_pixels},
    overlap::closure_receipt,
    preflight_contract::{FRAMES, MAX_FRAME_MSE, MAX_SAMPLE_ERROR},
    windows::{hash_bytes, hash_file, run, write_report},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    avc_export::{Audio, ComputePolicy, Container, H264Profile, Preset, VideoCodec},
    capabilities::CapabilityReport,
    views::{JobView, PlanReview},
};
use serde_json::{Value, json};
use std::path::Path;

const CASE: &str = "application_cpu_only_reference";
const POLICY: &[u8] = include_bytes!("../../../../../ci/qualification/owner-gpu-cases.json");
const TICKS: [u64; FRAMES] = [0, 42, 83, 125, 167, 208];
const FRAME_BYTES: usize = WIDTH * HEIGHT * 3 / 2;

struct Fixture<'a> {
    path: &'a Path,
    encoded: (u64, String),
    decoded_sha256: &'a str,
}

impl<'a> Fixture<'a> {
    fn authenticated(path: &'a Path, manifest: &'a Value) -> Result<Self> {
        let encoded = hash_file(path)?;
        ensure!(
            manifest["id"] == "h264_8bit"
                && manifest["encoded"] == json!({"bytes":encoded.0,"sha256":encoded.1})
                && manifest["decoded_bytes"] == FRAMES * FRAME_BYTES,
            "CPU reference input differs from the prepared fixture"
        );
        let decoded_sha256 = manifest["cpu_reference_sha256"]
            .as_str()
            .context("Missing prepared CPU pixel digest")?;
        Ok(Self {
            path,
            encoded,
            decoded_sha256,
        })
    }
}

fn policy_identity() -> Result<Value> {
    let policy = nw_domain::commands::decode_json(POLICY)?;
    let matches = policy["cases"]
        .as_array()
        .context("Missing candidate-pinned owner cases")?
        .iter()
        .filter(|row| row["id"] == CASE)
        .collect::<Vec<_>>();
    ensure!(
        policy["schema_version"] == 1
            && policy["scope"] == "owner_gpu_product_qualification"
            && matches.len() == 1,
        "Expected one pinned CPU reference case"
    );
    let row = matches[0];
    ensure!(
        row["required"] == true
            && row["suite"] == "owner-gpu-qualification"
            && row["platform"] == "windows-x64"
            && row["surface"] == "cli"
            && row["backend"] == "software"
            && row["scope"] == "packaged_application",
        "The CPU reference differs from the pinned case scope"
    );
    Ok(json!({
        "case": row, "policy_sha256": hash_bytes(POLICY),
        "case_sha256": hash_bytes(&serde_json::to_vec(row)?),
        "mandate_sha256":policy["mandate_sha256"],
    }))
}

fn reviewed_software(
    plan: &PlanReview,
    fixture: &Fixture<'_>,
    components: &CapabilityReport,
) -> bool {
    plan.avc_export.as_ref().is_some_and(|settings| {
        settings.compute == Some(ComputePolicy::CpuOnly {})
            && settings.container == Container::Matroska
            && settings.codec == VideoCodec::H264
            && settings.crf == Some(18)
            && settings.preset == Preset::Balanced
            && matches!(settings.audio, Audio::Drop {})
            && settings.picture.is_none()
    }) && plan.nvidia_binding.is_none()
        && plan.source_sha256 == fixture.encoded.1
        && plan.ffmpeg.sha256 == components.ffmpeg.sha256
        && plan.ffprobe.sha256 == components.ffprobe.sha256
        && plan
            .argv_template
            .as_ref()
            .is_some_and(|args| software_encode(args))
}

fn software_encode(args: &[String]) -> bool {
    [
        ("-c:v", "libx264"),
        ("-crf", "18"),
        ("-enc_time_base:v", "1/1000"),
        ("-fps_mode:v", "passthrough"),
    ]
    .into_iter()
    .all(|(flag, value)| {
        let mut settings = args.windows(2).filter(|pair| pair[0] == flag);
        settings.next().is_some_and(|pair| pair[1] == value) && settings.next().is_none()
    }) && !args.iter().any(|part| {
        matches!(
            part.as_str(),
            "-hwaccel"
                | "-init_hw_device"
                | "-filter_hw_device"
                | "-hwaccel_output_format"
                | "-vf"
                | "-filter:v"
                | "-filter_complex"
                | "-c:v:0"
                | "-codec:v"
                | "-vcodec"
        )
    })
}

async fn inspect_media(ffprobe: &Path, input: &Path) -> Result<(Value, Value)> {
    let args = [
        "-v", "error", "-show_frames", "-show_streams", "-show_entries",
        "stream=codec_name,codec_type,profile,width,height,pix_fmt,avg_frame_rate,color_range,color_space,color_transfer,color_primaries,time_base,start_pts:stream_tags=:stream_disposition=:frame=best_effort_timestamp",
        "-of", "json", "-i", text(input)?,
    ]
    .map(String::from);
    let probe: Value = serde_json::from_slice(&run(ffprobe, &args, 15, 16 * 1024).await?)?;
    let streams = probe["streams"]
        .as_array()
        .context("Missing independent stream inventory")?;
    ensure!(
        streams.len() == 1,
        "The CPU reference must contain exactly one video stream"
    );
    let stream = &streams[0];
    let frames = probe["frames"]
        .as_array()
        .context("Missing independently decoded frame clock")?;
    ensure!(
        stream["time_base"] == "1/1000"
            && (stream["start_pts"].is_null() || stream["start_pts"] == 0)
            && stream["codec_name"] == "h264"
            && stream["codec_type"] == "video"
            && stream["width"] == WIDTH
            && stream["height"] == HEIGHT
            && stream["pix_fmt"] == "yuv420p"
            && stream["avg_frame_rate"] == "24/1"
            && frames.len() == FRAMES
            && frames
                .iter()
                .zip(TICKS)
                .all(|(frame, tick)| frame["best_effort_timestamp"].as_u64() == Some(tick)),
        "The measured original or exported presentation clock differs"
    );
    Ok((
        stream.clone(),
        json!({"time_base":"1/1000","presentation_ticks":TICKS}),
    ))
}

fn picture_matches(source: &[u8], output: &[u8]) -> Result<Value> {
    let (source_frames, source_tail) = source.as_chunks::<FRAME_BYTES>();
    let (output_frames, output_tail) = output.as_chunks::<FRAME_BYTES>();
    ensure!(
        source_frames.len() == FRAMES
            && output_frames.len() == FRAMES
            && source_tail.is_empty()
            && output_tail.is_empty(),
        "CPU reference must cover all prepared 4:2:0 frames"
    );
    let mut facts = Vec::with_capacity(FRAMES);
    for (original, actual) in source_frames.iter().zip(output_frames) {
        let errors = original.iter().zip(actual).map(|(&a, &b)| a.abs_diff(b));
        let (sum, largest) = errors.fold((0u64, 0u8), |(sum, largest), error| {
            (sum + u64::from(error).pow(2), largest.max(error))
        });
        ensure!(
            sum <= FRAME_BYTES as u64 * MAX_FRAME_MSE && largest <= MAX_SAMPLE_ERROR,
            "CPU reference pixels exceeded the reviewed fidelity bound"
        );
        facts.push(json!({"squared_error":sum,"max_sample_error":largest,"samples":FRAME_BYTES}));
    }
    Ok(json!({"frames":facts,"max_frame_mse":MAX_FRAME_MSE,"max_sample_error":MAX_SAMPLE_ERROR}))
}

async fn observe(
    app: &Path,
    state: &Path,
    directory: &Path,
    fixture: &Fixture<'_>,
    bin: &Path,
    components: &CapabilityReport,
) -> Result<Value> {
    let ffmpeg = bin.join("ffmpeg.exe");
    let ffprobe = bin.join("ffprobe.exe");
    let helpers = || -> Result<()> {
        ensure!(
            hash_file(&ffmpeg)?.1 == components.ffmpeg.sha256
                && hash_file(&ffprobe)?.1 == components.ffprobe.sha256,
            "CPU reference media helpers differ from the authenticated package"
        );
        Ok(())
    };
    helpers()?;
    let (original_stream, original_clock) = inspect_media(&ffprobe, fixture.path).await?;
    let original = h264_pixels(&ffmpeg, fixture.path).await?;
    ensure!(
        hash_bytes(&original) == fixture.decoded_sha256,
        "Independent source pixels differ from the prepared CPU reference"
    );
    let registered = register(app, state, fixture.path, "cpu-only-reference-source").await?;
    ensure!(
        registered.fixture_sha256 == fixture.encoded.1,
        "The CPU-only registration used a different source"
    );
    let queue = Queue {
        app,
        state,
        scope: &registered.scope,
        asset: &registered.id,
        component: &components.ffmpeg.sha256,
    };
    let output = directory.join("cpu-reference.mkv");
    let settings = json!({"video_stream":0,"container":"matroska","crf":18,
        "preset":"balanced","audio":{"kind":"drop"},"compute":{"mode":"cpu_only"}});
    let request = json!({"asset_id":registered.id,"output":text(&output)?,"settings":settings});
    let plan = queue
        .reviewed_plan(output, &directory.join("request.json"), &request)
        .await?;
    let review: PlanReview = serde_json::from_value(plan.reviewed.clone())?;
    ensure!(
        reviewed_software(&review, fixture, components),
        "The explicit CPU-only source, plan or exact component identities differ"
    );
    let job_id = queue.submit(&plan, "cpu-only-reference-export").await?;
    let finished = queue.wait(&job_id).await?;
    let job: JobView = serde_json::from_value(finished.clone())?;
    let (encode, checks) = job
        .prepared_stages
        .as_deref()
        .and_then(<[_]>::split_first)
        .context("Missing actual CPU encode and verification stages")?;
    ensure!(
        job.id == job_id
            && job.plan.id == review.id
            && job.plan.hash == review.hash
            && reviewed_software(&job.plan, fixture, components)
            && job.native_nvidia_closure.is_none()
            && job.error.is_none()
            && software_encode(encode)
            && checks.len() >= 2
            && checks.iter().all(|stage| stage
                .first()
                .and_then(|program| Path::new(program).file_name())
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("ffprobe.exe"))),
        "The retained native job did not exercise the reviewed software route"
    );
    let encoded = queue
        .verify_export(&job_id, &finished, &plan, &ffprobe)
        .await?;
    let (stream, output_clock) = inspect_media(&ffprobe, &plan.output).await?;
    let output_pixels = h264_pixels(&ffmpeg, &plan.output).await?;
    let fidelity = picture_matches(&original, &output_pixels)?;
    let (bytes, sha256) = hash_file(&plan.output)?;
    ensure!(
        output_clock == original_clock
            && H264Profile::from_probe(&stream["profile"]) == Some(H264Profile::High)
            && [
                "color_range",
                "color_space",
                "color_transfer",
                "color_primaries"
            ]
            .into_iter()
            .all(|field| stream[field] == original_stream[field])
            && bytes > 0
            && encoded["bytes"] == bytes
            && encoded["sha256"] == sha256
            && hash_file(fixture.path)? == fixture.encoded,
        "Independent media checks did not retain the original clock or bytes"
    );
    helpers()?;
    Ok(json!({
        "status":"supported_and_passed","canonical_route":"media.encode",
        "source":{"sha256":fixture.encoded.1,"bytes":fixture.encoded.0,
            "decoded_sha256":fixture.decoded_sha256,"clock":original_clock,"stream":original_stream},
        "settings":settings,"settings_sha256":hash_bytes(&serde_json::to_vec(&settings)?),
        "reviewed_encoder":"libx264","observed_hardware_media_arguments":false,
        "ffmpeg_sha256":components.ffmpeg.sha256,"ffprobe_sha256":components.ffprobe.sha256,
        "plan_sha256":plan.hash,
        "output":{"sha256":sha256,"bytes":bytes,"decoded_sha256":hash_bytes(&output_pixels),
            "stream":stream,"clock":output_clock},
        "independent_pixel_oracle":fidelity,
    }))
}

pub(super) async fn exercise(
    app: &Path,
    application_sha256: [u8; 32],
    input: &Path,
    reports: &Path,
    bin: &Path,
    components: &CapabilityReport,
    fixture_manifest: &Value,
) -> Result<Value> {
    let source = Fixture::authenticated(input, fixture_manifest)?;
    let policy = policy_identity()?;
    let directory = reports.join("cpu-only-reference");
    ensure!(
        !directory.try_exists()?,
        "The CPU reference working directory already exists"
    );
    let directory = nw_platform::security::private_directory(&directory)?;
    let state = directory.join("state");
    let (mut observation, closed) = with_owner_closed(
        app,
        application_sha256,
        &state,
        observe(app, &state, &directory, &source, bin, components),
    )
    .await?;
    observation["owner_job_closure"] = closure_receipt(&closed);
    observation["policy"] = policy;
    Ok(observation)
}

pub(crate) fn record(output: &Path, observed: Value, mut report: Value) -> Result<()> {
    report["schema_version"] = json!(1);
    report["scope"] = json!("packaged_windows_x64_cpu_reference_observation");
    report["case_id"] = json!(CASE);
    report["recorded_epoch_seconds"] = json!(nw_platform::epoch_seconds());
    report["qualifies_release"] = json!(false);
    report["observation"] = observed;
    write_report(
        &output.join("owner-application-cpu-reference-observation.json"),
        &report,
    )
}
