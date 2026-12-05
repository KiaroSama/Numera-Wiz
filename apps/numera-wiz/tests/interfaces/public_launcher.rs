//! Observe the real native launchers and their one protected owner.
use super::{initialize_legacy_owner_fixture, wait_for_idle_owner_unlock};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::Request;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::Read,
    net::{Ipv4Addr, TcpListener},
    path::Path,
    process::Stdio,
    time::Duration,
};
use tokio::process::{Child, Command};

fn launcher(root: &Path, port: u16, delivery: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_numera-wiz"));
    command
        .arg("--data-dir")
        .arg(root)
        .args(["serve", "--port", &port.to_string(), "--token-file"])
        .arg(delivery)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command
}

async fn launch_token(child: &mut Child, delivery: &Path, port: u16) -> Result<String> {
    let diagnostics = delivery.with_extension("stderr");
    let endpoint = json!(format!("http://127.0.0.1:{port}")).to_string();
    let endpoint_field = format!("endpoint={}", endpoint.escape_debug());
    tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            if let Some(status) = child.try_wait()? {
                anyhow::bail!("A public launcher exited before readiness: {status}");
            }
            let mut log = Vec::new();
            File::open(&diagnostics)?
                .take(65_537)
                .read_to_end(&mut log)?;
            ensure!(
                log.len() <= 65_536,
                "Public launcher diagnostics exceeded the fixture bound"
            );
            let ready = String::from_utf8_lossy(&log).lines().any(|line| {
                line.strip_prefix('[')
                    .and_then(|line| line.split_once("] "))
                    .is_some_and(|(_, diagnostic)| {
                        diagnostic
                            .starts_with("[INFO] Scoped HTTP API/MCP ready; credential omitted ")
                            && diagnostic
                                .split_ascii_whitespace()
                                .any(|part| part == endpoint_field)
                    })
            });
            if ready {
                let bytes = nw_platform::security::read_private(delivery, 256)
                    .map_err(|_| anyhow::anyhow!("Launcher credential delivery was unavailable"))?;
                let credential = String::from_utf8(bytes)
                    .map_err(|_| anyhow::anyhow!("Launcher credential encoding was invalid"))?;
                ensure!(
                    credential.len() == 64
                        && credential.bytes().all(|byte| byte.is_ascii_hexdigit()),
                    "Launcher credential format was invalid"
                );
                let pid = child
                    .id()
                    .context("The public launcher no longer has a PID")?;
                let status = std::fs::read_to_string(format!("/proc/{pid}/status"))?;
                let caught = status
                    .lines()
                    .find_map(|line| line.strip_prefix("SigCgt:"))
                    .context("Missing the launcher caught-signal mask")?;
                let caught = u64::from_str_radix(caught.trim(), 16)?;
                // Linux uses bit 1 for SIGINT, signal number 2.
                ensure!(
                    caught & 0b10 != 0,
                    "The public launcher has no SIGINT handler"
                );
                return Ok(credential);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .context("Public launcher startup exceeded its deadline")?
}

async fn stop(child: &mut Child, require_live: bool) -> Result<()> {
    if let Some(status) = child.try_wait()? {
        ensure!(
            !require_live,
            "The public launcher exited before SIGINT: {status}"
        );
        ensure!(
            status.success(),
            "The public launcher exited unsuccessfully: {status}"
        );
        return Ok(());
    }
    let pid = child
        .id()
        .context("The public launcher process was no longer owned")?;
    let status = Command::new("/bin/kill")
        .args(["-INT", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await?;
    ensure!(
        status.success(),
        "The public launcher did not receive shutdown"
    );
    let status = tokio::time::timeout(Duration::from_secs(8), child.wait()).await??;
    ensure!(
        status.success(),
        "The public launcher did not close gracefully: {status}"
    );
    Ok(())
}

async fn response(request: reqwest::RequestBuilder) -> Result<Value> {
    let mut response = request.send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len().saturating_add(chunk.len()) <= 256 * 1024,
            "Public launcher response exceeded the command byte budget"
        );
        bytes.extend_from_slice(&chunk);
    }
    nw_domain::commands::decode_json(&bytes).map_err(Into::into)
}

async fn command(
    client: &reqwest::Client,
    endpoint: &str,
    bearer: &str,
    request: &Request,
) -> Result<Value> {
    let body = response(
        client
            .post(format!("{endpoint}/api/v1/commands"))
            .bearer_auth(bearer)
            .json(request),
    )
    .await?;
    ensure!(
        body["request_id"] == request.request_id,
        "Launcher command correlation changed"
    );
    Ok(body)
}

async fn interact(
    root: &Path,
    first: &mut Child,
    second: &mut Child,
    delivery_a: &Path,
    delivery_b: &Path,
    port: u16,
    unselected: TcpListener,
) -> Result<Value> {
    let first_bearer = launch_token(first, delivery_a, port).await?;
    let second_bearer = launch_token(second, delivery_b, port).await?;
    ensure!(
        first_bearer != second_bearer,
        "Launchers did not receive independent credentials"
    );
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()?;
    let endpoint = format!("http://127.0.0.1:{port}");
    let health =
        |bearer: &str| response(client.get(format!("{endpoint}/health")).bearer_auth(bearer));
    let owner = health(&first_bearer).await?;
    for key in ["root_id", "epoch", "build"] {
        ensure!(
            owner[key].as_str().is_some_and(|value| !value.is_empty()),
            "Missing owner identity"
        );
    }
    ensure!(
        health(&second_bearer).await? == owner,
        "The second launcher reached a different owner"
    );
    let scope = command(
        &client,
        &endpoint,
        &first_bearer,
        &Request::query("access.replay_scope.create", json!({})),
    )
    .await?;
    ensure!(
        scope["ok"] == true,
        "The original launcher could not issue a scoped replay identity"
    );
    let mut request = Request::query(
        "projects.create",
        json!({"name":"Public launcher lifetime"}),
    );
    request.request_id = "public-launcher-accept".into();
    request.replay_scope = Some(
        scope["result"]["replay_scope"]
            .as_str()
            .context("Missing launcher replay scope")?
            .to_owned(),
    );
    request.idempotency_key = Some("public-launcher-lifetime".into());
    let accepted = command(&client, &endpoint, &first_bearer, &request).await?;
    ensure!(
        accepted["ok"] == true && accepted["receipt_id"].is_string(),
        "The public launcher did not accept a durable project"
    );
    let project = accepted["result"]["project_id"]
        .as_str()
        .context("Missing accepted project identity")?;
    stop(first, true).await?;
    // Let the 15-second public idle grace and the one-second owner monitor
    // sample pass without a request that could keep the listener active.
    tokio::time::sleep(Duration::from_secs(16)).await;
    ensure!(
        second.try_wait()?.is_none(),
        "Closing the first launcher ended the survivor"
    );
    ensure!(
        health(&second_bearer).await? == owner,
        "The surviving launcher did not preserve the scoped listener past idle grace"
    );

    let other_port = unselected.local_addr()?.port();
    let denied_delivery = root.join("different-port-token");
    let denied = tokio::time::timeout(
        Duration::from_secs(15),
        launcher(root, other_port, &denied_delivery)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output(),
    )
    .await??;
    ensure!(
        !denied.status.success() && denied.stdout.is_empty(),
        "A conflicting launcher did not fail cleanly"
    );
    let diagnostic = String::from_utf8_lossy(&denied.stderr);
    ensure!(
        diagnostic.contains("PUBLIC_LISTENER_CONFLICT") && diagnostic.contains(endpoint.as_str()),
        "The conflict did not identify the active endpoint"
    );
    ensure!(
        !diagnostic.contains(first_bearer.as_str())
            && !diagnostic.contains(second_bearer.as_str())
            && !diagnostic.contains(root.to_str().context("Fixture root was not UTF-8")?),
        "The conflict disclosed a credential or private data path"
    );
    ensure!(
        !denied_delivery.exists(),
        "A refused launcher published a credential"
    );
    drop(unselected);
    drop(
        TcpListener::bind((Ipv4Addr::LOCALHOST, other_port))
            .context("Rejected launcher left a second listener")?,
    );
    ensure!(
        health(&second_bearer).await? == owner,
        "Rejection changed the active owner or listener"
    );

    request.request_id = "public-launcher-replay".into();
    let replayed = command(&client, &endpoint, &second_bearer, &request).await?;
    ensure!(
        replayed["ok"] == true
            && replayed["receipt_id"] == accepted["receipt_id"]
            && replayed["result"] == accepted["result"],
        "The surviving scoped launcher did not retain the accepted receipt"
    );
    let list = command(
        &client,
        &endpoint,
        &second_bearer,
        &Request::query("projects.list", json!({"limit":8})),
    )
    .await?;
    let rows = list["result"]["items"]
        .as_array()
        .context("Missing project readback")?;
    ensure!(
        list["ok"] == true
            && rows.len() == 1
            && rows[0]["id"] == project
            && rows[0]["name"] == "Public launcher lifetime",
        "The surviving launcher changed or duplicated the project"
    );
    let denied_scope = command(
        &client,
        &endpoint,
        &second_bearer,
        &Request::query("access.profiles.list", json!({})),
    )
    .await?;
    ensure!(
        denied_scope["ok"] == false && denied_scope["error"]["code"] == "PERMISSION_DENIED",
        "The surviving launcher gained native-owner access"
    );
    Ok(
        json!({"root_id":owner["root_id"],"owner_epoch":owner["epoch"],"build":owner["build"],
        "accepted_receipt":accepted["receipt_id"],"project_id":project,"same_receipt_after_close":true,
        "conflict":"PUBLIC_LISTENER_CONFLICT","active_endpoint_reported":true,"scoped_authority_retained":true}),
    )
}

pub(super) async fn exercise() {
    let temp = tempfile::tempdir().unwrap();
    let root = nw_platform::security::private_directory(&temp.path().join("launcher-state"))
        .expect("Protected launcher fixture root");
    let root = root.as_path();
    initialize_legacy_owner_fixture(root);
    let selected = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let unselected = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = selected.local_addr().unwrap().port();
    let delivery_a = root.join("launcher-a-token");
    let delivery_b = root.join("launcher-b-token");
    drop(selected);
    let spawn = |delivery: &Path| {
        launcher(root, port, delivery)
            .stderr(File::create_new(delivery.with_extension("stderr")).unwrap())
            .spawn()
            .unwrap()
    };
    let mut first = spawn(&delivery_a);
    let mut second = spawn(&delivery_b);
    let result = tokio::time::timeout(
        Duration::from_secs(75),
        interact(
            root,
            &mut first,
            &mut second,
            &delivery_a,
            &delivery_b,
            port,
            unselected,
        ),
    )
    .await;
    let first_closed = stop(&mut first, false).await;
    let second_closed = stop(&mut second, false).await;
    let mut observation = result
        .expect("Public launcher journey exceeded its deadline")
        .expect("Public launcher journey failed");
    first_closed.expect("First public launcher cleanup failed");
    second_closed.expect("Second public launcher cleanup failed");
    wait_for_idle_owner_unlock(root).await;
    observation["owner_drained_within_35_seconds"] = json!(true);
    let executable = Path::new(env!("CARGO_BIN_EXE_numera-wiz"));
    let identity =
        nw_platform::files::identity(executable, &tokio_util::sync::CancellationToken::new())
            .expect("Launcher fixture executable identity was unavailable");
    assert_eq!(
        observation["build"], identity.sha256,
        "Owner build identity differed from the physical launcher binary"
    );
    if let (Ok(source), Ok(run), Ok(attempt)) = (
        std::env::var("NW_SOURCE_SHA"),
        std::env::var("GITHUB_RUN_ID"),
        std::env::var("GITHUB_RUN_ATTEMPT"),
    ) {
        assert!(source.len() == 40 && source.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let run = run.parse::<u64>().expect("Invalid hosted run identity");
        let attempt = attempt.parse::<u32>().expect("Invalid hosted run attempt");
        assert!(run != 0 && attempt != 0);
        let report = json!({"schema_version":1,"scope":"linux_x64_development_public_launcher_lifetime","obligation":"scenario:D6-J02",
            "release_qualified":false,"source_sha":source,"rust_ci_run":run,"rust_ci_attempt":attempt,
            "application_sha256":observation["build"],"observation":observation});
        let bytes = serde_json::to_vec_pretty(&report).unwrap();
        assert!(bytes.len() < 4096);
        let directory =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/interface-evidence");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("public-launcher-lifetime.json"), bytes).unwrap();
    }
}
