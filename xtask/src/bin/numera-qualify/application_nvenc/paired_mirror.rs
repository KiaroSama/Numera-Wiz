//! Observe the same bounded mirror objective on the two existing reviewed routes.
use super::{Route, owner_proof, reviewed_profile};
use crate::{
    application_lifecycle::owner::Owner,
    compute::{owner_outcome, string, text},
    owner_case_inputs::packaged_nvenc,
    windows::{hash_bytes, hash_file},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    avc_export::{ComputePolicy, Encode, VerifiedQualityObjective},
    preview::nvdec::valid_sha256,
    records::JobState,
    views::{JobView, PlanReview},
};
use nw_platform::{
    files::DirectoryStamp,
    security::{private_directory, write_private},
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

#[path = "paired_mirror/oracle.rs"]
mod oracle;

const REPORT: &str = "owner-application-paired-h264-mirror-observation.json";
const MAX_REPORT_BYTES: usize = 16 * 1024;
const OBJECTIVE: VerifiedQualityObjective = VerifiedQualityObjective::H264SdrMirrorV1;

#[derive(Clone, Copy)]
enum Compute {
    Cpu,
    Nvidia,
}

impl Compute {
    fn name(self) -> &'static str {
        match self {
            Self::Cpu => "verified-cpu",
            Self::Nvidia => "strict-nvenc",
        }
    }

    fn settings(self, route: &Route<'_>) -> Result<Value> {
        let mut settings = packaged_nvenc::settings(Some(route.device.device.as_str()));
        if matches!(self, Self::Cpu) {
            settings["compute"] = serde_json::to_value(ComputePolicy::CpuVerified {
                objective: OBJECTIVE,
            })?;
        }
        let typed: Encode = serde_json::from_value(settings)?;
        typed.validate()?;
        Ok(serde_json::to_value(typed)?)
    }

    fn reviewed(self, argv: &[String]) -> bool {
        if argv.len() > 150
            || argv.iter().any(|arg| arg.len() > 512)
            || argv.last().map(String::as_str) != Some("@owned_staging@")
        {
            return false;
        }
        let pair = |key: &str, value: &str| {
            let mut found = argv.windows(2).filter(|args| args[0] == key);
            found.next().is_some_and(|args| args[1] == value) && found.next().is_none()
        };
        if !pair("-map", "0:0")
            || !pair("-fps_mode:v", "passthrough")
            || !pair("-enc_time_base:v", "1/1000")
        {
            return false;
        }
        match self {
            Self::Nvidia => {
                reviewed_profile(argv)
                    && packaged_nvenc::REQUIRED_ARGUMENTS
                        .iter()
                        .all(|[key, value]| *key == "-f" || pair(key, value))
            }
            Self::Cpu => {
                pair("-c:v", "libx264")
                    && pair("-crf", "18")
                    && pair("-bf", "0")
                    && pair("-profile:v", "high")
                    && pair("-pix_fmt", "yuv420p")
                    && pair("-hwaccel", "none")
                    && pair("-frames:v", "7")
                    && pair("-fs", "1048576")
                    && pair(
                        "-filter:v",
                        "hflip,setsar=1/1:max=65535,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
                    )
                    && argv.iter().all(|arg| {
                        !matches!(
                            arg.as_str(),
                            "-init_hw_device" | "-filter_hw_device" | "h264_nvenc" | "cuda"
                        )
                    })
            }
        }
    }
}

struct Trial<'a, 'route> {
    route: &'a Route<'route>,
    compute: Compute,
    directory: &'a Path,
    fixture: &'a Path,
    fixture_sha256: &'a str,
}

impl Trial<'_, '_> {
    async fn submit_and_check(
        &self,
        owner: &Owner<'_>,
        state: &Path,
        output: &Path,
    ) -> Result<(Value, (u64, String))> {
        let scope = owner
            .required(&["access", "replay-scope", "create", "--json"])
            .await?;
        let scope = string(&scope, "replay_scope")?;
        let asset = owner
            .required(&[
                "assets",
                "register",
                text(self.fixture)?,
                "--replay-scope",
                scope,
                "--idempotency-key",
                "paired-mirror-source",
            ])
            .await?;
        ensure!(
            asset["identity"]["sha256"] == self.fixture_sha256,
            "The packaged owner registered a different mirror fixture"
        );
        let asset = string(&asset, "id")?;
        let settings = self.compute.settings(self.route)?;
        let request = json!({"asset_id":asset,"output":text(output)?,"settings":settings});
        let path = self.directory.join("encode-request.json");
        write_private(&path, &serde_json::to_vec(&request)?, false)?;
        let planned = owner
            .call_query(&["media", "encode", "--file", text(&path)?], 30)
            .await;
        fs::remove_file(path)?;
        let planned = planned?.0.result.context("Missing paired mirror review")?;
        let (retained, _) = owner
            .call_query(&["plans", "inspect", string(&planned, "id")?], 15)
            .await?;
        let review: PlanReview =
            serde_json::from_value(retained.result.context("Missing retained mirror plan")?)?;
        let argv = review
            .argv_template
            .as_deref()
            .context("Missing reviewed mirror arguments")?;
        let binding = matches!(self.compute, Compute::Nvidia).then_some(&self.route.device);
        ensure!(
            review.schema_version == 2
                && !review.rights_redacted
                && planned["id"] == review.id
                && planned["hash"] == review.hash
                && valid_sha256(&review.hash)
                && review.source.id == asset
                && review.source_sha256 == self.fixture_sha256
                && review.source_path.as_deref() == Some(text(self.fixture)?)
                && review.output_path.as_deref() == Some(text(output)?)
                && review.nvidia_binding.as_ref() == binding
                && review.ffmpeg.sha256 == self.route.ffmpeg_sha256
                && review.ffprobe.sha256 == self.route.ffprobe_sha256
                && serde_json::to_value(&review.avc_export)? == settings
                && self.compute.reviewed(argv)
                && !output.try_exists()?,
            "The retained mirror plan differs from the reviewed profile, device, fixture or output"
        );

        let approval = owner_proof::submit(owner, &review, scope, "paired-mirror-approval").await?;
        let job_id = approval.job_id.as_str();
        let (finished, _) = owner
            .call_query(&["jobs", "wait", job_id, "--timeout-seconds", "45"], 55)
            .await?;
        let job: JobView =
            serde_json::from_value(finished.result.context("Missing settled mirror job")?)?;
        let prepared = job
            .prepared_stages
            .as_deref()
            .and_then(|stages| stages.first())
            .context("Missing actual mirror encode stage")?;
        let native_closure = match self.compute {
            Compute::Nvidia => {
                let (_, closure) =
                    owner_proof::settled_stage(self.route, state, &review, &job, job_id)?;
                Some(closure)
            }
            Compute::Cpu => {
                ensure!(
                    job.native_nvidia_closure.is_none()
                        && job.verification.as_ref().is_some_and(|summary| {
                            summary.contains("Verified six horizontally mirrored SDR pictures")
                        }),
                    "The CPU mirror lacks its runtime quality verification"
                );
                None
            }
        };
        let owned = owner_proof::owned_payload(prepared, self.directory)
            .context("The actual mirror stage does not use its owned payload")?;
        ensure!(
            job.id == job_id
                && job.state == JobState::Succeeded
                && job.error.is_none()
                && job.plan.id == review.id
                && job.plan.hash == review.hash
                && job.plan.nvidia_binding.as_ref() == binding
                && prepared.len() == argv.len()
                && prepared.iter().zip(argv).all(|(after, before)| {
                    if before == "@owned_staging@" {
                        owned == Path::new(after)
                    } else {
                        before == after
                    }
                }),
            "The settled mirror job or actual argv differs from the approved plan"
        );
        let encoded =
            owner_proof::artifact(owner, job_id, &review, &job, output, oracle::BYTES_LIMIT)
                .await?;
        Ok((
            json!({
                "plan_id":review.id,"plan_sha256":review.hash,
                "settings_sha256":hash_bytes(&serde_json::to_vec(&settings)?),"reviewed_argv_sha256":hash_bytes(&serde_json::to_vec(argv)?),
                "prepared_argv_sha256":hash_bytes(&serde_json::to_vec(prepared)?),
                "job_id":job_id,"approval_receipt_id":approval.receipt_id,
                "original_approval_response_sha256":approval.response_sha256,"native_nvidia_closure":native_closure,
                "artifact_id":format!("job-{job_id}"),
            }),
            encoded,
        ))
    }

    async fn observe(&self, ffmpeg: &Path, ffprobe: &Path, source: &[u8]) -> Result<Value> {
        let state = self.directory.join("state");
        let output = self.directory.join("mirror.mkv");
        let app_sha = hex::encode(self.route.application_sha256);
        let (result, closed) = owner_outcome(
            self.route.app,
            self.route.application_sha256,
            &state,
            async {
                let owner = Owner::open(self.route.app, &app_sha, &state)?;
                tokio::time::timeout(
                    Duration::from_secs(136),
                    self.submit_and_check(&owner, &state, &output),
                )
                .await
                .context("The candidate mirror approval and execution exceeded its bound")?
            },
        )
        .await?;
        let (execution, encoded) = result?;
        let closure = owner_proof::owner_closed(&closed)?;
        let stream = oracle::clock(ffprobe, &output).await?;
        let pixels = oracle::pixels(ffmpeg, &output).await?;
        let measurements = oracle::compare(source, &pixels)?;
        ensure!(
            oracle::identity(&output)? == encoded,
            "The packaged mirror artifact changed during independent readback"
        );
        Ok(json!({
            "execution":execution,"owner_closure":closure,
            "output":{"bytes":encoded.0,"sha256":encoded.1,"decoded_sha256":hash_bytes(&pixels),"stream":stream},
            "mirror_measurements":measurements,
        }))
    }
}

async fn observe(route: &Route<'_>, work: &Path) -> Result<Value> {
    let ffmpeg = route.bin.join("ffmpeg.exe");
    let ffprobe = route.bin.join("ffprobe.exe");
    let app_sha = hex::encode(route.application_sha256);
    let check_tools = || -> Result<()> {
        ensure!(
            hash_file(route.app)?.1 == app_sha
                && hash_file(&ffmpeg)?.1 == route.ffmpeg_sha256
                && hash_file(&ffprobe)?.1 == route.ffprobe_sha256,
            "The paired mirror uses changed candidate or media components"
        );
        Ok(())
    };
    check_tools()?;
    let fixture = work.join("source.mkv");
    oracle::fixture(&ffmpeg, &fixture).await?;
    let source_id = oracle::identity(&fixture)?;
    let stream = oracle::clock(&ffprobe, &fixture).await?;
    let source = oracle::pixels(&ffmpeg, &fixture).await?;
    ensure!(
        oracle::compare(&source, &source).is_err(),
        "The paired mirror source does not distinguish the wrong orientation"
    );
    let mut routes = serde_json::Map::new();
    for compute in [Compute::Cpu, Compute::Nvidia] {
        let directory = private_directory(&work.join(compute.name()))?;
        let trial = Trial {
            route,
            compute,
            directory: &directory,
            fixture: &fixture,
            fixture_sha256: &source_id.1,
        };
        let observed = trial
            .observe(&ffmpeg, &ffprobe, &source)
            .await
            .with_context(|| format!("{} mirror observation failed", compute.name()))?;
        routes.insert(compute.name().to_owned(), observed);
        check_tools()?;
        ensure!(
            oracle::identity(&fixture)? == source_id,
            "The source changed between the paired mirror observations"
        );
    }
    Ok(json!({
        "status":"exercised","fixture":{"sha256":source_id.1,"bytes":source_id.0,
            "decoded_sha256":hash_bytes(&source),"stream":stream},
        "clock":{"time_base":"1/1000","ticks":oracle::CLOCK,"frame_duration_ticks":40},
        "max_plane_mse":oracle::MAX_MSE,"max_sample_error":oracle::MAX_SAMPLE_ERROR,
        "unmirrored_control_rejected":true,"routes":routes,
    }))
}

pub(super) async fn record(route: &Route<'_>, bundle: &Value, family: &Value) -> Result<()> {
    let parent = owner_proof::verify_parent(route, bundle, family)?;
    let root = DirectoryStamp::capture_resolved(route.output)?;
    let work_path = root.path().join("paired-h264-mirror-work");
    fs::create_dir(&work_path)?;
    let work = private_directory(&work_path)?;
    let observed = observe(route, &work).await.unwrap_or_else(|error| {
        eprintln!("Paired H.264 mirror observation failed. {error:#}");
        json!({"status":"failed","reason":"The two settled owner routes and independent picture objective did not both pass"})
    });
    let final_parent = owner_proof::verify_parent(route, bundle, family)?;
    ensure!(
        parent.invocation == final_parent.invocation
            && parent.device_sha256 == final_parent.device_sha256,
        "The authenticated owner preflight changed while running the paired mirror"
    );
    let report = json!({
        "schema_version":1,"scope":"owner_packaged_paired_h264_mirror_observation",
        "objective":OBJECTIVE,"identity":family,"invocation_id":parent.invocation,
        "device_policy_sha256":bundle["device_policy_sha256"],"device_sha256":parent.device_sha256,
        "nvidia_binding_sha256":hash_bytes(&serde_json::to_vec(&route.device)?),
        "ffmpeg_sha256":route.ffmpeg_sha256,"ffprobe_sha256":route.ffprobe_sha256,
        "recorded_epoch_seconds":nw_platform::epoch_seconds(),"observation":observed,
        "release_qualified":false,
    });
    let mut data = serde_json::to_vec_pretty(&report)?;
    data.push(b'\n');
    ensure!(
        data.len() <= MAX_REPORT_BYTES,
        "The paired mirror observation exceeds its report byte limit"
    );
    root.revalidate()?;
    write_private(&root.path().join(REPORT), &data, false)?;
    Ok(())
}
