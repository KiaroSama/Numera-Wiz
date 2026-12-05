//! Keep the disposable owner attached to an actual hosted child handle.
use super::{MAX_JSON, read_json, text};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::{decode_json, registry_fingerprint};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

struct RetainedChild(Child);

impl RetainedChild {
    fn spawn(command: &mut Command) -> Result<Self> {
        Ok(Self(command.spawn()?))
    }

    fn alive(&mut self) -> Result<bool> {
        Ok(self.0.try_wait()?.is_none())
    }

    fn wait(&mut self, timeout: Duration, check: impl Fn() -> Result<()>) -> Result<ExitStatus> {
        let started = Instant::now();
        loop {
            check()?;
            if let Some(status) = self.0.try_wait()? {
                return Ok(status);
            }
            ensure!(
                started.elapsed() < timeout,
                "Owned repair fixture process exceeded its deadline"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for RetainedChild {
    fn drop(&mut self) {
        if self.0.try_wait().is_ok_and(|status| status.is_none()) && self.0.kill().is_ok() {
            let _ = self.0.wait();
        }
    }
}

pub(crate) struct Owner {
    child: RetainedChild,
    record: Value,
}

impl Owner {
    pub(crate) fn start(
        mut command: Command,
        root: &Path,
        executable_sha256: &str,
        previous_epoch: Option<&str>,
    ) -> Result<Self> {
        let record_path = root.join("runtime/owner.json");
        let expected_root = fs::canonicalize(root)?;
        let expected_registry = registry_fingerprint();
        let mut child = RetainedChild::spawn(
            command
                .arg("__owner")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )?;
        let started = Instant::now();
        let record = loop {
            ensure!(
                child.alive()?,
                "Owned packaged owner exited before readiness"
            );
            if let Ok(bytes) = nw_platform::security::read_private(&record_path, 16 * 1024)
                && let Ok(record) = decode_json(&bytes)
                && record["epoch"].as_str() != previous_epoch
            {
                ensure!(
                    record["build"] == executable_sha256
                        && record["registry"] == expected_registry
                        && fs::canonicalize(text(&record, "canonical_root")?)? == expected_root,
                    "Packaged owner identity differs from the held app or private data root"
                );
                let epoch = text(&record, "epoch")?;
                nw_domain::projects::validate_id(epoch)?;
                nw_domain::projects::validate_id(text(&record, "root_id")?)?;
                if health_matches(&record).is_ok() {
                    break record;
                }
            }
            ensure!(
                started.elapsed() < Duration::from_secs(40),
                "Owned packaged owner did not become ready"
            );
            thread::sleep(Duration::from_millis(100));
        };
        let mut owner = Self { child, record };
        owner.check(root)?;
        Ok(owner)
    }

    pub(super) fn epoch(&self) -> &Value {
        &self.record["epoch"]
    }

    pub(super) fn root_id(&self) -> &Value {
        &self.record["root_id"]
    }

    pub(super) fn check(&mut self, root: &Path) -> Result<()> {
        ensure!(
            self.child.alive()?,
            "Held packaged owner is no longer running"
        );
        let bytes =
            nw_platform::security::read_private(&root.join("runtime/owner.json"), 16 * 1024)?;
        ensure!(
            decode_json(&bytes)? == self.record,
            "Protected repair owner record changed"
        );
        health_matches(&self.record)?;
        let reply = http(
            &self.record,
            "/internal/lease",
            Some(&json!({"id":self.epoch(), "public":false})),
        )?;
        ensure!(
            reply["ok"] == true,
            "Repair fixture owner lease was not acknowledged"
        );
        Ok(())
    }

    pub(super) fn stop(mut self, root: &Path) -> Result<()> {
        self.check(root)?;
        let response = http(
            &self.record,
            "/internal/lease",
            Some(&json!({"id":self.epoch(), "release":true})),
        )?;
        ensure!(
            response["ok"] == true,
            "Repair fixture owner lease was not released"
        );
        // Allow the last 30-second project read ticket and 15-second idle grace to drain.
        let ended = self.child.wait(Duration::from_secs(55), || Ok(()))?;
        ensure!(
            ended.success(),
            "Owned repair fixture owner did not stop cleanly"
        );
        Ok(())
    }
}

fn health_matches(record: &Value) -> Result<()> {
    let health = http(record, "/health", None)?;
    ensure!(
        ["epoch", "root_id", "build", "registry"]
            .iter()
            .all(|field| health[*field] == record[*field]),
        "Packaged repair owner health identity changed"
    );
    Ok(())
}

fn http(record: &Value, route: &str, body: Option<&Value>) -> Result<Value> {
    let port = record["port"]
        .as_u64()
        .filter(|port| (1..=65535).contains(port))
        .context("Invalid private owner port")?;
    let bearer = text(record, "bearer")?;
    ensure!(
        bearer.len() == 64 && bearer.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "Invalid private owner credential shape"
    );
    let url = format!("http://127.0.0.1:{port}{route}");
    let mut command = Command::new("/usr/bin/curl");
    command.env_clear().args([
        "--disable",
        "--config",
        "-",
        "--noproxy",
        "*",
        "--proto",
        "=http",
        "--fail",
        "--silent",
        "--max-time",
        "4",
        "--connect-timeout",
        "2",
        "--max-filesize",
        "16384",
        "--url",
        &url,
    ]);
    if let Some(json) = body {
        command.args([
            "--header",
            "Content-Type: application/json",
            "--data-binary",
            &serde_json::to_string(json)?,
        ]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    writeln!(
        child
            .stdin
            .take()
            .context("Private owner credential pipe")?,
        "header = \"Authorization: Bearer {bearer}\""
    )?;
    let response = child.wait_with_output()?;
    ensure!(
        response.status.success() && response.stdout.len() <= 16 * 1024,
        "Protected owner loopback request failed"
    );
    Ok(decode_json(&response.stdout)?)
}

pub(super) fn call(mut command: Command, log: &Path, args: &[&str]) -> Result<Value> {
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(log)?;
    let mut child = RetainedChild::spawn(
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(file)
            .stderr(Stdio::null()),
    )?;
    let status = child.wait(Duration::from_secs(30), || {
        ensure!(
            fs::metadata(log)?.len() <= MAX_JSON,
            "Repair fixture CLI response exceeds its bound"
        );
        Ok(())
    })?;
    let result = read_json(log);
    if !status.success() {
        let code = result
            .as_ref()
            .ok()
            .and_then(|result| result["error"]["code"].as_str())
            .filter(|code| {
                (1..=64).contains(&code.len())
                    && code
                        .bytes()
                        .all(|byte| byte.is_ascii_uppercase() || byte == b'_')
            })
            .unwrap_or("UNKNOWN");
        anyhow::bail!("Packaged repair fixture CLI command failed ({status}): {code}");
    }
    let result = result?;
    ensure!(
        result["ok"] == true,
        "Packaged repair fixture CLI envelope differs"
    );
    Ok(result)
}
