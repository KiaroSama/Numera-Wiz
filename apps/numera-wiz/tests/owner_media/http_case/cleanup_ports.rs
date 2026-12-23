//! Prove the same reviewed retain-all operation on the real direct HTTP ports.
use super::{
    controller::{DEFAULT_PORT, Port, start_controller},
    *,
};
use crate::cleanup_evidence::AcceptedReplay;
use nw_domain::{
    access::AccessProfile,
    commands::CleanInput,
    plans::CollisionPolicy,
    records::JobState,
    views::{JobView, PlanReview},
};
use rmcp::{RoleClient, service::RunningService};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::ErrorKind, net::Ipv4Addr};

const PROFILE: &str = "operator";

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
struct OwnerIdentity {
    #[serde(skip_serializing)]
    canonical_root: PathBuf,
    root_id: String,
    epoch: String,
    build: String,
    registry: String,
}

impl OwnerIdentity {
    fn read(cli: &Cli) -> Self {
        let record =
            nw_platform::security::read_private(&cli.data.join("runtime/owner.json"), 16_384)
                .expect("Protected owner identity is required for HTTP port parity");
        let owner: Self = serde_json::from_slice(&record).unwrap();
        assert_eq!(owner.canonical_root, cli.data.canonicalize().unwrap());
        assert!(uuid::Uuid::parse_str(&owner.epoch).is_ok());
        assert_eq!(owner.registry, nw_domain::commands::registry_fingerprint());
        owner
    }
}

struct Authority {
    owner: OwnerIdentity,
    profile: AccessProfile,
}

impl Authority {
    async fn read(cli: &Cli, media: &fixture::Media) -> Self {
        let profile: AccessProfile = serde_json::from_value(
            cli.query("access.profiles.inspect", json!({"name":PROFILE}))
                .await,
        )
        .unwrap();
        let directory = media.directory.path().canonicalize().unwrap();
        assert!(profile.owned_object_access);
        assert!(profile.allows_command("streams.clean"));
        assert!(profile.allows_command("jobs.submit"));
        assert!(
            profile
                .read_roots
                .iter()
                .any(|root| directory.starts_with(root))
        );
        assert!(
            profile
                .write_roots
                .iter()
                .any(|root| directory.starts_with(root))
        );
        Self {
            owner: OwnerIdentity::read(cli),
            profile,
        }
    }
}

pub(super) struct CopyCase<'a> {
    pub peer: &'a RunningService<RoleClient, ()>,
    pub port: u16,
    pub actual_input: &'a Value,
    pub plan: &'a Value,
    pub output: &'a Path,
    pub replay: &'a AcceptedReplay,
    pub job: &'a Value,
}

#[derive(Serialize)]
struct PortObservation {
    port: u16,
    plan_id: String,
    plan_hash: String,
    target_name: String,
    acceptance: Value,
    output_file: Value,
    normalized_input_sha256: String,
    terminal_state: JobState,
}

impl PortObservation {
    async fn read(
        cli: &Cli,
        media: &fixture::Media,
        authority: &Authority,
        case: CopyCase<'_>,
    ) -> (Self, String) {
        let CopyCase {
            peer,
            port,
            actual_input,
            plan,
            output,
            replay,
            job,
        } = case;
        let input: CleanInput = serde_json::from_value(actual_input.clone()).unwrap();
        let review: PlanReview = serde_json::from_value(plan.clone()).unwrap();
        assert!(std::fs::symlink_metadata(output).unwrap().is_file());
        let canonical_output = output.canonicalize().unwrap();
        assert_eq!(input.asset_id, review.source.id);
        assert_eq!(input.output, output.to_str().unwrap());
        assert_eq!(input.overwrite, CollisionPolicy::NoReplace);
        let normalized_input_sha256 = digest(&json!({
            "intent":input.intent,"overwrite":input.overwrite,
            "execution_limits":input.execution_limits,"file_times":input.file_times,
        }));
        assert_eq!(review.policy_revision, authority.profile.revision);
        assert!(!review.rights_redacted);
        assert_eq!(review.output_path.as_deref(), canonical_output.to_str());
        let rights = review.required_rights.as_ref().unwrap();
        assert_eq!(
            rights.output_create.path,
            canonical_output.to_str().unwrap()
        );
        assert_eq!(
            rights.output_create.collision_policy,
            CollisionPolicy::NoReplace
        );
        assert!(rights.output_create.reviewed_replacement.is_none());
        assert!(rights.output_create.parent_object.is_some());
        assert!(rights.source_read.object.is_some());
        assert_eq!(
            Path::new(&rights.source_read.identity.path),
            media.source.canonicalize().unwrap().as_path(),
        );

        let inspected: PlanReview =
            serde_json::from_value(cli.query("plans.inspect", json!({"id":review.id})).await)
                .unwrap();
        assert_eq!(inspected.id, review.id);
        assert_eq!(inspected.hash, review.hash);
        assert_eq!(inspected.required_rights, review.required_rights);
        let command = inspected.argv_template.unwrap();
        assert!(
            command.is_empty(),
            "Retain-all is a byte copy without FFmpeg argv"
        );

        let terminal: JobView = serde_json::from_value(call!(
            peer,
            "jobs.inspect",
            json!({"id":replay.job_id()}),
            json!({})
        ))
        .unwrap();
        assert_eq!(terminal.id, replay.job_id());
        assert_eq!(terminal.id, job["id"].as_str().unwrap());
        assert_eq!(terminal.state, JobState::Succeeded);
        assert_eq!(terminal.policy_revision, authority.profile.revision);
        assert_eq!(terminal.plan.id, review.id);
        assert_eq!(terminal.plan.hash, review.hash);
        let artifact = terminal.artifact.as_ref().unwrap();
        assert_eq!(artifact.sha256, job["artifact"]["sha256"].as_str().unwrap());
        assert_eq!(artifact.bytes, job["artifact"]["bytes"].as_str().unwrap());
        cleanup_parity::assert_copy(
            media,
            &review.resolution,
            &review.source_sha256,
            output,
            &artifact.sha256,
            &artifact.bytes,
        );

        let mut projection = serde_json::to_value(&review).unwrap();
        let fields = projection.as_object_mut().unwrap();
        for name in [
            "id",
            "hash",
            "output_name",
            "output_path",
            "created_at",
            "expires_at",
        ] {
            assert!(fields.remove(name).is_some());
        }
        assert!(
            fields
                .get_mut("source")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove("id")
                .is_some()
        );
        let output_rights = projection
            .pointer_mut("/required_rights/output_create")
            .unwrap()
            .as_object_mut()
            .unwrap();
        assert!(output_rights.remove("path").is_some());
        projection["argv_template"] = json!(command);
        let observed = Self {
            port,
            plan_id: review.id,
            plan_hash: review.hash,
            target_name: review.output_name,
            acceptance: serde_json::to_value(replay).unwrap(),
            output_file: json!({"sha256":artifact.sha256,"bytes":artifact.bytes}),
            normalized_input_sha256,
            terminal_state: terminal.state,
        };
        (observed, digest(&projection))
    }
}

pub(super) struct DefaultCopy {
    authority: Authority,
    proof: PortObservation,
    semantic_sha256: String,
    token: String,
}

impl DefaultCopy {
    pub(super) async fn run(cli: &Cli, media: &fixture::Media, evidence: &Path) -> Self {
        let token_file = media.directory.path().join("auth/http-default-token");
        let (mut controller, port) =
            start_controller(cli, &token_file, evidence, Port::Default).await;
        assert_eq!(port, DEFAULT_PORT);
        let authority = Authority::read(cli, media).await;
        let token =
            String::from_utf8(nw_platform::security::read_private(&token_file, 256).unwrap())
                .unwrap();
        let transport = StreamableHttpClientTransport::with_client(
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
                .auth_header(&token),
        );
        let peer =
            ().serve_with_lifecycle(transport, ClientLifecycleMode::Initialize)
                .await
                .unwrap();
        let scope = call!(peer, "access.replay_scope.create", json!({}), json!({}));
        let scope = scope["replay_scope"].as_str().unwrap();
        let asset = call!(
            peer,
            "assets.register",
            json!({"path":media.source}),
            json!({"replay_scope":scope,"idempotency_key":"register-cleanup-default"})
        );
        let output = media
            .directory
            .path()
            .canonicalize()
            .unwrap()
            .join("http-default.mkv");
        assert_absent(&output);
        let actual_input =
            json!({"asset_id":asset["id"],"output":output,"intent":fixture::rules()});
        let plan = call!(peer, "streams.clean", &actual_input, json!({}));
        assert_absent(&output);
        let replay =
            cleanup_evidence::sdk_replay(&peer, &plan, scope, "submit-cleanup-default").await;
        let job = cli.completed(&replay.job_id()).await;
        let (proof, semantic_sha256) = PortObservation::read(
            cli,
            media,
            &authority,
            CopyCase {
                peer: &peer,
                port,
                actual_input: &actual_input,
                plan: &plan,
                output: &output,
                replay: &replay,
                job: &job,
            },
        )
        .await;
        peer.cancel().await.unwrap();
        retire_default(cli, &mut controller).await;
        assert_eq!(OwnerIdentity::read(cli), authority.owner);
        Self {
            authority,
            proof,
            semantic_sha256,
            token,
        }
    }

    pub(super) fn token(&self) -> &str {
        &self.token
    }

    pub(super) async fn compare(
        &self,
        cli: &Cli,
        media: &fixture::Media,
        case: CopyCase<'_>,
    ) -> Value {
        let authority = Authority::read(cli, media).await;
        assert_eq!(authority.owner, self.authority.owner);
        let grants = digest(&authority.profile);
        assert_eq!(grants, digest(&self.authority.profile));
        let (other, compared) = PortObservation::read(cli, media, &authority, case).await;
        assert_eq!(compared, self.semantic_sha256);
        assert_ne!(other.port, DEFAULT_PORT);
        assert_ne!(self.proof.target_name, other.target_name);
        assert_ne!(self.proof.plan_id, other.plan_id);
        assert_ne!(
            self.proof.acceptance["original"]["job_id"],
            other.acceptance["original"]["job_id"]
        );
        assert_ne!(
            self.proof.acceptance["original"]["receipt_id"],
            other.acceptance["original"]["receipt_id"]
        );
        assert_eq!(self.proof.output_file, other.output_file);
        assert_eq!(OwnerIdentity::read(cli), authority.owner);

        assert_eq!(
            self.proof.normalized_input_sha256,
            other.normalized_input_sha256
        );
        json!({
            "scope":"linux_x64_supported_retain_all_direct_mcp_ports",
            "lifecycle":"initialize",
            "operation":"streams.clean",
            "release_qualified":false,
            "owner":authority.owner,
            "profile":{"principal":authority.profile.principal,"revision":authority.profile.revision,
                       "grants_sha256":grants},
            "normalized_semantic_plan_sha256":compared,
            "ports":{"default":self.proof,"nondefault":other}
        })
    }
}

pub(super) fn assert_absent(path: &Path) {
    assert!(matches!(std::fs::symlink_metadata(path), Err(ref error)
        if error.kind() == ErrorKind::NotFound));
}

fn digest(value: &impl Serialize) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(value).unwrap()))
}

async fn retire_default(cli: &Cli, controller: &mut tokio::process::Child) {
    let pid = controller
        .id()
        .expect("The default HTTP launcher exited before shutdown");
    let signal = tokio::time::timeout(
        Duration::from_secs(4),
        tokio::process::Command::new("/usr/bin/kill")
            .args(["-INT", "--", &pid.to_string()])
            .kill_on_drop(true)
            .status(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(signal.success());
    let status = tokio::time::timeout(Duration::from_secs(15), controller.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success());

    tokio::time::timeout(Duration::from_secs(22), async {
        loop {
            match tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, DEFAULT_PORT)).await {
                Ok(stream) => drop(stream),
                Err(error) if error.kind() == ErrorKind::ConnectionRefused => break,
                Err(error) => panic!("Default HTTP listener drain probe failed: {error}"),
            }
            let status = cli.query("logs.status", json!({})).await;
            assert_eq!(status["writer_healthy"], true);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .expect("Default listener did not retire while its private owner remained live");
}
