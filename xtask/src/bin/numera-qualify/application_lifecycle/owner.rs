//! Bounded typed CLI observations under an unchanged packaged owner session.
use super::CLEANUP_BUDGET;
use crate::{
    application_nvenc::Reviewed,
    compute::{string, text},
    windows::hash_bytes,
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    DomainError,
    commands::{self, Response},
    projects::validate_id,
    views::JobView,
};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(PartialEq, Eq)]
pub(super) struct OwnerIdentity {
    pub(super) root: String,
    pub(super) epoch: String,
}

fn owner_identity(state: &Path, application: &str) -> Result<OwnerIdentity> {
    let path = state.join("runtime/owner.json");
    let bytes = nw_platform::security::read_private(&path, 16 * 1024)?;
    let value: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        value["build"] == application,
        "The active owner changed application build"
    );
    let root = string(&value, "root_id")?;
    let epoch = string(&value, "epoch")?;
    validate_id(root)?;
    validate_id(epoch)?;
    Ok(OwnerIdentity {
        root: root.into(),
        epoch: epoch.into(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    SubmissionUnavailable,
    CancellationTooLate,
    ArtifactUnavailable,
    RestrictedDevice,
}

impl Refusal {
    fn classify(problem: &nw_domain::DomainError) -> Option<Self> {
        if problem.code != "PROCESS_FAILED" {
            return None;
        }
        let mut line = problem
            .message
            .lines()
            .find(|line| line.contains("[ERROR] Operation failed code="))?;
        line = line.split_once("[ERROR] Operation failed code=")?.1;
        match line.split_whitespace().next()? {
            "GPU_ROUTE_UNAVAILABLE" => Some(Self::SubmissionUnavailable),
            "CANCELLATION_TOO_LATE" => Some(Self::CancellationTooLate),
            "ARTIFACT_UNAVAILABLE" => Some(Self::ArtifactUnavailable),
            "PERMISSION_DENIED"
                if line
                    .contains("A required NVIDIA device must be selected by the local owner") =>
            {
                Some(Self::RestrictedDevice)
            }
            _ => None,
        }
    }
}

pub(crate) struct Owner<'a> {
    app: &'a Path,
    application_sha256: &'a str,
    state: &'a Path,
    pub(super) identity: OwnerIdentity,
}

impl<'a> Owner<'a> {
    pub(crate) fn open(
        app: &'a Path,
        application_sha256: &'a str,
        state: &'a Path,
    ) -> Result<Self> {
        Ok(Self {
            app,
            application_sha256,
            state,
            identity: owner_identity(state, application_sha256)?,
        })
    }

    pub(super) fn check(&self) -> Result<()> {
        ensure!(
            self.identity == owner_identity(self.state, self.application_sha256)?,
            "The packaged owner session changed during the observation"
        );
        Ok(())
    }

    pub(crate) async fn call(
        &self,
        args: &[&str],
        seconds: u64,
    ) -> Result<Result<Response, Refusal>> {
        self.check()?;
        let args = ["--data-dir", text(self.state)?]
            .into_iter()
            .chain(args.iter().copied())
            .map(String::from)
            .collect::<Vec<_>>();
        let reply = nw_platform::process::run(
            self.app,
            &args,
            Duration::from_secs(seconds),
            256 * 1024,
            CancellationToken::new(),
        )
        .await;
        self.check()?;
        match reply {
            Ok(output) => {
                let response: Response = serde_json::from_slice(&output.stdout)?;
                ensure!(
                    response.ok && response.error.is_none() && response.result.is_some(),
                    "The packaged CLI omitted a successful typed result"
                );
                Ok(Ok(response))
            }
            Err(problem) => match Refusal::classify(&problem) {
                Some(refusal) => Ok(Err(refusal)),
                None => anyhow::bail!(
                    "The packaged CLI did not return a recognized observation ({})",
                    problem.code
                ),
            },
        }
    }

    pub(crate) async fn call_preview(&self, args: &[&str], seconds: u64) -> Result<Response> {
        self.call_query(args, seconds)
            .await
            .map(|(response, _)| response)
    }

    /// Check the typed CLI response and identify the exact stdout bytes.
    pub(crate) async fn call_query(
        &self,
        args: &[&str],
        seconds: u64,
    ) -> Result<(Response, String)> {
        let (response, digest) = self.call_response(args, seconds).await?;
        ensure!(
            response.receipt_id.is_none(),
            "A packaged query acquired a mutation receipt"
        );
        Ok((response, digest))
    }

    pub(crate) async fn call_response(
        &self,
        args: &[&str],
        seconds: u64,
    ) -> Result<(Response, String)> {
        const RESPONSE_LIMIT: usize = 256 * 1024;
        self.check()?;
        let args = ["--data-dir", text(self.state)?]
            .into_iter()
            .chain(args.iter().copied())
            .map(String::from)
            .collect::<Vec<_>>();
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let captured = bytes.clone();
        let process = nw_platform::process::stream_with_output_limits(
            self.app,
            &args,
            Duration::from_secs(seconds),
            8192,
            Box::new(move |chunk| {
                let mut captured = captured.lock().map_err(|_| {
                    DomainError::new(
                        "PROCESS_CAPTURE_FAILED",
                        "Packaged query output lock failed",
                    )
                })?;
                if captured.len().saturating_add(chunk.len()) > RESPONSE_LIMIT {
                    return Err(DomainError::new(
                        "RESOURCE_LIMIT",
                        "The packaged query output exceeded its byte limit",
                    ));
                }
                captured.extend_from_slice(chunk);
                Ok(())
            }),
            CancellationToken::new(),
        )
        .await;
        self.check()?;
        let exit = match process {
            Ok(output) => output
                .exit_code
                .context("The packaged CLI returned no process exit")?,
            Err(cause) if cause.code == "PROCESS_FAILED" => cause
                .message
                .strip_prefix("Child exit Some(")
                .and_then(|status| status.split_once("); bounded diagnostics: "))
                .and_then(|(status, _)| status.parse::<i32>().ok())
                .filter(|status| *status != 0)
                .context("The supervised packaged CLI returned no exact failed exit")?,
            Err(cause) => return Err(cause.into()),
        };
        let succeeded = exit == 0;
        let bytes = Arc::try_unwrap(bytes)
            .map_err(|_| anyhow::anyhow!("The packaged query output did not settle"))?
            .into_inner()
            .map_err(|_| anyhow::anyhow!("The packaged query output lock failed"))?;
        let response: Response = serde_json::from_value(commands::decode_json(&bytes)?)?;
        ensure!(
            !response.request_id.is_empty()
                && (succeeded || response.receipt_id.is_none())
                && response.ok == succeeded
                && response.result.is_some() == succeeded
                && response
                    .error
                    .as_ref()
                    .map_or(0, |error| i32::from(error.exit_code()))
                    == exit,
            "The packaged process exit and typed result differ"
        );
        Ok((response, hash_bytes(&bytes)))
    }

    pub(crate) async fn required(&self, args: &[&str]) -> Result<Value> {
        let response = self
            .call(args, 12)
            .await?
            .map_err(|why| anyhow::anyhow!("Unexpected packaged CLI refusal ({why:?})"))?;
        response.result.context("Missing packaged CLI result")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Accepted {
    pub(super) job_id: String,
    pub(super) receipt_id: String,
}

pub(super) struct Attempt<'a> {
    pub(super) owner: &'a Owner<'a>,
    pub(super) review: &'a Reviewed,
}

impl Attempt<'_> {
    pub(super) async fn submit(&self, key: &str) -> Result<Result<Accepted, Refusal>> {
        let plan = &self.review.plan;
        let reply = self
            .owner
            .call(
                &[
                    "jobs",
                    "submit",
                    "--plan",
                    &plan.id,
                    "--plan-hash",
                    &plan.hash,
                    "--replay-scope",
                    &self.review.scope,
                    "--idempotency-key",
                    key,
                ],
                12,
            )
            .await?;
        let response = match reply {
            Ok(value) => value,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let result = response
            .result
            .context("The durable submission has no result")?;
        let job_id = string(&result, "job_id")?;
        validate_id(job_id)?;
        let receipt_id = response
            .receipt_id
            .context("Missing durable submission receipt")?;
        validate_id(&receipt_id)?;
        Ok(Ok(Accepted {
            job_id: job_id.into(),
            receipt_id,
        }))
    }

    pub(super) async fn inspect(&self, id: &str) -> Result<JobView> {
        validate_id(id)?;
        let job: JobView =
            serde_json::from_value(self.owner.required(&["jobs", "inspect", id]).await?)?;
        let plan = &self.review.plan;
        ensure!(
            job.id == id
                && job.plan.id == plan.id
                && job.plan.hash == plan.hash
                && job.plan.source_sha256 == plan.source_sha256
                && job.plan.nvidia_binding == plan.nvidia_binding
                && job.plan.ffmpeg.sha256 == plan.ffmpeg.sha256
                && job.plan.ffprobe.sha256 == plan.ffprobe.sha256,
            "The observed job does not match its root's reviewed plan"
        );
        Ok(job)
    }

    pub(super) async fn terminal(&self, id: &str, timeout: Duration) -> Result<JobView> {
        tokio::time::timeout(timeout, async {
            loop {
                let job = self.inspect(id).await?;
                if job.state.terminal() {
                    return Ok(job);
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .context("The packaged job did not settle within its observation budget")?
    }

    pub(super) async fn cancel(&self, id: &str, key: &str) -> Result<Option<String>> {
        let reply = self
            .owner
            .call(
                &[
                    "jobs",
                    "cancel",
                    id,
                    "--replay-scope",
                    &self.review.scope,
                    "--idempotency-key",
                    key,
                ],
                10,
            )
            .await?;
        match reply {
            Ok(reply) => {
                let result = reply.result.context("Missing cancellation result")?;
                let receipt = reply
                    .receipt_id
                    .context("Missing durable cancellation receipt")?;
                validate_id(&receipt)?;
                ensure!(
                    result["job_id"] == id,
                    "The cancellation receipt belongs to a different job"
                );
                let requested = result["cancel_requested"]
                    .as_bool()
                    .context("Cancellation request was not classified")?;
                Ok(requested.then_some(receipt))
            }
            Err(Refusal::CancellationTooLate) => Ok(None),
            Err(why) => anyhow::bail!("Unexpected packaged cancellation refusal ({why:?})"),
        }
    }

    pub(super) async fn unpublished(&self, job: &JobView) -> Result<()> {
        ensure!(
            job.artifact.is_none() && !self.review.output.try_exists()?,
            "A rejected or cancelled job left published bytes"
        );
        let id = format!("job-{}", job.id);
        ensure!(
            matches!(
                self.owner
                    .call(&["artifacts", "manifest", "--artifact-id", &id], 10)
                    .await?,
                Err(Refusal::ArtifactUnavailable)
            ),
            "A rejected or cancelled job did not report unavailable artifact bytes"
        );
        Ok(())
    }

    pub(super) async fn finish_known_jobs(&self, limit: usize) -> Result<Vec<Value>> {
        let page = self
            .owner
            .required(&["jobs", "list", "--limit", "5"])
            .await?;
        let items = page["items"]
            .as_array()
            .context("Missing packaged job inventory")?;
        ensure!(
            items.len() <= limit && page["next_cursor"].is_null(),
            "The fixture root has unexpected accepted jobs"
        );
        let mut settled = Vec::with_capacity(items.len());
        for row in items {
            let id = string(row, "id")?;
            let mut job = self.inspect(id).await?;
            if !job.state.terminal() {
                let key = format!("lifecycle-cleanup-{id}");
                self.cancel(id, &key).await?;
                job = self.terminal(id, CLEANUP_BUDGET).await?;
            }
            settled.push(json!({"job_id":id, "state":job.state, "error_code":job.error.as_ref().map(|error| &error.code), "published":job.artifact.is_some()}));
        }
        Ok(settled)
    }
}
