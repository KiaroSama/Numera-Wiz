use super::{cleanup_parity, fixture};
use nw_domain::mux::CleanResolution;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_COPY_BYTES: u64 = 256 * 1024;
const MAX_RECEIPT_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum CleanupRoute {
    TypedCli,
    OfficialMcpStdioDelegated,
    OfficialMcpHttpInitialize,
    OfficialMcpHttpDiscover,
}

const ROUTES: [CleanupRoute; 4] = [
    CleanupRoute::TypedCli,
    CleanupRoute::OfficialMcpStdioDelegated,
    CleanupRoute::OfficialMcpHttpInitialize,
    CleanupRoute::OfficialMcpHttpDiscover,
];

#[derive(Debug, Eq, PartialEq, Serialize)]
struct FileReadback {
    sha256: String,
    bytes: usize,
}

impl FileReadback {
    fn read(path: &Path) -> Self {
        let mut data = Vec::new();
        fs::File::open(path)
            .unwrap()
            .take(MAX_COPY_BYTES + 1)
            .read_to_end(&mut data)
            .unwrap();
        assert!(!data.is_empty() && data.len() as u64 <= MAX_COPY_BYTES);
        Self {
            sha256: format!("{:x}", Sha256::digest(&data)),
            bytes: data.len(),
        }
    }
}

#[derive(Serialize)]
struct CopyObservation {
    route: CleanupRoute,
    job_id: uuid::Uuid,
    plan_hash: String,
    terminal_state: String,
    source_file: FileReadback,
    output_file: FileReadback,
    resolution: Value,
}

pub(super) struct CleanupEvidence {
    destination: Option<PathBuf>,
    observations: Vec<CopyObservation>,
}

impl CleanupEvidence {
    pub(super) fn from_environment() -> Self {
        Self {
            destination: env::var_os("NW_CLEANUP_PARITY_EVIDENCE").map(PathBuf::from),
            observations: Vec::new(),
        }
    }

    pub(super) fn assert_and_observe(
        &mut self,
        route: CleanupRoute,
        media: &fixture::Media,
        plan: &Value,
        job: &Value,
        output: &Path,
    ) {
        let resolution: CleanResolution =
            serde_json::from_value(plan["resolution"].clone()).unwrap();
        let artifact_sha256 = job["artifact"]["sha256"].as_str().unwrap();
        let artifact_bytes = job["artifact"]["bytes"].as_str().unwrap();
        cleanup_parity::assert_copy(
            media,
            &resolution,
            plan["source_sha256"].as_str().unwrap(),
            output,
            artifact_sha256,
            artifact_bytes,
        );
        if self.destination.is_none() {
            return;
        }

        assert_eq!(ROUTES.get(self.observations.len()), Some(&route));
        let terminal_state = job["state"].as_str().unwrap();
        assert_eq!(terminal_state, "succeeded");
        let job_id = uuid::Uuid::parse_str(job["id"].as_str().unwrap()).unwrap();
        assert!(!self.observations.iter().any(|prior| prior.job_id == job_id));
        let plan_hash = plan["hash"].as_str().unwrap();
        assert!(is_lower_hex(plan_hash, 64));
        assert_eq!(job["plan"]["hash"], plan_hash);

        let source_file = FileReadback::read(&media.source);
        let output_file = FileReadback::read(output);
        assert_eq!(source_file, output_file);
        assert_eq!(output_file.sha256, artifact_sha256);
        assert_eq!(output_file.bytes.to_string(), artifact_bytes);
        let streams: Vec<_> = resolution
            .streams
            .iter()
            .zip(&resolution.outcomes)
            .map(|(stream, outcome)| {
                json!({
                    "kind": stream.kind,
                    "source_index": outcome.source_index,
                    "output_index": outcome.output_index,
                    "reason": outcome.reason,
                })
            })
            .collect();
        let resolution = json!({
            "action": resolution.action,
            "preservation": resolution.preservation,
            "reasons": resolution.reasons,
            "warnings": resolution.warnings,
            "metadata_patch_present": resolution.metadata_patch.is_some(),
            "chapter_import_present": resolution.chapter_import.is_some(),
            "streams": streams,
        });
        self.observations.push(CopyObservation {
            route,
            job_id,
            plan_hash: plan_hash.to_owned(),
            terminal_state: terminal_state.to_owned(),
            source_file,
            output_file,
            resolution,
        });
    }

    pub(super) fn finish(self) {
        let Some(destination) = self.destination else {
            return;
        };
        assert_eq!(self.observations.len(), ROUTES.len());
        assert_eq!(env::consts::OS, "linux");
        assert_eq!(env::consts::ARCH, "x86_64");
        let source = required_env("NW_SOURCE_SHA");
        assert!(is_lower_hex(&source, 40));
        let repository = required_env("GITHUB_REPOSITORY");
        let (owner, name) = repository.split_once('/').unwrap();
        assert!(is_repository_component(owner) && is_repository_component(name));
        let event = required_env("GITHUB_EVENT_NAME");
        assert!(matches!(
            event.as_str(),
            "pull_request" | "push" | "workflow_dispatch"
        ));
        let job = required_env("GITHUB_JOB");
        assert_eq!(job, "owner-transports");
        let receipt = json!({
            "schema_version": 1,
            "scope": "linux_x64_retain_all_cleanup",
            "operation": "streams.clean",
            "completion": "frozen_test_completed",
            "test": "cli_and_both_official_mcp_transports_share_real_verified_jobs",
            "repository": repository,
            "source": source,
            "event": event,
            "run_id": positive_runner_id("GITHUB_RUN_ID"),
            "run_attempt": positive_runner_id("GITHUB_RUN_ATTEMPT"),
            "job": job,
            "observations": self.observations,
        });
        let mut content = serde_json::to_vec_pretty(&receipt).unwrap();
        content.push(b'\n');
        assert!(content.len() <= MAX_RECEIPT_BYTES);
        let parent = destination.parent().unwrap();
        fs::create_dir_all(parent).unwrap();
        let mut pending = tempfile::NamedTempFile::new_in(parent).unwrap();
        pending.write_all(&content).unwrap();
        pending.as_file().sync_all().unwrap();
        pending.persist_noclobber(&destination).unwrap();
    }
}

fn required_env(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("Missing hosted cleanup provenance: {name}"))
}

fn positive_runner_id(name: &str) -> u64 {
    let value = required_env(name).parse().unwrap();
    assert!(value > 0);
    value
}

fn is_lower_hex(value: &str, expected_len: usize) -> bool {
    value.len() == expected_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_repository_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}
