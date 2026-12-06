//! A named no-login diagnostic and an independent scoped SDK export on real packaged HTTP.
use super::{LocalApp, digest, env_path, file_identity, first_export};
use anyhow::{Context as _, Result, anyhow, ensure};
use nw_domain::commands;
use nw_platform::security;
use rmcp::{
    ServiceExt,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    process::{Child, Command},
    time::timeout,
};

const NAME: &str = "numera-wiz-http";
const ENDPOINT: &str = "http://127.0.0.1:1578/mcp";
const TOKEN_ENV: &str = "NUMERA_WIZ_MCP_TOKEN";
const VENDOR_SHA: &str = "e102f5752019657477a0f39f9c8eed2bab7bf99e6adbbe4be10f939a8990e282";
const VENDOR_BYTES: u64 = 428_306_920;
const VERSION: &str = "2.1.337 (Claude Code)";
const TEMPLATE_SHA: &str = "19ec599e6c136b02efb65d8bc24691706166c8120698eaaa592debb7b485b3fe";
const MAX_DIAGNOSTIC: usize = 8192;

pub(super) fn require_isolated_main() -> Result<()> {
    ensure!(
        std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && std::env::var("GITHUB_REPOSITORY").as_deref() == Ok("KiaroSama/Numera-Wiz")
            && std::env::var("GITHUB_EVENT_NAME").as_deref() == Ok("push")
            && std::env::var("GITHUB_REF").as_deref() == Ok("refs/heads/main")
            && std::env::var("GITHUB_SHA")? == std::env::var("NW_SOURCE_SHA")?
            && std::env::var_os(TOKEN_ENV).is_none()
            && std::env::var_os("GH_TOKEN").is_none()
            && std::env::var_os("ANTHROPIC_API_KEY").is_none()
            && std::env::var_os("CLAUDE_CODE_OAUTH_TOKEN").is_none(),
        "The dedicated packaged Claude proof requires an isolated exact main push"
    );
    let current = std::fs::read_link("/proc/self/ns/net")?;
    let host = env_path("NW_PACKAGED_CLAUDE_HOST_NET")?;
    let raw = std::fs::read_to_string("/proc/self/net/dev")?;
    let mut interfaces = raw
        .lines()
        .skip(2)
        .filter_map(|line| line.split_once(':').map(|(name, _)| name.trim()));
    ensure!(
        current != host && interfaces.next() == Some("lo") && interfaces.next().is_none(),
        "The named Claude evidence runner has a non-loopback network"
    );
    Ok(())
}

async fn console(command: &mut Command, input: Option<&[u8]>) -> Result<Vec<u8>> {
    timeout(Duration::from_secs(22), async {
        let mut child = command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| anyhow!("The locked named client did not launch"))?;
        if let Some(input) = input {
            child
                .stdin
                .take()
                .context("The named client's configuration pipe is missing")?
                .write_all(input)
                .await?;
        }
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .context("The named client has no diagnostic stream")?
            .take((MAX_DIAGNOSTIC + 1) as u64)
            .read_to_end(&mut bytes)
            .await?;
        ensure!(
            bytes.len() <= MAX_DIAGNOSTIC && child.wait().await?.success(),
            "The locked named client diagnostic failed"
        );
        Ok(bytes)
    })
    .await
    .context("The locked named client diagnostic timed out")?
}

fn vendor_client(app: &LocalApp<'_>, binary: &Path, config: &Path, project: &Path) -> Command {
    let mut cmd = app.command(binary);
    cmd.current_dir(project)
        .env("HOME", config)
        .env("XDG_CONFIG_HOME", config.join("settings"))
        .env("XDG_CACHE_HOME", config.join("cache"))
        .env("CLAUDE_CONFIG_DIR", config.join("claude"))
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .env("DISABLE_AUTOUPDATER", "1")
        .env("NO_COLOR", "1")
        .env("NO_PROXY", "127.0.0.1")
        .env("LANG", "C.UTF-8");
    cmd
}

fn exact_selected_line(bytes: &[u8]) -> Result<&str> {
    let expected = format!("{NAME}: {ENDPOINT} (HTTP) - ");
    let diagnostic = std::str::from_utf8(bytes)?;
    let mut servers = diagnostic
        .lines()
        .filter(|line| line.contains(" (HTTP) - "));
    let result = servers
        .next()
        .and_then(|line| line.strip_prefix(&expected))
        .context("Claude Code did not report the exact selected HTTP origin")?;
    ensure!(
        servers.next().is_none(),
        "Claude Code reported an unrelated HTTP server"
    );
    Ok(result)
}

async fn observe_vendor(app: &LocalApp<'_>, private: &Path, token: &str) -> Result<Value> {
    let binary = env_path("NW_PACKAGED_CLAUDE_EXE")?;
    let identity = file_identity(&binary)?;
    ensure!(
        identity == json!({"bytes":VENDOR_BYTES,"sha256":VENDOR_SHA}),
        "The named client differs from the official pinned executable"
    );
    let template = security::read_private(&env_path("NW_PACKAGED_CLAUDE_CONFIG")?, 4096)?;
    ensure!(
        digest(&template) == TEMPLATE_SHA,
        "The staged package HTTP configuration differs from the exact shipped file"
    );
    let parsed = commands::decode_json(&template)?;
    ensure!(
        parsed
            == json!({"mcpServers":{"numera-wiz-http":{"type":"http","url":ENDPOINT,
            "headers":{"Authorization":"Bearer ${NUMERA_WIZ_MCP_TOKEN}"}}}}),
        "The package HTTP configuration contains an unexpected server or credential form"
    );
    let manual = security::read_private(&env_path("NW_PACKAGED_CLAUDE_MANUAL")?, 32768)?;
    ensure!(
        !manual.is_empty(),
        "The actual packaged Claude manual is missing"
    );
    let config = security::private_directory(&private.join("Named client config"))?;
    let project = security::private_directory(&private.join("Named diagnostic project"))?;
    let cli = || vendor_client(app, &binary, &config, &project);
    let version = console(cli().arg("--version"), None).await?;
    ensure!(
        std::str::from_utf8(&version)?.trim() == VERSION,
        "The locked named client dynamically reported an unexpected version"
    );
    let node = serde_json::to_vec(&parsed["mcpServers"][NAME])?;
    console(
        cli().args(["mcp", "add-json", "--scope", "local", NAME, "-"]),
        Some(&node),
    )
    .await?;
    let accepted = console(cli().args(["mcp", "list"]).env(TOKEN_ENV, token), None).await?;
    let refused = console(
        cli()
            .args(["mcp", "list"])
            .env(TOKEN_ENV, "unissued-numera-fixture-value"),
        None,
    )
    .await?;
    ensure!(
        exact_selected_line(&accepted)? == "✔ Connected"
            && exact_selected_line(&refused)?.contains("HTTP 401")
            && !std::str::from_utf8(&accepted)?.contains(token)
            && !std::str::from_utf8(&refused)?.contains(token),
        "The actual named vendor client did not distinguish allowed and denied bearer authentication"
    );
    Ok(json!({
        "version":VERSION,"executable":identity,"endpoint":ENDPOINT,"server":NAME,
        "template":{"bytes":template.len(),"sha256":digest(&template)},
        "manual":{"bytes":manual.len(),"sha256":digest(&manual)},
        "credential_response":{"accepted":"connected","invalid":"http_401"},
        "accepted_diagnostic":{"bytes":accepted.len(),"sha256":digest(&accepted)},
        "denied_diagnostic":{"bytes":refused.len(),"sha256":digest(&refused)},
        "network":"private_linux_loopback_only","mode":"authenticated_no_login_mcp_list",
    }))
}

async fn await_token(server: &mut Child, token_file: &Path, start_log: &Path) -> Result<String> {
    timeout(Duration::from_secs(25), async {
        loop {
            ensure!(
                server.try_wait()?.is_none(),
                "The packaged HTTP controller stopped before credential delivery"
            );
            match std::fs::symlink_metadata(token_file) {
                Ok(_) => {
                    let ready = String::from_utf8(security::read_private(start_log, 32 * 1024)?)?;
                    if !ready.lines().any(|line| {
                        line.contains("Scoped HTTP API/MCP ready; credential omitted")
                            && line.contains("http://127.0.0.1:1578")
                    }) {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                    let token = String::from_utf8(security::read_private(token_file, 256)?)?;
                    ensure!(
                        token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()),
                        "The bounded packaged HTTP controller token was malformed"
                    );
                    return Ok(token);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(error) => return Err(error.into()),
            }
        }
    })
    .await
    .context("The packaged HTTP controller did not deliver a scoped credential")?
}

async fn stop_controller(app: &LocalApp<'_>, server: &mut Child) -> Result<()> {
    let pid = server
        .id()
        .context("The scoped HTTP controller exited early")?;
    let status = timeout(
        Duration::from_secs(4),
        app.command(Path::new("/usr/bin/kill"))
            .args(["-INT", "--", &pid.to_string()])
            .status(),
    )
    .await??;
    ensure!(
        status.success(),
        "The scoped HTTP controller could not receive shutdown"
    );
    let status = timeout(Duration::from_secs(15), server.wait()).await??;
    ensure!(
        status.success(),
        "The scoped HTTP controller did not release its listener cleanly"
    );
    Ok(())
}

pub(super) async fn run(
    app: &LocalApp<'_>,
    private: &Path,
    fixture: &Path,
    denied: &Path,
    output: &Path,
) -> Result<(Value, Value)> {
    let token_file = private.join("Scoped runtime token");
    let start_log = private.join("Scoped controller startup");
    security::write_private(&start_log, b"", false)?;
    let log = std::fs::OpenOptions::new().append(true).open(&start_log)?;
    let mut server = app
        .command(app.executable)
        .arg("--data-dir")
        .arg(app.root)
        .args([
            "serve",
            "--port",
            "1578",
            "--access-profile",
            super::PROFILE,
            "--token-file",
        ])
        .arg(&token_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|_| anyhow!("The packaged scoped HTTP controller failed to spawn"))?;
    let result = async {
        let token = await_token(&mut server, &token_file, &start_log).await?;
        let named = observe_vendor(app, private, &token).await?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let transport = StreamableHttpClientTransport::with_client(
            client,
            StreamableHttpClientTransportConfig::with_uri(ENDPOINT).auth_header(&token),
        );
        let peer = timeout(Duration::from_secs(20), ().serve(transport))
            .await?
            .map_err(|_| {
                anyhow!("The official SDK could not authenticate to the packaged HTTP controller")
            })?;
        let observation = first_export(app, &peer, fixture, denied, output).await;
        timeout(Duration::from_secs(8), peer.cancel())
            .await?
            .map_err(|_| anyhow!("The scoped official HTTP SDK session did not close"))?;
        Ok((observation?, named))
    }
    .await;
    let cleanup = stop_controller(app, &mut server).await;
    let observation = result?;
    cleanup?;
    Ok(observation)
}
