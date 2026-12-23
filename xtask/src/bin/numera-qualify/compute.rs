//! Observations from the candidate's durable CPU export and cancellation commands.
use crate::{
    application_lifecycle::owner::Owner,
    decode::{HEIGHT, WIDTH},
    overlap::{QualificationCharge, witnessed_result},
    windows::{hash_file, run, run_app},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    artifacts::ArtifactManifest, capabilities::CapabilityReport, execution::DeadlinePolicy,
    media_execution::exact, records::JobState,
};
use nw_platform::process::{
    ClosedSession, MediaProcessSession, SeekableInvocationSpec, SessionPolicy, StdoutMode,
};
use serde_json::{Value, json};
use std::{
    fs,
    future::Future,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[path = "compute/reference.rs"]
mod reference;
pub(super) use reference::{exercise as exercise_reference, record as record_reference};

#[path = "compute/profile_refusal.rs"]
mod profile_refusal;
pub(super) use profile_refusal::exercise as exercise_profile_refusal;

#[path = "compute/required_rejection.rs"]
mod required_rejection;
pub(super) use required_rejection::record as record_required_rejection;

const CPU_FIXTURE: &str = "h264_8bit.mkv";
const JSON_LIMIT: usize = 1024 * 1024;

pub(super) fn text(path: &Path) -> Result<&str> {
    path.to_str().context("Qualification path must use UTF-8")
}

pub(super) fn string<'a>(record: &'a Value, name: &str) -> Result<&'a str> {
    record[name]
        .as_str()
        .with_context(|| format!("Missing qualification {name}"))
}

struct Queue<'a> {
    app: &'a Path,
    state: &'a Path,
    scope: &'a str,
    asset: &'a str,
    component: &'a str,
}

enum Cancellation {
    Accepted(JobState),
    AlreadyTerminal(JobState),
    PublicationFenced,
}

struct Plan {
    id: String,
    hash: String,
    output: PathBuf,
    reviewed: Value,
}

impl Plan {
    fn verify_job(&self, job_id: &str, job: &Value) -> Result<()> {
        ensure!(
            job["id"] == job_id && job["plan"]["id"] == self.id && job["plan"]["hash"] == self.hash,
            "Native job does not match the exact reviewed plan"
        );
        Ok(())
    }
}

impl Queue<'_> {
    async fn request(&self, args: &[&str]) -> Result<Value> {
        run_app(self.app, self.state, args).await
    }

    fn encode_request(&self, output: &Path) -> Result<Value> {
        Ok(json!({
            "asset_id": self.asset,
            "output": text(output)?,
            "settings": {
                "video_stream": 0, "container": "mp4", "crf": 18,
                "preset": "balanced", "audio": {"kind": "drop"}
            }
        }))
    }

    // The full typed request must fail at the required-device admission boundary.
    async fn gpu_request_is_rejected(&self, directory: &Path) -> Result<()> {
        let output = directory.join("unavailable-gpu.mkv");
        let request = directory.join("unavailable-gpu.json");
        let request_body = json!({
            "api_version": 1, "request_id": "owner-cpu-negative",
            "command": {"id":"media.encode","version":1},
            "params": {"asset_id":self.asset,"output":text(&output)?,"settings":{
                "video_stream":0,"container":"matroska","preset":"balanced",
                "audio":{"kind":"drop"},"compute":{"mode":"gpu_required",
                    "device":"GPU-8932f937-d72c-4106-c12f-20bd9faed9f6",
                    "stages":["encode"],"profile":"h264_nvenc_cqp18"}
            }}
        });
        fs::write(&request, serde_json::to_vec(&request_body)?)?;
        let args = [
            "--data-dir",
            text(self.state)?,
            "request",
            "--file",
            text(&request)?,
        ]
        .map(String::from);
        let refusal = nw_platform::process::run(
            self.app,
            &args,
            Duration::from_secs(30),
            JSON_LIMIT,
            CancellationToken::new(),
        )
        .await
        .err()
        .context("Unapproved GPU execution was accepted")?;
        ensure!(
            refusal.code == "PROCESS_FAILED"
                && refusal.message.contains("GPU_ROUTE_UNAVAILABLE")
                && !output.try_exists()?,
            "The strict request did not reach the GPU admission boundary"
        );
        Ok(())
    }

    async fn plan(&self, directory: &Path, name: &str) -> Result<Plan> {
        let output = directory.join(format!("{name}.mp4"));
        let request = directory.join(format!("{name}.json"));
        let body = self.encode_request(&output)?;
        self.reviewed_plan(output, &request, &body).await
    }

    async fn reviewed_plan(&self, output: PathBuf, request: &Path, body: &Value) -> Result<Plan> {
        fs::write(request, serde_json::to_vec(body)?)?;
        let planned = self
            .request(&["media", "encode", "--file", text(request)?])
            .await?;
        let id = string(&planned, "id")?.to_owned();
        let reviewed = self.request(&["plans", "inspect", &id]).await?;
        let argv = reviewed["argv_template"]
            .as_array()
            .context("Missing reviewed CPU argv")?;
        ensure!(
            argv.windows(2)
                .any(|pair| pair[0] == "-c:v" && pair[1] == "libx264")
                && argv
                    .iter()
                    .all(|item| item != "-hwaccel" && item != "-init_hw_device")
                && reviewed["ffmpeg"]["sha256"] == self.component
                && reviewed["hash"] == planned["hash"],
            "Reviewed export did not identify the exact software H.264 route"
        );
        Ok(Plan {
            id,
            hash: string(&reviewed, "hash")?.to_owned(),
            output,
            reviewed,
        })
    }

    async fn submit(&self, plan: &Plan, key: &str) -> Result<String> {
        let accepted = self
            .request(&[
                "jobs",
                "submit",
                "--plan",
                &plan.id,
                "--plan-hash",
                &plan.hash,
                "--replay-scope",
                self.scope,
                "--idempotency-key",
                key,
            ])
            .await?;
        Ok(string(&accepted, "job_id")?.to_owned())
    }

    async fn wait(&self, job: &str) -> Result<Value> {
        self.request(&["jobs", "wait", job, "--timeout-seconds", "45"])
            .await
    }

    async fn cancel(&self, owner: &Owner<'_>, job: &str, key: &str) -> Result<Cancellation> {
        let (response, _) = owner
            .call_response(
                &[
                    "jobs",
                    "cancel",
                    job,
                    "--replay-scope",
                    self.scope,
                    "--idempotency-key",
                    key,
                ],
                30,
            )
            .await?;
        if let Some(error) = response.error {
            ensure!(
                error.code == "CANCELLATION_TOO_LATE" && !error.retryable,
                "Native cancellation was refused ({})",
                error.code
            );
            return Ok(Cancellation::PublicationFenced);
        }
        let result = response
            .result
            .context("Native cancellation omitted its typed result")?;
        let state: JobState = serde_json::from_value(result["state"].clone())?;
        let requested = result["cancel_requested"]
            .as_bool()
            .context("Native cancellation omitted its acceptance flag")?;
        ensure!(
            result["job_id"] == job
                && result.as_object().is_some_and(|result| result.len() == 3)
                && response
                    .receipt_id
                    .is_some_and(|receipt| !receipt.is_empty()),
            "Native cancellation did not return a durable receipt for the exact job"
        );
        if requested {
            ensure!(
                matches!(
                    state,
                    JobState::Cancelled | JobState::Running | JobState::Verifying
                ),
                "Native cancellation returned an unexpected accepted phase"
            );
            Ok(Cancellation::Accepted(state))
        } else {
            ensure!(
                state.terminal(),
                "An unaccepted native cancellation returned an active phase"
            );
            Ok(Cancellation::AlreadyTerminal(state))
        }
    }

    async fn observe_terminal(&self, id: &str) -> Result<Value> {
        tokio::time::timeout(Duration::from_secs(45), async {
            loop {
                let current = self.request(&["jobs", "inspect", id]).await?;
                ensure!(current["id"] == id, "Native job identity changed");
                let state: nw_domain::records::JobState =
                    serde_json::from_value(current["state"].clone())?;
                if state.terminal() {
                    return Ok(current);
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
        .await
        .context("The cancellable job did not settle")?
    }

    async fn verify_export(
        &self,
        job_id: &str,
        job: &Value,
        plan: &Plan,
        ffprobe: &Path,
    ) -> Result<Value> {
        plan.verify_job(job_id, job)?;
        let resource = format!("job-{job_id}");
        let manifest: ArtifactManifest = serde_json::from_value(
            self.request(&["artifacts", "manifest", "--artifact-id", &resource])
                .await?,
        )?;
        let (bytes, digest) = hash_file(&plan.output)?;
        ensure!(
            job["state"] == "succeeded"
                && job["artifact"]["sha256"] == digest
                && job["artifact"]["bytes"].as_str().map(exact).transpose()? == Some(bytes)
                && manifest.availability == "retained_published_object"
                && manifest.artifact_id == resource
                && manifest.job_id == job_id
                && manifest.plan_id == plan.id
                && exact(&manifest.encoded_byte_count)? == bytes
                && manifest.sha256 == digest,
            "Published CPU output does not match the exact reviewed job and artifact"
        );
        let args = [
            "-v",
            "error",
            "-count_packets",
            "-show_entries",
            "stream=codec_name,width,height,nb_read_packets",
            "-of",
            "json",
            "-i",
            text(&plan.output)?,
        ]
        .map(String::from);
        let observation: Value = serde_json::from_slice(&run(ffprobe, &args, 15, 8192).await?)?;
        ensure!(
            observation["streams"]
                == json!([{"codec_name":"h264","width":WIDTH,"height":HEIGHT,"nb_read_packets":"6"}]),
            "Published CPU media differs in codec, size or packet count"
        );
        Ok(
            json!({"bytes": bytes, "sha256": digest, "plan_sha256": plan.hash, "output_stream": observation["streams"][0]}),
        )
    }
}

struct Registered {
    scope: String,
    id: String,
    fixture_sha256: String,
}

async fn register(app: &Path, state: &Path, fixture: &Path, key: &str) -> Result<Registered> {
    let scope = run_app(app, state, &["access", "replay-scope", "create", "--json"]).await?;
    let scope = string(&scope, "replay_scope")?;
    let registered = run_app(
        app,
        state,
        &[
            "assets",
            "register",
            text(fixture)?,
            "--replay-scope",
            scope,
            "--idempotency-key",
            key,
        ],
    )
    .await?;
    let (_, fixture_digest) = hash_file(fixture)?;
    ensure!(
        registered["identity"]["sha256"] == fixture_digest,
        "CPU admission changed the fixture"
    );
    Ok(Registered {
        scope: scope.into(),
        id: string(&registered, "id")?.into(),
        fixture_sha256: fixture_digest,
    })
}

async fn run_cases(
    app: &Path,
    application_sha256: [u8; 32],
    state: &Path,
    fixture: &Path,
    directory: &Path,
    ffprobe: &Path,
    component: &str,
) -> Result<Value> {
    let executable_sha256 = hex::encode(application_sha256);
    let owner = Owner::open(app, &executable_sha256, state)?;
    let registered = register(app, state, fixture, "cpu-source").await?;
    let queue = Queue {
        app,
        state,
        scope: &registered.scope,
        asset: &registered.id,
        component,
    };
    queue.gpu_request_is_rejected(directory).await?;
    let first = queue.plan(directory, "primary").await?;
    let second = queue.plan(directory, "cancellable").await?;
    let (job_a, job_b) = tokio::join!(
        queue.submit(&first, "submit-primary"),
        queue.submit(&second, "submit-cancellable")
    );
    let job_a = job_a?;
    let job_b = job_b?;
    ensure!(
        job_a != job_b,
        "Distinct native submissions returned the same job"
    );

    // A tiny real job may finish before the cancellation request reaches the owner.
    let requested = queue.cancel(&owner, &job_b, "cancel-second").await?;
    let first_job = queue.wait(&job_a).await?;
    let primary = queue
        .verify_export(&job_a, &first_job, &first, ffprobe)
        .await?;
    let finished = queue.observe_terminal(&job_b).await?;
    second.verify_job(&job_b, &finished)?;
    let cancellation = match requested {
        Cancellation::Accepted(state) => {
            ensure!(
                finished["state"] == "cancelled"
                    && finished["artifact"].is_null()
                    && !second.output.try_exists()?,
                "An accepted CPU cancellation did not settle without publication"
            );
            match state {
                JobState::Cancelled => {
                    json!({"status":"not_run","terminal":"cancelled","published":false,
                    "native_cancellation":"queued","accepted_state":"cancelled"})
                }
                JobState::Running => {
                    json!({"status":"not_run","terminal":"cancelled","published":false,
                    "native_cancellation":"dispatcher_admitted","accepted_state":"running"})
                }
                JobState::Verifying => {
                    let stages = finished["prepared_stages"]
                        .as_array()
                        .filter(|stages| !stages.is_empty())
                        .context("The cancelled verification lost its real execution witness")?;
                    ensure!(
                        finished["error"]["code"] == "CANCELLED",
                        "The active CPU verification did not settle as cancelled"
                    );
                    json!({"status":"supported_and_passed","terminal":"cancelled","published":false,
                        "native_cancellation":"active_verification","accepted_state":"verifying",
                        "terminal_code":finished["error"]["code"],"prepared_stage_count":stages.len()})
                }
                _ => anyhow::bail!("Unexpected accepted CPU cancellation phase"),
            }
        }
        unaccepted @ (Cancellation::PublicationFenced
        | Cancellation::AlreadyTerminal(JobState::Succeeded)) => {
            let disposition = if matches!(unaccepted, Cancellation::PublicationFenced) {
                "publication_fenced"
            } else {
                "already_completed"
            };
            let output = queue
                .verify_export(&job_b, &finished, &second, ffprobe)
                .await?;
            json!({"status":"not_run","terminal":"succeeded","output":output,"native_cancellation":disposition})
        }
        Cancellation::AlreadyTerminal(_) => {
            anyhow::bail!("CPU cancellation observed an unexpected terminal job")
        }
    };
    let after = queue.cancel(&owner, &job_a, "cancel-completed").await?;
    ensure!(
        matches!(after, Cancellation::AlreadyTerminal(JobState::Succeeded))
            && primary["sha256"] == hash_file(&first.output)?.1,
        "Post-publication cancellation changed the completed CPU delivery"
    );
    Ok(json!({
        "status": "supported_and_passed",
        "fixture_sha256": registered.fixture_sha256,
        "canonical_route": "media.encode",
        "reviewed_encoder": "libx264",
        "cpu_output": primary,
        "concurrent_request_admission": "two_distinct_accepted_jobs",
        "active_cancellation": cancellation,
        "completed_job_cancel_retained_output": true,
        "unavailable_required_gpu_rejected": true,
        "pending_gpu_cases": [
            {"id":crate::preflight_contract::GPU_PENDING[0],"status":"not_run","reason":"Approved native GPU execution needs matching device admission"},
            {"id":crate::preflight_contract::GPU_PENDING[1],"status":"not_run","reason":"Native encode exposes no equivalent GPU fallback policy"},
            {"id":crate::preflight_contract::GPU_PENDING[2],"status":"not_run","reason":"Native preview and export do not select a GPU filter route"},
            {"id":crate::preflight_contract::GPU_PENDING[3],"status":"not_run","reason":"Native owner has no device-budgeted GPU job route"}
        ]
    }))
}

pub(super) async fn exercise(
    app: &Path,
    application_sha256: [u8; 32],
    fixture_root: &Path,
    output: &Path,
    bin: &Path,
    components: &CapabilityReport,
    fixture_manifest: &Value,
) -> (Value, Value) {
    let input = fixture_root.join(CPU_FIXTURE);
    let reference = reference::exercise(
        app, application_sha256, &input, output, bin, components, fixture_manifest,
    )
    .await
    .unwrap_or_else(|_| {
        json!({"status":"supported_but_failed","reason":"CPU-only reference or native owner closure failed"})
    });
    let controls = exercise_controls(
        app, application_sha256, &input, output, &bin.join("ffprobe.exe"), &components.ffmpeg.sha256,
    )
    .await
    .unwrap_or_else(|error| {
        eprintln!("Native CPU preflight: {error:#}");
        json!({"status":"supported_but_failed","reason":"Native CPU export or independent verification failed"})
    });
    (controls, reference)
}

async fn exercise_controls(
    app: &Path,
    application_sha256: [u8; 32],
    fixture: &Path,
    output: &Path,
    ffprobe: &Path,
    component: &str,
) -> Result<Value> {
    let state = output.join("compute-state");
    let directory = output.join("cpu-compute");
    fs::create_dir(&directory)?;
    with_owner(
        app,
        application_sha256,
        &state,
        run_cases(
            app,
            application_sha256,
            &state,
            fixture,
            &directory,
            ffprobe,
            component,
        ),
    )
    .await
}

pub(super) async fn with_owner(
    app: &Path,
    application_sha256: [u8; 32],
    state: &Path,
    observe: impl Future<Output = Result<Value>>,
) -> Result<Value> {
    with_owner_closed(app, application_sha256, state, observe)
        .await
        .map(|(observed, _)| observed)
}

async fn with_owner_closed<T>(
    app: &Path,
    application_sha256: [u8; 32],
    state: &Path,
    observe: impl Future<Output = Result<T>>,
) -> Result<(T, ClosedSession)> {
    let (observed, closed) = owner_outcome(app, application_sha256, state, observe).await?;
    Ok((observed?, closed))
}

pub(super) async fn owner_outcome<T>(
    app: &Path,
    application_sha256: [u8; 32],
    state: &Path,
    observe: impl Future<Output = Result<T>>,
) -> Result<(Result<T>, ClosedSession)> {
    fs::create_dir(state)?;
    let stdin_path = state.join("qualification-owner-stdin");
    let stdin = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&stdin_path)?;
    let args = ["--data-dir", text(state)?, "__owner"].map(String::from);
    let stop = CancellationToken::new();
    let policy = SessionPolicy::byte_fixture()
        .with_stage_deadline(DeadlinePolicy::Finite { seconds: 180 })?;
    let service = async {
        MediaProcessSession::spawn_seekable(
            stdin,
            SeekableInvocationSpec {
                program: app.to_owned(),
                args: Vec::from(args),
                executable_sha256: application_sha256,
                profile_id: "qualification-native-owner-v1".into(),
                compute: None,
            },
            StdoutMode::Capture { limit: 8192 },
            policy,
            Box::new(QualificationCharge),
            stop.clone(),
        )
        .await?
        .finish()
        .await
    };
    let cases = async {
        let record = state.join("runtime/owner.json");
        tokio::time::timeout(Duration::from_secs(35), async {
            while !record.try_exists()? {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok::<(), std::io::Error>(())
        })
        .await
        .context("Candidate owner did not become ready")??;
        observe.await
    };
    tokio::pin!(service, cases);
    let (observed, terminal) = tokio::select! {
        result = &mut cases => {
            stop.cancel();
            (Some(result), service.await)
        }
        terminal = &mut service => (None, terminal),
    };
    let (status, closed) = witnessed_result(terminal)?;
    let observation = (|| {
        fs::remove_file(stdin_path)?;
        let observed =
            observed.context("The candidate owner ended before the application cases completed")?;
        ensure!(
            matches!(status, Err(error) if error.code == "CANCELLED"),
            "Could not confirm the candidate owner was cancelled"
        );
        observed
    })();
    Ok((observation, closed))
}
