use super::{cleanup_parity, fixture};
use nw_domain::{commands::Request, mux::CleanResolution};
use rmcp::{RoleClient, model::CallToolRequestParams, service::RunningService};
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
const MAX_REQUEST_ID_BYTES: usize = 128;
const PORT_PAIR_MEMBER: &str = "retain-all-cleanup-http-ports.v1.json";
const REPLAY_MEMBER: &str = "retain-all-cleanup-replay.v1.json";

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

#[derive(Serialize)]
struct Acceptance {
    request_id: String,
    receipt_id: uuid::Uuid,
    job_id: uuid::Uuid,
}

impl Acceptance {
    fn read(envelope: &Value) -> Self {
        assert_eq!(envelope["ok"], true);
        assert_eq!(envelope["result"]["state"], "queued");
        let request_id = envelope["request_id"].as_str().unwrap();
        assert!(
            !request_id.is_empty()
                && request_id.len() <= MAX_REQUEST_ID_BYTES
                && !request_id.chars().any(char::is_control)
        );
        Self {
            request_id: request_id.into(),
            receipt_id: uuid::Uuid::parse_str(envelope["receipt_id"].as_str().unwrap()).unwrap(),
            job_id: uuid::Uuid::parse_str(envelope["result"]["job_id"].as_str().unwrap()).unwrap(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct AcceptedReplay {
    submission_sha256: String,
    original: Acceptance,
    retry: Acceptance,
}

impl AcceptedReplay {
    pub(super) fn read(params: &Value, original: &Value, retry: &Value) -> Self {
        let original = Acceptance::read(original);
        let retry = Acceptance::read(retry);
        assert_eq!(original.receipt_id, retry.receipt_id);
        assert_eq!(original.job_id, retry.job_id);
        Self {
            submission_sha256: Request::query("jobs.submit", params.clone()).structural_digest(),
            original,
            retry,
        }
    }

    pub(super) fn job_id(&self) -> String {
        self.original.job_id.to_string()
    }
}

pub(super) async fn sdk_replay(
    peer: &RunningService<RoleClient, ()>,
    plan: &Value,
    scope: &str,
    key: &str,
) -> AcceptedReplay {
    let params = json!({"plan_id":plan["id"],"plan_hash":plan["hash"]});
    let mut args = rmcp::object!({
        "params":params,
        "context":{"replay_scope":scope,"idempotency_key":key}
    });
    let mut observed = Vec::with_capacity(2);
    for _ in 0..2 {
        let request_id = uuid::Uuid::new_v4().to_string();
        args.get_mut("context").unwrap()["request_id"] = json!(request_id);
        let reply = peer
            .call_tool(CallToolRequestParams::new("jobs.submit").with_arguments(args.clone()))
            .await
            .unwrap();
        let envelope = serde_json::to_value(reply).unwrap();
        let accepted = &envelope["structuredContent"];
        assert_eq!(accepted["request_id"], request_id);
        observed.push(accepted.clone());
    }
    let replay = AcceptedReplay::read(&params, &observed[0], &observed[1]);
    assert_ne!(replay.original.request_id, replay.retry.request_id);
    replay
}

#[derive(Serialize)]
struct ReplayObservation {
    route: CleanupRoute,
    plan_hash: String,
    acceptance: AcceptedReplay,
}

pub(super) struct CleanupEvidence {
    destination: Option<PathBuf>,
    observations: Vec<CopyObservation>,
    replays: Vec<ReplayObservation>,
    port_pair: Option<Value>,
}

impl CleanupEvidence {
    pub(super) fn from_environment() -> Self {
        Self {
            destination: env::var_os("NW_CLEANUP_PARITY_EVIDENCE").map(PathBuf::from),
            observations: Vec::new(),
            replays: Vec::new(),
            port_pair: None,
        }
    }

    pub(super) fn captures_ports(&self) -> bool {
        self.destination.is_some()
            && cfg!(all(target_os = "linux", target_arch = "x86_64"))
            && env::var("GITHUB_JOB").as_deref() == Ok("owner-transports")
    }

    pub(super) fn observe_port_pair(&mut self, pair: Value) {
        assert!(self.captures_ports());
        assert!(self.port_pair.replace(pair).is_none());
    }

    pub(super) fn assert_and_observe(
        &mut self,
        route: CleanupRoute,
        media: &fixture::Media,
        plan: &Value,
        job: &Value,
        output: &Path,
        acceptance: AcceptedReplay,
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
        let terminal_state = job["state"].as_str().unwrap();
        assert_eq!(terminal_state, "succeeded");
        let job_id = uuid::Uuid::parse_str(job["id"].as_str().unwrap()).unwrap();
        assert_eq!(job_id, acceptance.original.job_id);
        let plan_hash = plan["hash"].as_str().unwrap();
        assert!(is_lower_hex(plan_hash, 64));
        assert_eq!(job["plan"]["hash"], plan_hash);
        if self.destination.is_none() {
            return;
        }

        assert_eq!(ROUTES.get(self.observations.len()), Some(&route));
        assert!(!self.observations.iter().any(|prior| prior.job_id == job_id));
        assert!(!self.replays.iter().any(|prior| {
            prior.acceptance.original.receipt_id == acceptance.original.receipt_id
        }));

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
        self.replays.push(ReplayObservation {
            route,
            plan_hash: plan_hash.to_owned(),
            acceptance,
        });
    }

    pub(super) fn finish(self) {
        let captures_ports = self.captures_ports();
        let Some(destination) = self.destination else {
            return;
        };
        assert_eq!(self.observations.len(), ROUTES.len());
        assert_eq!(self.replays.len(), ROUTES.len());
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
        let run_id = positive_runner_id("GITHUB_RUN_ID");
        let run_attempt = positive_runner_id("GITHUB_RUN_ATTEMPT");
        let receipt = json!({
            "schema_version": 1,
            "scope": "linux_x64_retain_all_cleanup",
            "operation": "streams.clean",
            "completion": "frozen_test_completed",
            "test": "cli_and_both_official_mcp_transports_share_real_verified_jobs",
            "repository": repository,
            "source": source,
            "event": event,
            "run_id": run_id,
            "run_attempt": run_attempt,
            "job": job,
            "observations": self.observations,
        });
        let mut content = serde_json::to_vec_pretty(&receipt).unwrap();
        content.push(b'\n');
        assert!(content.len() <= MAX_RECEIPT_BYTES);
        retain(&destination, &content);

        let report = json!({
            "schema_version": 1,
            "scope": "linux_x64_retain_all_cleanup_machine_replay",
            "release_qualified": false,
            "source": source,
            "repository": repository,
            "event": event,
            "run_id": run_id,
            "run_attempt": run_attempt,
            "job": job,
            "submission_command": "jobs.submit",
            "copy_receipt_sha256": format!("{:x}", Sha256::digest(&content)),
            "observations": self.replays,
        });
        let mut bytes = serde_json::to_vec_pretty(&report).unwrap();
        bytes.push(b'\n');
        assert!(bytes.len() <= MAX_RECEIPT_BYTES);
        let sidecar = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/owner-evidence")
            .join(REPLAY_MEMBER);
        retain(&sidecar, &bytes);
        if captures_ports {
            let ports = self
                .port_pair
                .expect("The exact HTTP port pair is required");
            let member = json!({
                "schema_version":1,
                "source":source,"repository":repository,"event":event,
                "run_id":run_id,"run_attempt":run_attempt,"job":job,
                "copy_receipt_sha256":format!("{:x}", Sha256::digest(&content)),
                "observation":ports,
            });
            let mut bytes = serde_json::to_vec_pretty(&member).unwrap();
            bytes.push(b'\n');
            assert!(bytes.len() <= MAX_RECEIPT_BYTES);
            retain(&sidecar.with_file_name(PORT_PAIR_MEMBER), &bytes);
        }
    }
}

fn retain(destination: &Path, content: &[u8]) {
    let parent = destination.parent().unwrap();
    fs::create_dir_all(parent).unwrap();
    let mut pending = tempfile::NamedTempFile::new_in(parent).unwrap();
    pending.write_all(content).unwrap();
    pending.as_file().sync_all().unwrap();
    pending.persist_noclobber(destination).unwrap();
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
