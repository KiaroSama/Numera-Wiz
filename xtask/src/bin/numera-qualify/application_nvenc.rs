//! Candidate application observation for one reviewed H.264 NVENC profile.
use crate::{
    compute::{string, text, with_owner},
    decode::{h264_pixels, h264_stream},
    nvenc::measure_mirror,
    owner_case_inputs::packaged_nvenc,
    preflight_contract::{FRAMES, require_native_nvidia_closure},
    windows::{hash_bytes, hash_file, run_app, write_report},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    artifacts::ArtifactManifest,
    avc_export::NvidiaBinding,
    capabilities::{NvencObservations, Observation},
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

#[path = "application_nvenc/owner_proof.rs"]
pub(super) mod owner_proof;

#[path = "application_nvenc/paired_mirror.rs"]
mod paired_mirror;

#[path = "application_nvenc/precursor.rs"]
mod precursor;

pub(super) use packaged_nvenc::{CASE, PROFILE};
pub(super) const SCOPE: &str = "packaged_application_nvenc_observation";

pub(super) fn reviewed_profile(argv: &[String]) -> bool {
    packaged_nvenc::REQUIRED_ARGUMENTS
        .iter()
        .all(|&pair| argv.windows(2).any(|args| args == pair))
        && argv.iter().any(|arg| arg == packaged_nvenc::REQUIRED_FLAG)
        && argv
            .iter()
            .all(|arg| arg != packaged_nvenc::EXCLUDED_ENCODER)
}

pub(super) fn record(output: &Path, mut report: Value, product_case: Option<Value>) -> Result<()> {
    if let Some(product_case) = product_case {
        report["product_case"] = product_case;
    }
    ensure!(
        serde_json::to_vec_pretty(&report)?.len() < 32 * 1024,
        "Packaged NVENC report exceeds its output budget"
    );
    write_report(
        &output.join("owner-application-nvenc-observation.json"),
        &report,
    )
}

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

pub(super) struct Reviewed {
    pub(super) scope: String,
    pub(super) plan: PlanReview,
    pub(super) output: std::path::PathBuf,
    pub(super) request: Value,
}

impl Route<'_> {
    pub(super) async fn record_supplementals(
        &self,
        prerequisite: &NvencObservations,
        bundle: &Value,
        inputs: &Value,
        family: &Value,
    ) -> Result<()> {
        let caption = crate::decode::caption_parity::record_owner(
            self,
            prerequisite.h264_nvenc,
            bundle,
            inputs,
            family,
        )
        .await;
        let codecs = crate::decode::codec_owner::record(
            self,
            prerequisite.hevc_nvenc,
            bundle,
            inputs,
            family,
        )
        .await;
        let paired = paired_mirror::record(self, bundle, family).await;
        caption?;
        codecs?;
        paired
    }

    pub(super) async fn observe(
        &self,
        prerequisite: Observation,
        inputs: &Value,
        inputs_sha256: &str,
        fixture: &Value,
    ) -> Result<(Value, Option<Value>)> {
        if prerequisite != Observation::Exercised {
            let observed = if prerequisite == Observation::Unavailable {
                json!({"status":"unavailable_on_this_device","reason":"The H.264 NVENC prerequisite is unavailable"})
            } else {
                json!({"status":"not_run","reason":"The H.264 NVENC prerequisite did not pass"})
            };
            return Ok((observed, None));
        }
        let binding = packaged_nvenc::binding(inputs, inputs_sha256, fixture)?;
        let reference = binding
            .as_ref()
            .map(|_| string(fixture, "cpu_reference_sha256"))
            .transpose()?;
        let observed = self.exercise(reference).await.unwrap_or_else(|_| {
            json!({"status":"supported_but_failed",
                "reason":"Packaged application NVENC review, submission, or verification failed"})
        });
        let bound = binding.filter(|_| observed["status"] == "supported_and_passed");
        Ok((observed, bound))
    }

    async fn exercise(&self, reference: Option<&str>) -> Result<Value> {
        let state = self.output.join("nvenc-application-state");
        let directory = self.output.join("nvenc-application");
        fs::create_dir(&directory)?;
        with_owner(
            self.app,
            self.application_sha256,
            &state,
            self.run(&state, &directory, reference),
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
        let settings = packaged_nvenc::settings(Some(self.device.device.as_str()));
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

    async fn run(&self, state: &Path, directory: &Path, reference: Option<&str>) -> Result<Value> {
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
        let mut observed = self
            .verify_finished(&review, &job, &manifest, reference)
            .await?;
        observed["elapsed_ms"] = json!(started.elapsed().as_millis());
        Ok(observed)
    }

    pub(super) async fn verify_finished(
        &self,
        review: &Reviewed,
        job: &JobView,
        manifest: &ArtifactManifest,
        reference: Option<&str>,
    ) -> Result<Value> {
        let reviewed = &review.plan;
        let output = &review.output;
        let (encode, checks) = job
            .prepared_stages
            .as_deref()
            .and_then(<[_]>::split_first)
            .context("Missing actual encode stage")?;
        let checks = owner_proof::settled_probe_stages(reviewed, encode, checks)?;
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
        require_native_nvidia_closure(
            job.native_nvidia_closure.as_ref(),
            &job.id,
            &reviewed.hash,
            false,
        )?;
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
        ensure!(
            reference.is_none_or(|expected| hash_bytes(&source) == expected),
            "Decoded NVENC source differs from the protected software reference"
        );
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
