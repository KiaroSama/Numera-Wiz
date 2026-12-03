//! Candidate application observation for one reviewed H.264 NVENC profile.
use crate::{
    compute::{string, text, with_owner},
    decode::{h264_pixels, h264_stream},
    nvenc::measure_mirror,
    preflight_contract::FRAMES,
    windows::{hash_bytes, hash_file, run_app},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    artifacts::ArtifactManifest,
    avc_export::NvidiaBinding,
    records::JobState,
    views::{JobView, PlanReview},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[path = "application_nvenc/precursor.rs"]
mod precursor;

pub(super) const CASE: &str = "application_nvenc_h264_8bit";
pub(super) const SCOPE: &str = "packaged_application_nvenc_observation";
pub(super) const PROFILE: &str = "h264_nvenc_cqp18";

pub(super) struct Route<'a> {
    pub(super) app: &'a Path,
    pub(super) application_sha256: [u8; 32],
    pub(super) fixture: &'a Path,
    pub(super) fixture_sha256: &'a str,
    pub(super) output: &'a Path,
    pub(super) bin: &'a Path,
    pub(super) ffmpeg_sha256: &'a str,
    pub(super) ffprobe_sha256: &'a str,
    pub(super) device: NvidiaBinding,
}

pub(super) fn reviewed_profile(argv: &[String]) -> bool {
    [
        ["-init_hw_device", "cuda=qualified:0"],
        ["-filter_hw_device", "qualified"],
        ["-filter_buffered_frames", "8"],
        ["-hwaccel", "none"],
        ["-max_pixels", "2073600"],
        ["-drop_changed:0", "1"],
        ["-c:0", "h264"],
        ["-i", "fd:"],
        ["-c:v", "h264_nvenc"],
        ["-pix_fmt", "cuda"],
        ["-profile:v", "high"],
        ["-preset", "p4"],
        ["-tune", "hq"],
        ["-rc", "constqp"],
        ["-qp", "18"],
        ["-bf", "0"],
        ["-rc-lookahead", "0"],
        ["-surfaces", "4"],
        ["-delay", "3"],
        [
            "-filter:v",
            "hflip,setsar=1/1:max=65535,format=nv12,hwupload",
        ],
        ["-f", "matroska"],
    ]
    .into_iter()
    .all(|pair| argv.windows(2).any(|args| args == pair))
        && argv.iter().any(|arg| arg == "-xerror")
        && argv.iter().all(|arg| arg != "libx264")
}

pub(super) struct Reviewed {
    pub(super) scope: String,
    pub(super) plan: PlanReview,
    pub(super) output: std::path::PathBuf,
    pub(super) request: Value,
}

impl Route<'_> {
    pub(super) async fn exercise(&self) -> Result<Value> {
        let state = self.output.join("nvenc-application-state");
        let directory = self.output.join("nvenc-application");
        fs::create_dir(&directory)?;
        with_owner(
            self.app,
            self.application_sha256,
            &state,
            self.run(&state, &directory),
        )
        .await
    }

    pub(super) async fn review(
        &self,
        state: &Path,
        directory: &Path,
        fixture: &Path,
        fixture_sha256: &str,
    ) -> Result<Reviewed> {
        let scope = run_app(
            self.app,
            state,
            &["access", "replay-scope", "create", "--json"],
        )
        .await?;
        let scope = string(&scope, "replay_scope")?;
        let registered = run_app(
            self.app,
            state,
            &[
                "assets",
                "register",
                text(fixture)?,
                "--replay-scope",
                scope,
                "--idempotency-key",
                "nvenc-source",
            ],
        )
        .await?;
        ensure!(
            registered["identity"]["sha256"] == fixture_sha256,
            "Packaged application admitted a different fixture"
        );
        let settings = json!({
            "video_stream":0,"container":"matroska","preset":"balanced","audio":{"kind":"drop"},
            "picture":{"flip_horizontal":true},
            "compute":{"mode":"gpu_required","device":self.device.device.as_str(),
                "stages":["encode"],"profile":PROFILE}
        });
        let output = directory.join("owner-nvenc.mkv");
        let request = directory.join("request.json");
        let body = json!({"asset_id":string(&registered, "id")?,"output":text(&output)?,"settings":settings});
        fs::write(&request, serde_json::to_vec(&body)?)?;
        let planned = run_app(
            self.app,
            state,
            &["media", "encode", "--file", text(&request)?],
        )
        .await;
        fs::remove_file(&request)?;
        let planned = planned?;
        let id = string(&planned, "id")?;
        let reviewed: PlanReview =
            serde_json::from_value(run_app(self.app, state, &["plans", "inspect", id]).await?)?;
        ensure!(
            reviewed.id == id
                && planned["hash"] == reviewed.hash
                && reviewed.source_sha256 == fixture_sha256
                && reviewed.nvidia_binding.as_ref() == Some(&self.device)
                && reviewed.ffmpeg.sha256 == self.ffmpeg_sha256
                && reviewed.ffprobe.sha256 == self.ffprobe_sha256
                && reviewed
                    .argv_template
                    .as_deref()
                    .is_some_and(reviewed_profile),
            "Packaged application review did not bind the exact NVENC plan, device and fixture"
        );

        Ok(Reviewed {
            scope: scope.into(),
            plan: reviewed,
            output,
            request: body,
        })
    }

    async fn run(&self, state: &Path, directory: &Path) -> Result<Value> {
        let started = Instant::now();
        let review = self
            .review(state, directory, self.fixture, self.fixture_sha256)
            .await?;
        precursor::record(self, &review, directory).await;
        let reviewed = &review.plan;
        let id = &reviewed.id;
        let scope = &review.scope;
        let output = &review.output;
        let args = [
            "--data-dir",
            text(state)?,
            "jobs",
            "submit",
            "--plan",
            id,
            "--plan-hash",
            &reviewed.hash,
            "--replay-scope",
            scope,
            "--idempotency-key",
            "nvenc-submit",
        ]
        .map(String::from);
        let submitted = nw_platform::process::run(
            self.app,
            &args,
            Duration::from_secs(30),
            64 * 1024,
            CancellationToken::new(),
        )
        .await;
        let submitted = match submitted {
            Ok(response) => response.stdout,
            Err(error)
                if error.code == "PROCESS_FAILED"
                    && error.message.contains("GPU_ROUTE_UNAVAILABLE") =>
            {
                ensure!(
                    !output.try_exists()?,
                    "Rejected submission published an output"
                );
                return Ok(json!({
                    "status":"not_run","reason":"Product GPU submission is unavailable after successful plan review",
                    "fixture_sha256":self.fixture_sha256,"reviewed_profile":PROFILE,
                    "plan_sha256":reviewed.hash,"submission_error_code":"GPU_ROUTE_UNAVAILABLE",
                }));
            }
            Err(error) => anyhow::bail!("Packaged NVENC submission failed ({})", error.code),
        };
        let accepted: Value = serde_json::from_slice(&submitted)?;
        ensure!(
            accepted["ok"] == true,
            "NVENC submission has no successful receipt"
        );
        let job_id = string(&accepted["result"], "job_id")?;
        let job: JobView = serde_json::from_value(
            run_app(
                self.app,
                state,
                &["jobs", "wait", job_id, "--timeout-seconds", "45"],
            )
            .await?,
        )?;
        ensure!(job.id == job_id, "The packaged NVENC job identity changed");
        let artifact_id = format!("job-{job_id}");
        let manifest = serde_json::from_value(
            run_app(
                self.app,
                state,
                &["artifacts", "manifest", "--artifact-id", &artifact_id],
            )
            .await?,
        )?;
        let mut observed = self.verify_finished(&review, &job, &manifest).await?;
        observed["elapsed_ms"] = json!(started.elapsed().as_millis());
        Ok(observed)
    }

    pub(super) async fn verify_finished(
        &self,
        review: &Reviewed,
        job: &JobView,
        manifest: &ArtifactManifest,
    ) -> Result<Value> {
        let reviewed = &review.plan;
        let output = &review.output;
        let (encode, checks) = job
            .prepared_stages
            .as_deref()
            .and_then(<[_]>::split_first)
            .context("Missing actual encode stage")?;
        ensure!(
            job.state == JobState::Succeeded
                && job.error.is_none()
                && job.plan.hash == reviewed.hash
                && job.plan.nvidia_binding.as_ref() == Some(&self.device)
                && job
                    .verification
                    .as_ref()
                    .is_some_and(|summary| !summary.is_empty())
                && reviewed_profile(encode)
                && checks.len() >= 2
                && checks.iter().all(|args| {
                    args.first()
                        .and_then(|program| Path::new(program).file_name())
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.eq_ignore_ascii_case("ffprobe.exe"))
                }),
            "Settled application job did not retain the reviewed NVENC invocation"
        );
        let job_id = job.id.as_str();
        let artifact_id = format!("job-{job_id}");
        let artifact = job
            .artifact
            .as_ref()
            .context("Missing published NVENC artifact")?;
        let (bytes, digest) = hash_file(output)?;
        let expected_bytes = bytes.to_string();
        ensure!(
            manifest.availability == "retained_published_object"
                && manifest.artifact_id == artifact_id
                && manifest.job_id == job_id
                && manifest.plan_id == reviewed.id
                && manifest.sha256 == digest
                && artifact.sha256 == digest
                && manifest.encoded_byte_count == expected_bytes
                && artifact.bytes == manifest.encoded_byte_count
                && hash_file(self.fixture)?.1 == self.fixture_sha256,
            "Published bytes do not match the reviewed job, artifact or frozen fixture"
        );
        let ffmpeg = self.bin.join("ffmpeg.exe");
        let ffprobe = self.bin.join("ffprobe.exe");
        let stream = h264_stream(&ffprobe, output, FRAMES).await?;
        let source = h264_pixels(&ffmpeg, self.fixture).await?;
        let pixels = h264_pixels(&ffmpeg, output).await?;
        let errors = measure_mirror(&source, &pixels)?;
        ensure!(
            hash_file(output)? == (bytes, digest.clone())
                && hash_file(&ffmpeg)?.1 == self.ffmpeg_sha256
                && hash_file(&ffprobe)?.1 == self.ffprobe_sha256,
            "Independent verification inputs changed"
        );
        Ok(json!({
            "status":"supported_and_passed","fixture_sha256":self.fixture_sha256,
            "canonical_route":"media.encode","reviewed_profile":PROFILE,"plan_sha256":reviewed.hash,
            "tested_settings":{"compute":"gpu_required","stages":["encode"],"cpu_filter":"hflip",
                "profile":PROFILE,"container":"matroska","audio":"drop"},
            "output":{"bytes":bytes,"sha256":digest,"stream":stream,"decoded_sha256":hash_bytes(&pixels)},
            "independent_mirror_oracle":{"max_frame_mse":crate::preflight_contract::MAX_FRAME_MSE,
                "max_sample_error":crate::preflight_contract::MAX_SAMPLE_ERROR,"frames":errors},
        }))
    }
}
