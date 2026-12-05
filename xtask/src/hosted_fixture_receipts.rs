//! Assemble assertion-backed partial receipts from exact hosted fixture artifacts.
use anyhow::{Context, Result, ensure};
use nw_domain::projects::hash;
use serde_json::{Value, json};
use std::{
    env, fs,
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
};

mod checks;
mod facts;

const REPOSITORY: &str = "KiaroSama/Numera-Wiz";
const MAX_INPUT_BYTES: u64 = 128 * 1024;

#[derive(Clone, Copy)]
enum Kind {
    Media,
    Owner,
}

impl Kind {
    fn producer(self) -> &'static str {
        match self {
            Self::Media => "media-engine",
            Self::Owner => "direct-owner",
        }
    }

    fn directory(self) -> &'static str {
        match self {
            Self::Media => "engine",
            Self::Owner => "owner",
        }
    }

    fn context(self) -> (&'static str, &'static str) {
        match self {
            Self::Media => ("engine-fixture", "ci-cpu-fixture-component"),
            Self::Owner => ("owner-fixture", "ci-browser-preview-component"),
        }
    }
}

struct Job<'a> {
    id: &'a str,
    artifact_id: &'a str,
    artifact_sha256: &'a str,
}

struct JobMetadata<'a> {
    source: &'a str,
    run: &'a str,
    attempt: u64,
    media: Job<'a>,
    owner: Job<'a>,
}

fn read(path: &Path) -> Result<(Value, String)> {
    let file = File::open(path).with_context(|| format!("Open {}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX_INPUT_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_INPUT_BYTES,
        "Hosted fixture input exceeds its size limit"
    );
    let parsed =
        serde_json::from_slice(&bytes).with_context(|| format!("Decode {}", path.display()))?;
    Ok((parsed, hash(&bytes)))
}

fn text<'a>(object: &'a Value, field: &str) -> Result<&'a str> {
    object[field]
        .as_str()
        .filter(|value| !value.is_empty() && *value == value.trim())
        .filter(|value| !value.chars().any(char::is_control))
        .with_context(|| format!("Hosted fixture requires {field}"))
}

fn hex<'a>(object: &'a Value, field: &str, width: usize) -> Result<&'a str> {
    let value = text(object, field)?;
    ensure!(
        value.len() == width
            && value
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && value.bytes().any(|byte| byte != b'0'),
        "Invalid hosted fixture digest: {field}"
    );
    Ok(value)
}

fn github_id<'a>(object: &'a Value, field: &str) -> Result<&'a str> {
    let value = text(object, field)?;
    ensure!(
        !value.starts_with('0')
            && value.len() <= 20
            && value.bytes().all(|byte| byte.is_ascii_digit()),
        "Invalid hosted fixture identifier: {field}"
    );
    Ok(value)
}

fn read_job_metadata<'a>(candidate: &Value, trusted: &'a Value) -> Result<JobMetadata<'a>> {
    ensure!(
        candidate["schema_version"] == 1 && trusted["schema_version"] == 1,
        "Unsupported candidate or hosted job metadata schema"
    );
    let source = hex(trusted, "source_sha", 40)?;
    let run = github_id(trusted, "run_id")?;
    let attempt = trusted["attempt"]
        .as_u64()
        .filter(|attempt| *attempt > 0)
        .context("Missing hosted fixture attempt")?;
    ensure!(
        hex(candidate, "source_sha", 40)? == source
            && github_id(candidate, "rust_ci_run_id")? == run
            && candidate["rust_ci_attempt"].as_u64() == Some(attempt),
        "The hosted fixture run is not the immutable candidate build"
    );
    let producers = trusted["jobs"]
        .as_array()
        .context("Missing trusted fixture jobs")?;
    ensure!(
        producers.len() == 2,
        "Expected exactly two trusted fixture jobs"
    );
    let select = |kind: Kind| -> Result<Job<'a>> {
        let job = producers
            .iter()
            .find(|job| job["producer"] == kind.producer())
            .with_context(|| format!("No verified artifact for {}", kind.producer()))?;
        Ok(Job {
            id: github_id(job, "job_id")?,
            artifact_id: github_id(job, "artifact_id")?,
            artifact_sha256: hex(job, "artifact_sha256", 64)?,
        })
    };
    let media = select(Kind::Media)?;
    let owner = select(Kind::Owner)?;
    ensure!(
        media.id != owner.id && media.artifact_id != owner.artifact_id,
        "Distinct fixture producers require distinct jobs and artifacts"
    );
    Ok(JobMetadata {
        source,
        run,
        attempt,
        media,
        owner,
    })
}

fn verify_identity(record: &Value, metadata: &JobMetadata<'_>, kind: Kind) -> Result<()> {
    ensure!(
        record["schema_version"] == 1
            && record["repository"] == REPOSITORY
            && record["event"] == "push"
            && record["producer"] == kind.producer()
            && record["platform"] == "linux-x64"
            && hex(record, "source_sha", 40)? == metadata.source
            && github_id(record, "run_id")? == metadata.run
            && record["attempt"].as_u64() == Some(metadata.attempt),
        "Fixture receipt does not identify the selected push, attempt and producer"
    );
    text(record, "runner_version")?;
    for field in ["harness_sha256", "ffmpeg_sha256", "ffprobe_sha256"] {
        hex(record, field, 64)?;
    }
    Ok(())
}

fn row(
    record: &Value,
    run: &str,
    job: &Job<'_>,
    raw_receipt_sha256: &str,
    kind: Kind,
    case: facts::VerifiedCase<'_>,
) -> Result<Value> {
    let (surface, backend) = kind.context();
    let input_identity = json!({
        "fixture": case.input,
        "harness_sha256": record["harness_sha256"],
        "ffmpeg_sha256": record["ffmpeg_sha256"],
        "ffprobe_sha256": record["ffprobe_sha256"],
        "backend": backend,
        "platform": record["platform"],
        "runner_version": record["runner_version"],
    });
    let base = format!("https://github.com/{REPOSITORY}/actions/runs/{run}");
    Ok(json!({
        "key": {
            "subject_id": case.subject, "variant": case.variant, "fixture": case.fixture,
            "platform": "linux-x64", "browser": "none", "backend": backend, "surface": surface,
            "suite": "hosted-editor-fixtures-v1", "input_sha256": hash(&serde_json::to_vec(&input_identity)?),
        },
        "status": "pass", "outcome": "pass", "artifact_sha256": job.artifact_sha256,
        "ci_run_url": format!("{base}/job/{}", job.id),
        "evidence_location": format!("{base}/artifacts/{}", job.artifact_id),
        "runner_version": record["runner_version"], "assertions": case.assertions,
        "input_identity": input_identity, "observed": case.observed,
        "retained_receipt_sha256": raw_receipt_sha256,
    }))
}

pub(crate) fn collect(root: &Path) -> Result<()> {
    let mut args = env::args_os().skip(2);
    let work = PathBuf::from(
        args.next()
            .context("Missing hosted fixture staging directory")?,
    );
    ensure!(
        args.next().is_none(),
        "Expected only the hosted fixture staging directory"
    );
    ensure!(
        env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && env::var("GITHUB_REPOSITORY").as_deref() == Ok(REPOSITORY)
            && env::var("GITHUB_REF").as_deref() == Ok("refs/heads/main"),
        "Hosted fixture collection requires the trusted main workflow"
    );
    let (candidate, digest) = read(&work.join("candidate/candidate-manifest.json"))?;
    let (trusted, _) = read(&work.join("trusted-jobs.json"))?;
    let metadata = read_job_metadata(&candidate, &trusted)?;
    ensure!(
        env::var("GITHUB_SHA")? == metadata.source,
        "Candidate source differs from trusted workflow"
    );
    let mut cases = Vec::new();
    for (kind, job) in [
        (Kind::Media, &metadata.media),
        (Kind::Owner, &metadata.owner),
    ] {
        let (receipt, raw_receipt_sha256) =
            read(&work.join(kind.directory()).join("receipt.json"))?;
        verify_identity(&receipt, &metadata, kind)?;
        for observation in facts::verify(&receipt, kind)? {
            cases.push(row(
                &receipt,
                metadata.run,
                job,
                &raw_receipt_sha256,
                kind,
                observation,
            )?);
        }
    }
    let report = json!({
        "schema_version": 1, "candidate_sha256": digest, "source_sha": metadata.source,
        "coverage": "partial_hosted_fixtures", "release_qualified": false, "cases": cases,
    });
    fs::create_dir_all(work.join("result"))?;
    fs::write(
        work.join("result/hosted-fixture-observations.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    crate::release_evidence::write_observed(root, &work, &report)
}

pub(crate) fn self_check() -> Result<()> {
    checks::run()
}
