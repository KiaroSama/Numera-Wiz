//! Observe the candidate's reviewed encode on the fixed owner fixture.
use super::{PROFILE, Reviewed, Route, reviewed_profile};
use crate::{
    compute::text,
    decode::{h264_pixels, h264_stream},
    nvenc::measure_mirror,
    overlap::{QualificationCharge, closure_receipt},
    preflight_contract::{
        FRAMES, NvencOutputBuffers, nvenc_output_buffers, require_native_nvidia_closure,
    },
    windows::{hash_bytes, write_report},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{avc_export::NativeNvencProfile, execution::DeadlinePolicy};
use nw_platform::{
    claims::{NvidiaReservation, NvidiaReservationIdentity, NvidiaReservationRequest},
    files::{DirectoryStamp, PinnedMediaSource},
    process::{
        ComputeEnvironment, MediaProcessSession, SeekableInvocationSpec, SessionPolicy, StdoutMode,
        observe_nvidia_device,
        wddm_probe::{NvidiaFreeMemory, observe_nvidia_free_memory},
    },
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

const FIXTURE_LIMIT: u64 = 1024 * 1024;
const OUTPUT_LIMIT: u64 = 16 * 1024 * 1024;
const COMPONENT_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Copy)]
enum FailureStage {
    InputVerification,
    DeviceVerification,
    NativeExecution,
    OutputVerification,
    Cleanup,
}

impl FailureStage {
    fn reason(self) -> &'static str {
        match self {
            Self::InputVerification => "The reviewed component or fixture could not be verified",
            Self::DeviceVerification => "The selected NVIDIA device could not be verified",
            Self::NativeExecution => "The bounded native encode could not be prepared or settled",
            Self::OutputVerification => {
                "The independent encode output verification did not complete"
            }
            Self::Cleanup => "The private encode output could not be safely cleaned up",
        }
    }
}

fn private_args(review: &Reviewed, output: &Path) -> Result<Vec<String>> {
    let template = review
        .plan
        .argv_template
        .as_deref()
        .context("The candidate did not retain a reviewed encoder command")?;
    let (placeholder, controls) = template.split_last().context("Missing reviewed output")?;
    ensure!(
        placeholder == "@owned_staging@"
            && reviewed_profile(template)
            && controls.iter().filter(|arg| arg.as_str() == "-i").count() == 1
            && controls.iter().filter(|arg| arg.as_str() == "-y").count() == 1,
        "The reviewed command is outside the fixed component case"
    );
    let log_level = controls
        .windows(2)
        .position(|pair| pair == ["-v", "error"])
        .context("The reviewed command did not retain its diagnostic level")?;
    let mut args = controls.to_vec();
    args[log_level + 1] = "repeat+info".into();
    for arg in &mut args {
        if arg == "-y" {
            *arg = "-n".into();
        }
    }
    args.extend([
        "-frames:v".into(),
        FRAMES.to_string(),
        "-fs".into(),
        OUTPUT_LIMIT.to_string(),
        text(output)?.into(),
    ]);
    Ok(args)
}

fn hold(
    path: &Path,
    sha256: &str,
    limit: u64,
    cancel: &CancellationToken,
) -> Result<PinnedMediaSource> {
    let source = PinnedMediaSource::capture_resolved(path)?;
    let actual = source.stamp().identity_with_limit(cancel, limit)?;
    ensure!(actual.sha256 == sha256, "A reviewed preflight file changed");
    Ok(source)
}

async fn observe(
    route: &Route<'_>,
    review: &Reviewed,
    directory: &Path,
    memory: &mut Option<NvidiaFreeMemory>,
    failure: &mut FailureStage,
) -> Result<(Value, Option<NvencOutputBuffers>)> {
    let ffmpeg = route.bin.join("ffmpeg.exe");
    let ffprobe = route.bin.join("ffprobe.exe");
    let cancel = CancellationToken::new();
    let source = hold(route.fixture, route.fixture_sha256, FIXTURE_LIMIT, &cancel)?;
    let encoder = hold(&ffmpeg, route.ffmpeg_sha256, COMPONENT_LIMIT, &cancel)?;
    let verifier = hold(&ffprobe, route.ffprobe_sha256, COMPONENT_LIMIT, &cancel)?;
    let input = hold(route.fixture, route.fixture_sha256, FIXTURE_LIMIT, &cancel)?;
    input
        .stamp()
        .require_object(&source.stamp().object_identity()?)?;

    *failure = FailureStage::DeviceVerification;
    let actual = observe_nvidia_device(route.device.device.as_str(), cancel.clone()).await?;
    ensure!(
        actual.uuid == route.device.device.as_str()
            && actual.driver == route.device.driver
            && actual.memory_mib == route.device.memory_mib,
        "The reviewed NVIDIA device changed"
    );

    *failure = FailureStage::NativeExecution;
    let private = directory.join("reviewed-component");
    fs::create_dir(&private)?;
    let parent = DirectoryStamp::capture_resolved(&private)?;
    let output = private.join("encoded.mkv");
    let mut executable_sha256 = [0; 32];
    hex::decode_to_slice(route.ffmpeg_sha256, &mut executable_sha256)?;
    let invocation = SeekableInvocationSpec {
        program: ffmpeg.clone(),
        executable_sha256,
        args: private_args(review, &output)?,
        profile_id: NativeNvencProfile::H264Cqp18.id().into(),
        compute: Some(ComputeEnvironment::nvidia(route.device.device.as_str())?),
    };
    let policy = SessionPolicy::byte_fixture()
        .with_stage_deadline(DeadlinePolicy::Finite { seconds: 25 })?;
    *memory = observe_nvidia_free_memory(&route.device, cancel.clone())
        .await
        .ok();
    let rights = review
        .plan
        .required_rights
        .as_ref()
        .context("Missing reviewed precursor authority")?;
    let attempt = uuid::Uuid::new_v4().to_string();
    let reservation = NvidiaReservation::acquire_bounded(
        NvidiaReservationRequest::Encode(NvidiaReservationIdentity {
            root_id: rights.data_root.clone(),
            job_id: attempt.clone(),
            plan_sha256: review.plan.hash.clone(),
            executable_sha256,
            device: route.device.clone(),
            profile: NativeNvencProfile::H264Cqp18,
        }),
        &cancel,
        Duration::from_secs(8),
    )
    .await?;
    let settled = MediaProcessSession::run_reserved_nvidia(
        Some(input),
        invocation,
        StdoutMode::Capture { limit: 8 * 1024 },
        policy,
        reservation,
        Box::new(QualificationCharge),
        cancel.clone(),
    )
    .await?;
    let closed = settled.closed_session().map(closure_receipt);
    let verified = async {
        let encoded = settled.output?;
        require_native_nvidia_closure(
            settled.closure.as_ref(),
            &attempt,
            &review.plan.hash,
            false,
        )?;
        let closed = closed.context("Missing settled precursor process closure")?;
        *failure = FailureStage::OutputVerification;
        parent.revalidate()?;
        let staged = PinnedMediaSource::capture_resolved(&output)?;
        let identity = staged.stamp().identity_with_limit(&cancel, OUTPUT_LIMIT)?;
        let (stream, original, pixels) = tokio::join!(
            h264_stream(&ffprobe, &output, FRAMES),
            h264_pixels(&ffmpeg, route.fixture),
            h264_pixels(&ffmpeg, &output),
        );
        let (stream, original, pixels) = (stream?, original?, pixels?);
        let mirror_errors = measure_mirror(&original, &pixels)?;
        staged.stamp().revalidate()?;
        source.stamp().revalidate()?;
        encoder.stamp().revalidate()?;
        verifier.stamp().revalidate()?;
        let buffers = nvenc_output_buffers(&encoded.stderr_tail, encoded.diagnostic_bytes);
        Ok::<_, anyhow::Error>((
            json!({
                "status":"encode_verified",
                "native_closure":closed,
                "output":{"bytes":identity.bytes,"sha256":identity.sha256,"stream":stream,
                    "decoded_sha256":hash_bytes(&pixels)},
                "mirror_errors":mirror_errors
            }),
            buffers,
        ))
    }
    .await;
    if verified.is_ok() {
        *failure = FailureStage::Cleanup;
    }
    parent.revalidate()?;
    if output.try_exists()? {
        fs::remove_file(&output)?;
    }
    drop(parent);
    fs::remove_dir(private)?;
    verified
}

pub(super) async fn record(route: &Route<'_>, review: &Reviewed, directory: &Path) {
    let mut memory = None;
    let mut failure = FailureStage::InputVerification;
    let (outcome, buffers) = observe(route, review, directory, &mut memory, &mut failure)
        .await
        .unwrap_or_else(|_| {
            (
                json!({"status":"encode_unverified","reason":failure.reason()}),
                None,
            )
        });
    let memory = memory.map_or_else(
        || json!({"status":"unavailable"}),
        |sample| json!({"status":"observed","free_mib":sample.free_mib,"total_mib":sample.total_mib}),
    );
    let buffers = buffers.map_or_else(
        || json!({"status":"not_measured"}),
        |observed| {
            json!({"status":"observed","successful_bitstream_slots":observed.slots,
            "effective_async_depth":observed.async_depth})
        },
    );
    let report = json!({
        "schema_version":2,
        "scope":"reviewed_nvenc_component_observation",
        "application_sha256":hex::encode(route.application_sha256),
        "plan_sha256":review.plan.hash,
        "fixture_sha256":route.fixture_sha256,
        "ffmpeg_sha256":route.ffmpeg_sha256,
        "ffprobe_sha256":route.ffprobe_sha256,
        "profile":PROFILE,
        "prelaunch_device_memory":{
            "scope":"selected_device_wide","timing":"before_native_spawn_request","sample":memory
        },
        "effective_encoder_buffers":{"scope":"ffmpeg_cuda_h264_nvenc_output", "sample":buffers},
        "device_memory_headroom":"not_measured",
        "qualifies_release":false,
        "observation":outcome
    });
    if write_report(
        &route
            .output
            .join("owner-nvenc-reviewed-component-observation.json"),
        &report,
    )
    .is_err()
    {
        eprintln!("Could not write the reviewed NVIDIA component observation");
    }
}
