//! Shared actual packaged controller and scoped HTTP fixture connection.
use super::{LocalApp, Peer, env_path};
use anyhow::{Context as _, Result, anyhow, ensure};
use nw_platform::security;
use rmcp::{
    ServiceExt,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    process::Child,
    time::{Instant, timeout, timeout_at},
};

pub(super) const TOKEN_ENV: &str = "NUMERA_WIZ_MCP_TOKEN";
pub(super) const ENDPOINT: &str = "http://127.0.0.1:1578/mcp";
pub(super) const COMMAND_URL: &str = "http://127.0.0.1:1578/api/v1/commands";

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
        "The packaged HTTP proof requires an isolated exact main push"
    );
    let current = std::fs::read_link("/proc/self/ns/net")?;
    let host = env_path("NW_PACKAGED_HTTP_HOST_NET")?;
    let raw = std::fs::read_to_string("/proc/self/net/dev")?;
    let mut interfaces = raw
        .lines()
        .skip(2)
        .filter_map(|line| line.split_once(':').map(|(name, _)| name.trim()));
    ensure!(
        current != host && interfaces.next() == Some("lo") && interfaces.next().is_none(),
        "The packaged HTTP evidence runner has a non-loopback network"
    );
    Ok(())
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

pub(super) struct ScopedHttp {
    server: Child,
    token: String,
}
impl ScopedHttp {
    pub(super) async fn start(
        app: &LocalApp<'_>,
        private: &Path,
        deadline: Instant,
    ) -> Result<Self> {
        ensure!(
            Instant::now() < deadline,
            "The HTTP observation deadline elapsed before startup"
        );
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
                app.profile,
                "--token-file",
            ])
            .arg(&token_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(|_| anyhow!("The packaged scoped HTTP controller failed to spawn"))?;

        let startup = timeout_at(deadline, await_token(&mut server, &token_file, &start_log))
            .await
            .context("The HTTP controller startup exceeded the observation deadline")
            .and_then(std::convert::identity);
        let token = match startup {
            Ok(token) => token,
            Err(error) => {
                let _ = stop_controller(app, &mut server).await;
                return Err(error);
            }
        };
        Ok(Self { server, token })
    }

    pub(super) fn token(&self) -> &str {
        &self.token
    }

    pub(super) async fn connect(&self) -> Result<Peer> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let transport = StreamableHttpClientTransport::with_client(
            client,
            StreamableHttpClientTransportConfig::with_uri(ENDPOINT).auth_header(&self.token),
        );
        timeout(Duration::from_secs(20), ().serve(transport))
            .await?
            .map_err(|_| {
                anyhow!("The official SDK could not authenticate to the packaged HTTP controller")
            })
    }

    pub(super) async fn close(peer: Peer) -> Result<()> {
        timeout(Duration::from_secs(8), peer.cancel())
            .await?
            .map_err(|_| anyhow!("The scoped official HTTP SDK session did not close"))?;
        Ok(())
    }

    pub(super) async fn stop(mut self, app: &LocalApp<'_>) -> Result<()> {
        stop_controller(app, &mut self.server).await
    }
}
