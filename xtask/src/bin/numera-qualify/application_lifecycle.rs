//! Candidate-only lifecycle evidence from two independently owned packaged roots.
use crate::{
    application_contender::Contender,
    application_nvenc::{Reviewed, Route, reviewed_profile},
    compute::{text, with_owner},
    windows::hash_file,
};
use anyhow::{Context, Result, ensure};
use nw_domain::{execution::NativeNvidiaClosure, records::JobState, views::JobView};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[path = "application_lifecycle/owner.rs"]
pub(super) mod owner;
use owner::{Attempt, Owner, Refusal};

pub(super) const CASE: &str = "application_gpu_concurrency_and_cancel";
pub(super) const SCOPE: &str = "packaged_application_nvenc_lifecycle_observation";
const ACTIVE_BUDGET: Duration = Duration::from_secs(50);
const CLEANUP_BUDGET: Duration = Duration::from_secs(10);
const FRAMES: u64 = 4_800;

fn active(job: &JobView, clock: Instant) -> Option<Value> {
    if job.state != JobState::Running
        || job.artifact.is_some()
        || job.native_nvidia_closure.is_some()
        || !job
            .prepared_stages
            .as_ref()
            .and_then(|stages| stages.first())
            .is_some_and(|args| reviewed_profile(args))
    {
        return None;
    }
    let progress = job.remux_progress.as_ref()?;
    let frames: u64 = progress.reported_frame_count.as_deref()?.parse().ok()?;
    if progress.process_progress_ended || !(1..FRAMES).contains(&frames) {
        return None;
    }
    Some(
        json!({"frames":frames, "elapsed_ms":clock.elapsed().as_millis(), "process_progress_ended":false}),
    )
}

fn closure(job: &JobView, native_cancellation: bool) -> Result<&NativeNvidiaClosure> {
    let proof = job
        .native_nvidia_closure
        .as_ref()
        .context("No same-session native NVIDIA closure receipt")?;
    ensure!(
        proof.job_id == job.id
            && proof.plan_sha256 == job.plan.hash
            && proof.active_processes == 0
            && proof.outputs_joined
            && proof.coordinator_joined
            && proof.reservation_released
            && proof.native_cancellation == native_cancellation,
        "The retained native NVIDIA closure differs from its accepted job"
    );
    Ok(proof)
}

fn missed(job: &JobView) -> Result<bool> {
    ensure!(
        job.error.is_none()
            && !matches!(
                job.state,
                JobState::Failed | JobState::Interrupted | JobState::Cancelled | JobState::Skipped
            ),
        "The long packaged NVIDIA attempt failed before an active window could be proven"
    );
    Ok(matches!(
        job.state,
        JobState::Succeeded | JobState::Verifying | JobState::Publishing
    ) || job.remux_progress.as_ref().is_some_and(|value| {
        value.process_progress_ended
            || value
                .reported_frame_count
                .as_deref()
                .and_then(|count| count.parse::<u64>().ok())
                .is_some_and(|count| count >= FRAMES)
    }))
}

fn status(state: &str, reason: &str) -> Value {
    json!({"status":state,"reason":reason})
}

async fn restricted_denial(owner: &Owner<'_>, review: &Reviewed, directory: &Path) -> Result<()> {
    let profile = owner
        .required(&[
            "access",
            "profiles",
            "create",
            "--name",
            "contender-restricted",
        ])
        .await?;
    ensure!(
        profile["name"] == "contender-restricted"
            && profile["allowed_command_ids"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|id| id == "media.encode")),
        "The restricted device test needs a named profile permitting the typed command"
    );
    let path = directory.join("restricted-encode.json");
    fs::write(&path, serde_json::to_vec(&review.request)?)?;
    let refusal = owner
        .call(
            &[
                "--access-profile",
                "contender-restricted",
                "media",
                "encode",
                "--file",
                text(&path)?,
            ],
            12,
        )
        .await;
    fs::remove_file(&path)?;
    ensure!(
        matches!(refusal?, Err(Refusal::RestrictedDevice)),
        "A restricted profile did not hit the local-device authorization boundary"
    );
    Ok(())
}

async fn run(
    route: &Route<'_>,
    contender: &Contender,
    first: &Attempt<'_>,
    second: &Attempt<'_>,
    evidence: &mut Value,
) -> Result<Value> {
    let clock = Instant::now();
    let accepted = match first.submit("lifecycle-long").await? {
        Ok(accepted) => accepted,
        Err(Refusal::SubmissionUnavailable) => {
            ensure!(
                !first.review.output.try_exists()?,
                "Guarded submission published a file"
            );
            evidence["submission_error_code"] = json!("GPU_ROUTE_UNAVAILABLE");
            return Ok(status("not_run", "Product GPU submission is unavailable"));
        }
        Err(why) => anyhow::bail!("Unexpected first-root submission refusal ({why:?})"),
    };
    evidence["long_submission"] =
        json!({"job_id":accepted.job_id, "receipt_id":accepted.receipt_id});
    let first_progress = loop {
        let job = first.inspect(&accepted.job_id).await?;
        if let Some(observed) = active(&job, clock) {
            break observed;
        }
        if missed(&job)? || clock.elapsed() >= ACTIVE_BUDGET {
            return Ok(status(
                "not_run",
                "No active packaged encode window was observed",
            ));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    evidence["active_before_contention"] = first_progress;

    let busy = second
        .submit("lifecycle-contender")
        .await?
        .map_err(|why| anyhow::anyhow!("Unexpected second-root submission refusal ({why:?})"))?;
    ensure!(
        busy.job_id != accepted.job_id,
        "The two accepted jobs share an identity"
    );
    evidence["contender_submission"] = json!({"job_id":busy.job_id, "receipt_id":busy.receipt_id});
    let busy_terminal = second.terminal(&busy.job_id, Duration::from_secs(10)).await;
    let after_busy = first.inspect(&accepted.job_id).await?;
    let Some(second_progress) = active(&after_busy, clock) else {
        ensure!(
            missed(&after_busy)?,
            "The first root lost its active evidence unexpectedly"
        );
        return Ok(status(
            "not_run",
            "The first encode completed before contention could be bracketed",
        ));
    };
    let before_frames = evidence["active_before_contention"]["frames"].as_u64();
    let after_frames = second_progress["frames"].as_u64();
    ensure!(
        after_frames >= before_frames,
        "Active GPU progress moved backwards"
    );
    if after_frames == before_frames {
        return Ok(status(
            "not_run",
            "No new active frame progress bracketed the contention",
        ));
    }
    let busy_terminal = busy_terminal?;
    ensure!(
        busy_terminal.state == JobState::Failed
            && busy_terminal.native_nvidia_closure.is_none()
            && busy_terminal
                .error
                .as_ref()
                .is_some_and(|error| error.code == "GPU_DEVICE_BUSY" && error.retryable),
        "The second owner did not report retryable contention for the held GPU"
    );
    second.unpublished(&busy_terminal).await?;
    evidence["active_after_contention"] = second_progress;
    evidence["contender_outcome"] =
        json!({"state":"failed","error_code":"GPU_DEVICE_BUSY","retryable":true,"published":false});

    let prior = first.inspect(&accepted.job_id).await?;
    let Some(cancel_progress) = active(&prior, clock) else {
        ensure!(
            missed(&prior)?,
            "The first root lost its active evidence unexpectedly"
        );
        return Ok(status(
            "not_run",
            "The first encode completed before cancellation could be issued",
        ));
    };
    ensure!(
        !first.review.output.try_exists()?,
        "The active job destination already exists"
    );
    let Some(cancel_receipt) = first
        .cancel(&accepted.job_id, "lifecycle-cancel-long")
        .await?
    else {
        return Ok(status(
            "not_run",
            "Cancellation did not reach the active job before publication",
        ));
    };
    let cancelled = first.terminal(&accepted.job_id, CLEANUP_BUDGET).await?;
    if cancelled.state == JobState::Succeeded {
        return Ok(status(
            "not_run",
            "The encode completed before cancellation settled",
        ));
    }
    ensure!(
        cancelled.state == JobState::Cancelled
            && cancelled
                .error
                .as_ref()
                .is_some_and(|error| error.code == "CANCELLED"),
        "The first root did not report a cancelled durable job"
    );
    let closed = closure(&cancelled, true)?;
    first.unpublished(&cancelled).await?;
    ensure!(
        hash_file(&contender.path)?.1 == contender.sha256,
        "The long source changed after admission"
    );
    evidence["active_before_cancel"] = cancel_progress;
    evidence["cancel_outcome"] = json!({"state":"cancelled","error_code":"CANCELLED","published":false,"cancellation_receipt_id":cancel_receipt,"native_closure":closed});

    let replay = second
        .submit("lifecycle-contender")
        .await?
        .ok()
        .context("Busy submission replay failed")?;
    ensure!(
        replay == busy,
        "The busy submission replay changed its durable acceptance"
    );
    let retry = second
        .submit("lifecycle-contender-after-closure")
        .await?
        .ok()
        .context("Submission after closure failed")?;
    ensure!(
        retry.job_id != busy.job_id
            && retry.job_id != accepted.job_id
            && retry.receipt_id != busy.receipt_id,
        "The re-admission did not create a new attempt"
    );
    evidence["retry_submission"] =
        json!({"job_id":retry.job_id,"receipt_id":retry.receipt_id,"busy_replay_preserved":true});
    let exported = second
        .terminal(&retry.job_id, Duration::from_secs(45))
        .await?;
    let artifact_id = format!("job-{}", retry.job_id);
    let manifest = serde_json::from_value(
        second
            .owner
            .required(&["artifacts", "manifest", "--artifact-id", &artifact_id])
            .await?,
    )?;
    let verification = route
        .verify_finished(second.review, &exported, &manifest, None)
        .await?;
    let proof = closure(&exported, false)?;
    let final_replay = second
        .submit("lifecycle-contender-after-closure")
        .await?
        .ok()
        .context("Successful submission replay failed")?;
    ensure!(
        final_replay == retry,
        "Successful re-admission replay changed the durable receipt"
    );
    evidence["retry_outcome"] =
        json!({"native_closure":proof,"verification":verification,"success_replay_preserved":true});
    evidence["elapsed_ms"] = json!(clock.elapsed().as_millis());
    Ok(json!({"status":"supported_and_passed"}))
}

async fn observe(
    route: &Route<'_>,
    contender: &Contender,
    state_a: &Path,
    state_b: &Path,
    directory: &Path,
) -> Result<Value> {
    let application_sha256 = hex::encode(route.application_sha256);
    let owner_a = Owner::open(route.app, &application_sha256, state_a)?;
    let owner_b = Owner::open(route.app, &application_sha256, state_b)?;
    ensure!(
        owner_a.identity.root != owner_b.identity.root
            && owner_a.identity.epoch != owner_b.identity.epoch,
        "The two owners did not prove separate runtime roots"
    );
    let directory_a = nw_platform::security::private_directory(&directory.join("long"))?;
    let directory_b = nw_platform::security::private_directory(&directory.join("short"))?;
    let (first_plan, second_plan) = tokio::try_join!(
        route.review(state_a, &directory_a, &contender.path, &contender.sha256),
        route.review(state_b, &directory_b, route.fixture, route.fixture_sha256),
    )?;
    owner_a.check()?;
    owner_b.check()?;
    ensure!(
        first_plan.plan.id != second_plan.plan.id && first_plan.plan.hash != second_plan.plan.hash,
        "Separate roots did not retain separate reviewed plans"
    );
    let first = Attempt {
        owner: &owner_a,
        review: &first_plan,
    };
    let second = Attempt {
        owner: &owner_b,
        review: &second_plan,
    };
    restricted_denial(&owner_b, &second_plan, &directory_b).await?;
    let mut evidence = json!({"long_plan_sha256":first_plan.plan.hash,"short_plan_sha256":second_plan.plan.hash,
        "roots_distinct":true,"restricted_profile_device_selection_denied":true});
    let observed = run(route, contender, &first, &second, &mut evidence).await;
    // Always inventory these fresh roots. A timed-out submit may already have
    // committed, so a returned job ID is not the sole cleanup authority.
    let (settled_a, settled_b) =
        tokio::join!(first.finish_known_jobs(1), second.finish_known_jobs(2));
    let (settled_a, settled_b) = (settled_a?, settled_b?);
    let mut outcome = observed.unwrap_or_else(|_| {
        status(
            "supported_but_failed",
            "Packaged contention, cancellation, re-admission or verification failed",
        )
    });
    if outcome["status"] == "supported_and_passed" {
        let expected_a = [("long_submission", "cancelled", false)];
        let expected_b = [
            ("contender_submission", "failed", false),
            ("retry_submission", "succeeded", true),
        ];
        let matches = |settled: &[Value], expected: &[(&str, &str, bool)]| {
            settled.len() == expected.len()
                && expected.iter().all(|&(submission, state, published)| {
                    settled.iter().any(|job| {
                        job["job_id"] == evidence[submission]["job_id"]
                            && job["state"] == state
                            && job["published"] == published
                    })
                })
        };
        ensure!(
            matches(&settled_a, &expected_a) && matches(&settled_b, &expected_b),
            "Final owner inventories differ from the settled test jobs"
        );
    }
    evidence["long_root_terminal_jobs"] = json!(settled_a);
    evidence["short_root_terminal_jobs"] = json!(settled_b);
    outcome["evidence"] = evidence;
    Ok(outcome)
}

async fn hold_owner(
    route: &Route<'_>,
    state: &Path,
    ready: oneshot::Sender<()>,
    finished: CancellationToken,
) -> Result<Value> {
    with_owner(route.app, route.application_sha256, state, async {
        ready
            .send(())
            .map_err(|()| anyhow::anyhow!("The lifecycle did not accept an owned root"))?;
        finished.cancelled().await;
        Ok(Value::Null)
    })
    .await
}

pub(super) async fn exercise(route: &Route<'_>, contender: &Contender) -> Result<Value> {
    let root = route.output.join("nvenc-lifecycle");
    ensure!(
        !root.try_exists()?,
        "Lifecycle working folder already exists"
    );
    let root = nw_platform::security::private_directory(&root)?;
    let state_a = root.join("long-state");
    let state_b = root.join("short-state");
    let (ready_a, wait_a) = oneshot::channel();
    let (ready_b, wait_b) = oneshot::channel();
    let finished = CancellationToken::new();
    let work = async {
        let result = async {
            tokio::try_join!(wait_a, wait_b).context("Both packaged owners must be ready")?;
            observe(route, contender, &state_a, &state_b, &root).await
        }
        .await;
        finished.cancel();
        result
    };
    let (first, second, result) = tokio::join!(
        hold_owner(route, &state_a, ready_a, finished.clone()),
        hold_owner(route, &state_b, ready_b, finished.clone()),
        work,
    );
    first?;
    second?;
    let mut result = result?;
    result["both_owner_job_trees_closed"] = json!(true);
    Ok(result)
}
