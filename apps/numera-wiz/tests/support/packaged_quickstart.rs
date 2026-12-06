//! Run the packaged agent guide with exact scoped configurations.
#[path = "packaged_quickstart/claude_http.rs"]
mod claude_http;
#[path = "packaged_quickstart/http_continuity.rs"]
mod http_continuity;
#[path = "packaged_quickstart/scoped_http.rs"]
mod scoped_http;
use anyhow::{Context as _, Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{artifacts::ArtifactManifest, commands};
use nw_platform::{files, security};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, PaginatedRequestParams},
    service::RunningService,
    transport::TokioChildProcess,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::Command,
    time::{Instant, timeout, timeout_at},
};
use tokio_util::sync::CancellationToken;

const PROFILE: &str = "packaged-quickstart";
const FIXTURE_SHA256: &str = "9aff62348c868712df08ca9fc2c17cef2d7704b7c680922aafd1ae7c8d5892eb";
const MAX_OUTPUT: u32 = 16 * 1024;
const COMMANDS: &[&str] = &[
    "commands.list",
    "commands.schema",
    "access.replay_scope.create",
    "media.probe",
    "assets.register",
    "media.encode",
    "plans.inspect",
    "jobs.submit",
    "jobs.inspect",
    "artifacts.manifest",
    "artifacts.read_chunk",
];

fn env_path(key: &str) -> Result<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .with_context(|| format!("Missing hosted input {key}"))
}
fn text(path: &Path) -> Result<&str> {
    path.to_str()
        .context("The private fixture path was not UTF-8")
}
fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|value| !value.is_empty())
        .with_context(|| format!("The response omitted {key}"))
}
fn file_identity(path: &Path) -> Result<Value> {
    let identity = files::identity(path, &CancellationToken::new())
        .map_err(|_| anyhow!("The hosted fixture file could not be verified"))?;
    Ok(json!({"bytes":identity.bytes.parse::<u64>()?,"sha256":identity.sha256}))
}
fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

struct LocalApp<'a> {
    executable: &'a Path,
    root: &'a Path,
    empty_path: &'a Path,
    profile: &'static str,
}
impl LocalApp<'_> {
    fn command(&self, executable: &Path) -> Command {
        let mut command = Command::new(executable);
        command
            .current_dir(self.root)
            .env_clear()
            .env("PATH", self.empty_path)
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command
    }
    async fn cli(&self, args: &[&str], scoped: bool) -> Result<Vec<u8>> {
        let mut command = self.command(self.executable);
        command
            .arg("--data-dir")
            .arg(self.root)
            .stdin(Stdio::null());
        if scoped {
            command.args(["--access-profile", self.profile]);
        }
        let result = timeout(Duration::from_secs(24), command.args(args).output())
            .await?
            .map_err(|_| anyhow!("The packaged CLI process failed to start"))?;
        ensure!(result.status.success(), "The packaged CLI command failed");
        ensure!(
            result.stdout.len() <= commands::MAX_RESULT_BYTES,
            "The packaged CLI response was too large"
        );
        Ok(result.stdout)
    }
    async fn typed(&self, args: &[&str], scoped: bool) -> Result<Value> {
        let result = commands::decode_json(&self.cli(args, scoped).await?)?;
        ensure!(
            result["ok"] == true,
            "The packaged CLI rejected a fixture command"
        );
        Ok(result["result"].clone())
    }
    async fn grant(
        &self,
        input: &Path,
        output: &Path,
        private: &Path,
        allowed_commands: &[&str],
    ) -> Result<()> {
        let created = self
            .typed(
                &[
                    "access",
                    "profiles",
                    "create",
                    "--name",
                    self.profile,
                    "--read-root",
                    text(input)?,
                    "--write-root",
                    text(output)?,
                    "--json",
                ],
                false,
            )
            .await?;
        let revision = created["revision"]
            .as_u64()
            .context("Missing initial profile revision")?
            .to_string();
        let doc = private.join("quickstart-grants.json");
        let grants = json!({
            "enabled":true,"mode":"operate","client_sessions":false,"owned_object_access":true,
            "allowed_command_ids":allowed_commands,"object_grants":[],
            "read_roots":[input],"write_roots":[output],
        });
        security::write_private(&doc, &serde_json::to_vec(&grants)?, false)?;
        self.typed(
            &[
                "access",
                "profiles",
                "update",
                "--name",
                self.profile,
                "--expected-revision",
                &revision,
                "--grants-file",
                text(&doc)?,
                "--json",
            ],
            false,
        )
        .await?;
        Ok(())
    }
    async fn generated_command(&self, config: &Path) -> Result<Command> {
        let stdout = self
            .cli(
                &[
                    "agents",
                    "setup",
                    "--client",
                    "generic",
                    "--output",
                    text(config)?,
                ],
                true,
            )
            .await?;
        ensure!(
            stdout.is_empty(),
            "Protected config generation produced unexpected stdout"
        );
        let bytes = security::read_private(config, 8192)
            .map_err(|_| anyhow!("The generated stdio configuration was not private"))?;
        let document = commands::decode_json(&bytes)?;
        let expected_args = [
            "--data-dir",
            text(self.root)?,
            "--access-profile",
            self.profile,
            "bridge",
            "--transport",
            "stdio",
        ];
        let executable = &document["mcpServers"]["numera-wiz"];
        ensure!(
            document
                == json!({"mcpServers":{"numera-wiz":{"command":self.executable,"args":expected_args}}}),
            "The generated bridge configuration changed command, scope or custody"
        );
        let command = PathBuf::from(string(executable, "command")?);
        let args: Vec<String> = serde_json::from_value(executable["args"].clone())?;
        let mut bridge = self.command(&command);
        bridge.args(args);
        Ok(bridge)
    }
}

type Peer = RunningService<RoleClient, ()>;

async fn call(peer: &Peer, name: &'static str, params: Value, context: Value) -> Result<Value> {
    let request = CallToolRequestParams::new(name)
        .with_arguments(rmcp::object!({"params":params,"context":context}));
    let reply = timeout(Duration::from_secs(16), peer.call_tool(request))
        .await
        .with_context(|| format!("Official MCP deadline for {name}"))?
        .map_err(|_| anyhow!("The official stdio client failed to call {name}"))?;
    let envelope = serde_json::to_value(reply)?;
    let result = &envelope["structuredContent"];
    ensure!(
        result["ok"].is_boolean(),
        "Missing structured MCP response for {name}"
    );
    Ok(result.clone())
}

async fn result(peer: &Peer, name: &'static str, params: Value) -> Result<Value> {
    let response = call(peer, name, params, json!({})).await?;
    ensure!(
        response["ok"] == true,
        "The packaged bridge rejected {name}"
    );
    Ok(response["result"].clone())
}
async fn discovery(peer: &Peer) -> Result<String> {
    let mut tools = BTreeSet::new();
    let mut cursors = BTreeSet::new();
    let mut next = None;
    for _ in nw_service::ACTIVE_COMMANDS {
        let page = timeout(Duration::from_secs(8), peer.list_tools(next.take()))
            .await?
            .map_err(|_| anyhow!("The official SDK could not enumerate packaged tools"))?;
        ensure!(
            !page.tools.is_empty(),
            "The packaged MCP tool page was empty"
        );
        for tool in page.tools {
            ensure!(
                tools.insert(tool.name.to_string()),
                "The packaged bridge repeated a tool"
            );
        }
        let Some(cursor) = page.next_cursor else {
            let catalog = result(peer, "commands.list", json!({})).await?;
            let schema = result(peer, "commands.schema", json!({"id":"media.encode"})).await?;
            ensure!(
                COMMANDS.iter().all(|name| tools.contains(*name))
                    && catalog["commands"]
                        .as_array()
                        .is_some_and(|rows| rows.iter().any(|row| row["id"] == "media.encode"))
                    && schema["id"] == "media.encode"
                    && schema["params_schema"]["properties"]["settings"].is_object(),
                "Packaged discovery did not expose the documented schema"
            );
            return Ok(string(&catalog, "registry_fingerprint")?.to_owned());
        };
        ensure!(
            cursors.insert(cursor.clone()),
            "The packaged bridge repeated a cursor"
        );
        next = Some(PaginatedRequestParams::default().with_cursor(Some(cursor)));
    }
    Err(anyhow!("Packaged MCP discovery did not terminate"))
}

async fn first_export(
    app: &LocalApp<'_>,
    peer: &Peer,
    fixture: &Path,
    denied_path: &Path,
    output: &Path,
) -> Result<Value> {
    let registry = discovery(peer).await?;
    let denied = call(peer, "media.probe", json!({"path":denied_path}), json!({})).await?;
    ensure!(
        denied["ok"] == false && denied["error"]["code"] == "PATH_DENIED",
        "A valid media input outside the selected read grant was not denied"
    );
    let scope = result(peer, "access.replay_scope.create", json!({})).await?;
    let scope = string(&scope, "replay_scope")?;
    let asset = call(
        peer,
        "assets.register",
        json!({"path":fixture}),
        json!({"replay_scope":scope,"idempotency_key":"packaged-quickstart-register"}),
    )
    .await?;
    ensure!(
        asset["ok"] == true && asset["result"]["identity"]["sha256"] == FIXTURE_SHA256,
        "The bridge did not register the exact packaged media"
    );
    let asset = string(&asset["result"], "id")?;
    let plan = result(
        peer,
        "media.encode",
        json!({"asset_id":asset,"output":output,
        "settings":{"video_stream":0,"container":"mp4","crf":18,"preset":"balanced",
            "audio":{"kind":"drop"},"compute":{"mode":"cpu_only"}}}),
    )
    .await?;
    let plan_id = string(&plan, "id")?;
    let review = result(peer, "plans.inspect", json!({"id":plan_id})).await?;
    let cli_review = app.typed(&["plans", "inspect", plan_id], true).await?;
    ensure!(
        review == plan
            && cli_review == review
            && review["source_sha256"] == FIXTURE_SHA256
            && review["avc_export"]["compute"]["mode"] == "cpu_only"
            && review.get("nvidia_binding").is_none()
            && !output.exists(),
        "Packaged CLI and stdio plan review did not preserve the same exact CPU request"
    );
    let plan_hash = string(&review, "hash")?;
    let submission = call(
        peer,
        "jobs.submit",
        json!({"plan_id":plan_id,"plan_hash":plan_hash}),
        json!({"replay_scope":scope,"idempotency_key":"packaged-quickstart-export"}),
    )
    .await?;
    ensure!(
        submission["ok"] == true,
        "The bridge did not submit the reviewed plan"
    );
    let receipt = string(&submission, "receipt_id")?;
    let id = string(&submission["result"], "job_id")?;
    let cli_job = app
        .typed(&["jobs", "wait", id, "--timeout-seconds", "20"], true)
        .await?;
    let job = result(peer, "jobs.inspect", json!({"id":id})).await?;
    ensure!(
        job["id"] == id
            && job["state"] == "succeeded"
            && cli_job["id"] == id
            && cli_job["state"] == "succeeded"
            && cli_job["plan"]["hash"] == plan_hash
            && job["plan"]["hash"] == plan_hash,
        "The same accepted packaged job did not succeed through both adapters"
    );
    let artifact_id = format!("job-{id}");
    let manifest: ArtifactManifest = serde_json::from_value(
        result(
            peer,
            "artifacts.manifest",
            json!({"artifact_id":artifact_id}),
        )
        .await?,
    )?;
    let length: u32 = manifest.encoded_byte_count.parse()?;
    ensure!(
        manifest.artifact_id == artifact_id
            && manifest.job_id == id
            && manifest.plan_id == plan_id
            && manifest.mime_type == "application/octet-stream"
            && manifest.availability == "retained_published_object"
            && (1..=MAX_OUTPUT.min(manifest.max_chunk_bytes)).contains(&length)
            && job["artifact"]["sha256"] == manifest.sha256
            && cli_job["artifact"]["sha256"] == manifest.sha256,
        "The packaged artifact does not match the accepted output"
    );
    let chunk = result(peer, "artifacts.read_chunk",
        json!({"artifact_id":artifact_id,"expected_sha256":manifest.sha256,"offset":"0","length":length})).await?;
    let bytes = STANDARD.decode(string(&chunk, "data_base64")?)?;
    ensure!(
        chunk["artifact_id"] == artifact_id
            && chunk["offset"] == "0"
            && chunk["actual_length"] == length
            && chunk["total_size"] == manifest.encoded_byte_count
            && chunk["sha256"] == manifest.sha256
            && chunk["eof"] == true
            && bytes.len() == length as usize
            && bytes.get(4..8) == Some(b"ftyp".as_slice())
            && digest(&bytes) == manifest.sha256,
        "The packaged stdio client did not deliver the exact artifact bytes"
    );
    let saved = output.with_file_name("typed-cli-readback.mp4");
    app.typed(
        &[
            "artifacts",
            "save",
            "--artifact-id",
            &artifact_id,
            "--expected-sha256",
            &manifest.sha256,
            "--out",
            text(&saved)?,
        ],
        true,
    )
    .await?;
    let observed = json!({"bytes":length,"sha256":manifest.sha256});
    ensure!(
        file_identity(&saved)? == observed && file_identity(output)? == observed,
        "Typed CLI and MCP did not independently deliver the published bytes"
    );
    Ok(json!({
        "registry_fingerprint":registry,"denied_outside_read":"PATH_DENIED",
        "plan_id":plan_id,"plan_hash":plan_hash,"job_id":id,"receipt_id":receipt,
        "state":"succeeded","compute":"cpu_only","artifact":observed,
        "reviewed_helpers":{"ffmpeg":review["ffmpeg"],"ffprobe":review["ffprobe"]},
    }))
}

async fn drain(root: &Path) -> Result<()> {
    let state = root.join("state");
    if !state.is_dir() {
        return Ok(());
    }
    timeout(Duration::from_secs(25), async {
        loop {
            match files::RootLock::acquire(&state) {
                Ok(_) => return Ok(()),
                Err(error) if error.code == "OWNER_BUSY" => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(_) => return Err(anyhow!("The isolated packaged owner could not be drained")),
            }
        }
    })
    .await
    .context("The isolated packaged owner retained its data root")?
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum FixtureMode {
    Stdio,
    NamedHttp,
    Continuity,
}

async fn observe(expected: String, mode: FixtureMode) -> Result<()> {
    ensure!(
        std::env::consts::ARCH == "x86_64",
        "This fixture requires the Linux x64 package"
    );
    let executable = std::fs::canonicalize(env_path("NW_DESKTOP_EXE")?)?;
    let packaged = env_path("NW_PACKAGED_QUICKSTART_FIXTURE")?;
    let receipt = env_path("NW_PACKAGED_QUICKSTART_RECEIPT")?;
    let proof = commands::decode_json(&security::read_private(&receipt, 1024 * 1024)?)?;
    let source = std::env::var("NW_SOURCE_SHA")?;
    let run = std::env::var("GITHUB_RUN_ID")?.parse::<u64>()?;
    let attempt = std::env::var("GITHUB_RUN_ATTEMPT")?.parse::<u32>()?;
    let producer_attempt =
        std::env::var("NW_PACKAGED_QUICKSTART_PRODUCER_ATTEMPT")?.parse::<u32>()?;
    let upload_id = std::env::var("NW_PACKAGED_QUICKSTART_UPLOAD_ID")?.parse::<u64>()?;
    let upload_sha256 = std::env::var("NW_PACKAGED_QUICKSTART_UPLOAD_SHA256")?;
    ensure!(
        source.len() == 40
            && source.bytes().all(|byte| byte.is_ascii_hexdigit())
            && run != 0
            && attempt != 0
            && (1..=attempt).contains(&producer_attempt)
            && upload_id != 0
            && upload_sha256.len() == 64
            && upload_sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            && proof["source"] == source
            && proof["target"] == "x86_64-unknown-linux-gnu"
            && proof["executable"]["sha256"] == expected
            && file_identity(&executable)? == proof["executable"],
        "The fixture did not bind the exact packaged executable and CI run"
    );
    let fixture = file_identity(&packaged)?;
    ensure!(
        fixture == json!({"bytes":4820,"sha256":FIXTURE_SHA256})
            && proof["first_export"]["fixture"] == fixture,
        "The fixture did not bind the approved packaged quickstart input"
    );
    let temp = tempfile::tempdir()?;
    let root = security::private_directory(&temp.path().join("Agent data café"))?;
    let input = security::private_directory(&temp.path().join("Approved input"))?;
    let output = security::private_directory(&temp.path().join("Approved output"))?;
    let private = security::private_directory(&temp.path().join("Private config"))?;
    let empty = security::private_directory(&temp.path().join("Empty PATH"))?;
    let sample = input.join("clip.mkv");
    let denied = temp.path().join("outside-grant.mkv");
    for path in [&sample, &denied] {
        std::fs::copy(&packaged, path)?;
        ensure!(
            file_identity(path)? == fixture,
            "The isolated fixture differs from the package"
        );
    }
    let app = LocalApp {
        executable: &executable,
        root: &root,
        empty_path: &empty,
        profile: if mode == FixtureMode::Continuity {
            http_continuity::PROFILE
        } else {
            PROFILE
        },
    };
    let deadline = Instant::now()
        + Duration::from_secs(match mode {
            FixtureMode::Stdio => 120,
            FixtureMode::NamedHttp => 180,
            FixtureMode::Continuity => 210,
        });
    let observation = async {
        let commands = if mode == FixtureMode::Continuity {
            http_continuity::COMMANDS
        } else {
            COMMANDS
        };
        timeout_at(deadline, app.grant(&input, &output, &private, commands))
            .await
            .context("The packaged access setup exceeded the observation deadline")??;
        match mode {
            FixtureMode::NamedHttp => {
                let (media, client) = claude_http::run(
                    &app,
                    &private,
                    &sample,
                    &denied,
                    &output.join("output.mp4"),
                    deadline,
                )
                .await?;
                Ok((media, Some(client)))
            }
            FixtureMode::Continuity => {
                let media =
                    http_continuity::run(&app, &private, &sample, &output, deadline).await?;
                Ok((media, None))
            }
            FixtureMode::Stdio => timeout_at(deadline, async {
                let command = app.generated_command(&private.join("mcp.json")).await?;
                let transport = TokioChildProcess::new(command).map_err(|_| {
                    anyhow!("The official MCP SDK could not launch the generated configuration")
                })?;
                let peer = timeout(Duration::from_secs(24), ().serve(transport))
                    .await?
                    .map_err(|_| {
                        anyhow!("Official MCP could not initialize the packaged server")
                    })?;
                let result =
                    first_export(&app, &peer, &sample, &denied, &output.join("output.mp4")).await;
                timeout(Duration::from_secs(8), peer.cancel())
                    .await?
                    .map_err(|_| anyhow!("The packaged MCP session did not close orderly"))?;
                Ok::<_, anyhow::Error>((result?, None))
            })
            .await
            .context("The packaged stdio journey exceeded its observation deadline")?,
        }
    }
    .await;
    drain(&root).await?;
    let (observation, named) = observation?;
    let reviewed_helpers = if mode == FixtureMode::Continuity {
        &observation["lost_ack_replay"]["reviewed_helpers"]
    } else {
        &observation["reviewed_helpers"]
    };
    for helper in ["ffmpeg", "ffprobe"] {
        let launched = &proof["first_launch"]["result"][helper];
        let reviewed = &reviewed_helpers[helper];
        ensure!(
            reviewed["sha256"]
                .as_str()
                .is_some_and(|hash| hash.len() == 64)
                && reviewed["sha256"] == launched["sha256"]
                && reviewed["bytes"] == launched["bytes"],
            "The reviewed CPU job used a different media helper than the package smoke"
        );
    }
    let mut report = json!({
        "schema_version":1,"source_sha":source,"rust_ci_run_id":run,"rust_ci_attempt":attempt,
        "scope":"linux_x64_packaged_agent_quickstart","supported_surfaces":["stdio_mcp","typed_cli"],
        "source_contract":"scenario:D6-J04","release_qualified":false,
        "candidate_package":proof["application_archive"],"executable":proof["executable"],
        "source_ci_artifact":{"id":upload_id,"zip_sha256":upload_sha256,"producer_run_attempt":producer_attempt},
        "fixture":fixture,"declared_config":"generic_stdio","observation":observation,
    });
    let filename = if let Some(named) = named {
        report["scope"] = json!("linux_x64_packaged_claude_http_diagnostic");
        report["supported_surfaces"] = json!([
            "named_claude_http_diagnostic",
            "official_http_sdk_media",
            "typed_cli"
        ]);
        report["declared_config"] = json!("packaged_claude_loopback_http");
        report["named_diagnostic"] = named;
        "packaged-claude-http.json"
    } else if mode == FixtureMode::Continuity {
        report["scope"] = json!("linux_x64_packaged_scoped_http_cli_continuity");
        report["supported_surfaces"] =
            json!(["official_http_sdk", "typed_http", "packaged_typed_cli"]);
        report["declared_config"] = json!("isolated_product_scoped_http");
        "packaged-http-continuity.json"
    } else {
        "packaged-agent-quickstart.json"
    };
    let report = serde_json::to_vec_pretty(&report)?;
    ensure!(
        report.len() <= 8192,
        "Packaged quickstart evidence exceeded its bound"
    );
    let directory = env_path("NW_NATIVE_EVIDENCE_DIR")?;
    std::fs::write(directory.join(filename), report)?;
    Ok(())
}

pub(super) async fn exercise() {
    let expected = match std::env::var("NW_DESKTOP_PORTABLE_SHA256") {
        Ok(expected) => expected,
        Err(std::env::VarError::NotPresent)
            if std::env::var_os("NW_PACKAGED_QUICKSTART_FIXTURE").is_none() =>
        {
            return;
        }
        Err(_) => panic!("The packaged agent fixture requires a portable executable identity"),
    };
    if let Err(error) = observe(expected, FixtureMode::Stdio).await {
        panic!("Packaged agent quickstart failed: {error}");
    }
}

pub(super) async fn exercise_dedicated_http_if_requested() -> bool {
    let mode = match std::env::var("NW_PACKAGED_HTTP_CASE").as_deref() {
        Err(_) => return false,
        Ok("named") => FixtureMode::NamedHttp,
        Ok("continuity") => FixtureMode::Continuity,
        Ok(_) => panic!("Unknown dedicated packaged HTTP witness"),
    };
    scoped_http::require_isolated_main().expect("No isolated main namespace for the HTTP witness");
    let expected = std::env::var("NW_DESKTOP_PORTABLE_SHA256")
        .expect("The HTTP witness requires an exact packaged executable identity");
    if let Err(error) = observe(expected, mode).await {
        panic!("Dedicated packaged HTTP witness failed: {error}");
    }
    true
}
