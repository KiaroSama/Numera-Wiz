//! Control and reap only the fixture owner and its explicitly admitted CLI processes.
use super::*;
use super::{
    startup_frame::{OwnerStdout, drain_owner_stdout},
    stderr_capture::{legacy_owner_filesystem_error, owner_stderr_diagnostic},
};

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub(super) struct OwnerRecord {
    canonical_root: String,
    pub(super) root_id: String,
    pub(super) epoch: String,
    pub(super) build: String,
    pub(super) registry: String,
    port: u16,
    bearer: String,
}
pub(super) struct Captured {
    pub(super) bytes: Vec<u8>,
    pub(super) total: u64,
}
pub(super) async fn drain(mut input: impl AsyncRead + Unpin) -> Result<Captured> {
    let mut bytes = Vec::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 8192];
    loop {
        let count = input.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        total = total
            .checked_add(count as u64)
            .context("Process output count")?;
        let keep = count.min(MAX_BODY.saturating_sub(bytes.len()));
        bytes.extend_from_slice(&buffer[..keep]);
    }
    Ok(Captured { bytes, total })
}

async fn response_bytes(mut response: reqwest::Response) -> Result<Value> {
    ensure!(
        response.status().is_success(),
        "Private owner HTTP status failed"
    );
    ensure!(
        response
            .content_length()
            .is_none_or(|length| length <= MAX_BODY as u64),
        "Owner response exceeds bound"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len().saturating_add(chunk.len()) <= MAX_BODY,
            "Owner response exceeds bound"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes)?)
}
pub(super) fn owner_record_stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = fs::symlink_metadata(path).ok()?;
    metadata
        .is_file()
        .then_some((metadata.len(), metadata.modified().ok()?))
}

pub(super) fn owner_record_replaced(
    path: &Path,
    previous: Option<(u64, std::time::SystemTime)>,
) -> bool {
    previous.is_none() || owner_record_stamp(path).is_some_and(|stamp| Some(stamp) != previous)
}

pub(super) struct Owner {
    child: Child,
    stderr: tokio::task::JoinHandle<Result<Captured>>,
    stdout: OwnerStdout,
    pub(super) record: OwnerRecord,
    http: reqwest::Client,
    lease: String,
    last_lease_renewal: Option<Instant>,
    pub(super) binary: Binary,
    last_project_query: Option<tokio::time::Instant>,
}
impl Owner {
    pub(super) async fn start(
        binary: &Binary,
        root: &Path,
        prior_epochs: &mut BTreeSet<String>,
        root_id: &mut Option<String>,
        evidence: &Evidence,
    ) -> Result<Self> {
        binary.verify()?;
        let record_path = root.join("runtime/owner.json");
        // The immutable Windows package can publish its record by replacement
        // while a previous generation's record is still present. Wait for the
        // new file metadata before opening it for the full ACL and identity checks.
        let previous_record = cfg!(windows)
            .then(|| owner_record_stamp(&record_path))
            .flatten();
        let mut child = Command::new(&binary.path)
            .arg("--data-dir")
            .arg(root)
            .arg("__owner")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdout = OwnerStdout(tokio::spawn(drain_owner_stdout(
            child.stdout.take().context("Owner stdout")?,
        )));
        let mut stderr = tokio::spawn(drain(child.stderr.take().context("Owner stderr")?));
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(20))
            .build()?;
        let readiness = tokio::time::timeout(Duration::from_secs(45), async {
            loop {
                if let Some(status) = child.try_wait()? {
                    evidence.record(json!({"phase":"owner-premature-exit","binary":binary.label,"exit_code":status.code(),"source":binary.source,"expected_build":binary.identity["sha256"]}))?;
                    anyhow::bail!("Controlled owner exited before readiness");
                }
                if owner_record_replaced(&record_path, previous_record)
                    && let Ok(bytes) = security::read_private(&record_path, 16384)
                    && let Ok(record) = serde_json::from_slice::<OwnerRecord>(&bytes)
                    && record.build == binary.hash()? && !prior_epochs.contains(&record.epoch)
                {
                    ensure!(fs::canonicalize(&record.canonical_root)? == root && record.port != 0, "Private owner canonical root/port differs");
                    if let Ok(response) = http.get(format!("http://127.0.0.1:{}/health", record.port)).bearer_auth(&record.bearer).send().await
                        && let Ok(health) = response_bytes(response).await
                    {
                        ensure!(health["epoch"] == record.epoch && health["root_id"] == record.root_id && health["build"] == record.build && health["registry"] == record.registry, "Owner health/bootstrap identity differs");
                        if let Some(expected) = root_id.as_ref() { ensure!(*expected == record.root_id, "Root UUID changed across owners"); }
                        return Ok::<_, anyhow::Error>(record);
                    }
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }).await;
        let ready = match readiness {
            Ok(Ok(record)) => record,
            failure => {
                let observed = child.try_wait()?;
                let reaped = if observed.is_none() {
                    // Cleanup is restricted to this retained child; a killed generation
                    // is never reopened or counted as preservation evidence.
                    let _ = child.start_kill();
                    matches!(
                        tokio::time::timeout(Duration::from_secs(5), child.wait()).await,
                        Ok(Ok(_))
                    )
                } else {
                    true
                };
                let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                let (captured, startup_stdout) = tokio::join!(
                    tokio::time::timeout_at(deadline, &mut stderr),
                    stdout.collect(deadline, reaped),
                );
                if let Ok(Ok(Ok(captured))) = captured {
                    let diagnostics = String::from_utf8_lossy(&captured.bytes);
                    let codes = [
                        "STORE_VERSION_UNSUPPORTED",
                        "STORE_RECOVERY_REQUIRED",
                        "OWNER_BUSY",
                        "OWNER_IDENTITY_CONFLICT",
                        "FILESYSTEM_ERROR",
                        "LOG_STORAGE_ERROR",
                        "ADAPTER_ERROR",
                    ]
                    .into_iter()
                    .filter(|code| diagnostics.contains(*code))
                    .collect::<Vec<_>>();
                    let legacy_filesystem_os_error = (binary.label != "current"
                        && reaped
                        && captured.total == captured.bytes.len() as u64)
                        .then(|| legacy_owner_filesystem_error(&diagnostics))
                        .flatten();
                    evidence.record(json!({"phase":"owner-start-failed","binary":binary.label,"exit_code":observed.as_ref().and_then(|status| status.code()),"cleanup_killed_owned_child":observed.is_none(),"stderr_bytes":captured.total,"retained_stderr_sha256":sha(&captured.bytes),"recognized_error_codes":codes,"startup_stdout":startup_stdout,"startup_stderr":owner_stderr_diagnostic(&captured, reaped),"legacy_filesystem_os_error":legacy_filesystem_os_error,"previous_record_replaced":previous_record.map(|stamp| owner_record_replaced(&record_path, Some(stamp)))}))?;
                }
                return Err(match failure {
                    Ok(Err(error)) => error,
                    Err(_) => anyhow::anyhow!("Controlled owner readiness deadline"),
                    Ok(Ok(_)) => unreachable!(),
                });
            }
        };
        ensure!(
            uuid::Uuid::parse_str(&ready.epoch)?.to_string() == ready.epoch
                && uuid::Uuid::parse_str(&ready.root_id)?.to_string() == ready.root_id,
            "Owner epoch/root must be canonical UUIDs"
        );
        prior_epochs.insert(ready.epoch.clone());
        *root_id = Some(ready.root_id.clone());
        let mut owner = Self {
            child,
            stderr,
            stdout,
            record: ready,
            http,
            lease: uuid::Uuid::new_v4().to_string(),
            last_lease_renewal: None,
            binary: binary.clone(),
            last_project_query: None,
        };
        owner.renew().await?;
        let registry = owner
            .command(&query("commands.list", json!({})), evidence)
            .await?;
        let result = &registry["result"];
        let fingerprint = if binary.label == "current" {
            let registered = commands::active_registry();
            let expected: Vec<_> = registered.iter().map(Descriptor::catalog_entry).collect();
            let fingerprint = commands::registry_fingerprint();
            ensure!(
                result["commands"] == serde_json::to_value(expected)?
                    && result["registry_fingerprint"] == fingerprint,
                "Actual current catalog or registry fingerprint differs from the compiled registry"
            );
            fingerprint
        } else {
            sha(&serde_json::to_vec(&ordered(result["commands"].clone()))?)
        };
        ensure!(
            result["commands"].is_array() && fingerprint == owner.record.registry,
            "Actual binary registry fingerprint differs from health"
        );
        evidence.record(json!({"phase":"owner-ready","binary":binary.label,"source":binary.source,"canonical_root":root,"root_id":owner.record.root_id,"epoch":owner.record.epoch,"build":owner.record.build,"registry":fingerprint}))?;
        Ok(owner)
    }
    async fn private(&self, route: &str, body: &Value) -> Result<Value> {
        response_bytes(
            self.http
                .post(format!("http://127.0.0.1:{}{route}", self.record.port))
                .bearer_auth(&self.record.bearer)
                .json(body)
                .send()
                .await?,
        )
        .await
    }
    async fn renew(&mut self) -> Result<()> {
        ensure!(
            self.child.try_wait()?.is_none(),
            "Controlled owner exited while leased"
        );
        // Measure from request start, conservatively preceding server acceptance.
        let renewed_at = Instant::now();
        self.private("/internal/lease", &json!({"id":self.lease,"public":false}))
            .await?;
        self.last_lease_renewal = Some(renewed_at);
        Ok(())
    }
    async fn cli_boundary(&mut self, root: &Path) -> Result<u64> {
        ensure!(
            self.child
                .try_wait()
                .map_err(|_| anyhow::anyhow!("Retained owner child status unavailable"))?
                .is_none(),
            "Retained owner child exited before CLI ownership check"
        );
        let bytes = security::read_private(&root.join("runtime/owner.json"), 16384)
            .map_err(|_| anyhow::anyhow!("Protected owner record unavailable"))?;
        let observed: OwnerRecord = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("Protected owner record invalid"))?;
        ensure!(
            observed == self.record,
            "Protected owner record changed from the retained original"
        );
        self.health_unchanged()
            .await
            .map_err(|_| anyhow::anyhow!("Retained owner health/identity check failed"))?;
        let lease_age_ms = u64::try_from(
            self.last_lease_renewal
                .context("Controlled owner lease has never been renewed")?
                .elapsed()
                .as_millis(),
        )
        .context("Controlled owner lease age exceeds evidence range")?;
        self.renew()
            .await
            .map_err(|_| anyhow::anyhow!("Retained owner same-lease renewal failed"))?;
        ensure!(
            self.child
                .try_wait()
                .map_err(|_| anyhow::anyhow!("Retained owner child status unavailable"))?
                .is_none(),
            "Retained owner child exited during CLI ownership check"
        );
        Ok(lease_age_ms)
    }
    pub(super) async fn command(&mut self, request: &Value, evidence: &Evidence) -> Result<Value> {
        self.renew().await?;
        let response = self.private("/api/v1/commands", request).await?;
        if ["projects.inspect", "sequences.inspect"]
            .iter()
            .any(|id| request["command"]["id"] == *id)
        {
            self.last_project_query = Some(tokio::time::Instant::now());
        }
        evidence.record(json!({"phase":"command","binary":self.binary.label,"command":request["command"]["id"],"request_id":request["request_id"],"ok":response["ok"],"error_code":response["error"]["code"],"receipt_id":response["receipt_id"],"response_sha256":sha(&serde_json::to_vec(&response)?)}))?;
        ensure!(
            response["ok"] == true && response["request_id"] == request["request_id"],
            "Actual owner command failed or response identity differs (see sanitized evidence)"
        );
        Ok(response)
    }
    pub(super) async fn health_unchanged(&mut self) -> Result<()> {
        ensure!(
            self.child.try_wait()?.is_none(),
            "Original owner disappeared during conflicting attachment"
        );
        let health = response_bytes(
            self.http
                .get(format!("http://127.0.0.1:{}/health", self.record.port))
                .bearer_auth(&self.record.bearer)
                .send()
                .await?,
        )
        .await?;
        ensure!(
            health["epoch"] == self.record.epoch
                && health["root_id"] == self.record.root_id
                && health["build"] == self.record.build
                && health["registry"] == self.record.registry,
            "Conflicting attachment changed original owner identity"
        );
        Ok(())
    }
    pub(super) async fn stop(mut self, evidence: &Evidence) -> Result<()> {
        // Replacement queries retire previous tickets; allow the last 30-second
        // ticket and the one-second reaper to drain while our private lease remains.
        if let Some(last) = self.last_project_query {
            self.renew().await?;
            tokio::time::sleep_until(last + Duration::from_secs(32)).await;
            evidence.record(
                json!({"phase":"project-read-tickets-expired","epoch":self.record.epoch}),
            )?;
        }
        ensure!(
            self.child
                .try_wait()
                .map_err(|_| anyhow::anyhow!(
                    "Controlled owner stop-release child status unavailable"
                ))?
                .is_none(),
            "Controlled owner exited before stop-release"
        );
        self.private("/internal/lease", &json!({"id":self.lease,"release":true}))
            .await
            .map_err(|_| anyhow::anyhow!("Controlled owner stop-release request failed"))?;
        let status = tokio::time::timeout(Duration::from_secs(40), self.child.wait())
            .await
            .context("Owner did not gracefully drain after lease release")??;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let (stderr, stdout) = tokio::join!(
            tokio::time::timeout_at(deadline, self.stderr),
            self.stdout.collect(deadline, true),
        );
        let stderr = stderr
            .context("Owner stderr drain deadline")
            .and_then(|captured| captured.context("Owner stderr reader failed")?);
        if !status.success() {
            evidence.record(json!({
                "phase":"owner-stop-failed",
                "binary":self.binary.label,
                "epoch":self.record.epoch,
                "exit_code":status.code(),
                "exit_status":status.to_string(),
                "diagnostic_frame":stdout,
                "stderr_diagnostic":stderr.as_ref().ok().map(|capture| owner_stderr_diagnostic(capture, true)),
            }))?;
            anyhow::bail!("Owned owner did not exit cleanly ({status})");
        }
        let stderr = stderr?;
        evidence.record(json!({"phase":"owner-stopped","binary":self.binary.label,"epoch":self.record.epoch,"exit_code":status.code(),"stderr_bytes":stderr.total,"retained_stderr_sha256":sha(&stderr.bytes)}))?;
        Ok(())
    }
}
pub(super) fn query(id: &str, params: Value) -> Value {
    json!({"api_version":1,"command":{"id":id,"version":1},"request_id":format!("compat-query-{}", uuid::Uuid::new_v4()),"params":params})
}
pub(super) fn durable(
    scope: &str,
    key: &str,
    id: &str,
    params: Value,
    project: Option<(&str, u64)>,
) -> Value {
    let mut request = query(id, params);
    request["request_id"] = json!(key);
    request["replay_scope"] = json!(scope);
    request["idempotency_key"] = json!(key);
    if let Some((project, revision)) = project {
        request["project"] = json!({"id":project,"expected_revision":revision.to_string()});
    }
    request
}
pub(super) fn same_receipt(original: &Value, replay: &Value) -> Result<()> {
    ensure!(
        original["ok"] == true
            && replay["ok"] == true
            && original["receipt_id"].is_string()
            && original["receipt_id"] == replay["receipt_id"]
            && original["request_id"] == replay["request_id"]
            && original["result"] == replay["result"],
        "Durable replay changed original receipt/result"
    );
    Ok(())
}
pub(super) async fn cli(
    owner: &mut Owner,
    binary: &Binary,
    root: &Path,
    args: &[&str],
    evidence: &Evidence,
    label: &str,
) -> Result<(Value, i32, Captured)> {
    // Healthy native attachment precedes this gate in both packaged clients.
    // Holding it prevents an unexpected owner death from spawning a replacement.
    let _bootstrap_gate = RootLock::acquire(&root.join("runtime"))
        .map_err(|_| anyhow::anyhow!("Typed CLI runtime bootstrap guard unavailable"))?;
    let prehash_lease_age_ms = owner
        .cli_boundary(root)
        .await
        .context("Typed CLI prehash ownership boundary")?;
    binary.verify()?;
    let posthash_lease_age_ms = owner
        .cli_boundary(root)
        .await
        .context("Typed CLI posthash-before-spawn ownership boundary")?;
    let mut child = Command::new(&binary.path)
        .arg("--data-dir")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = tokio::spawn(drain(child.stdout.take().context("CLI stdout")?));
    let stderr = tokio::spawn(drain(child.stderr.take().context("CLI stderr")?));
    let status = tokio::time::timeout(Duration::from_secs(45), child.wait())
        .await
        .context("Actual typed CLI deadline")??;
    let post_cli_lease_age_ms = owner
        .cli_boundary(root)
        .await
        .context("Typed CLI post-CLI ownership boundary")?;
    let output = stdout.await??;
    let error = stderr.await??;
    ensure!(output.total <= MAX_BODY as u64, "CLI output exceeds bound");
    let code = status
        .code()
        .context("CLI must return a synchronous exit code")?;
    let value = serde_json::from_slice(&output.bytes).unwrap_or(Value::Null);
    evidence.record(json!({"phase":"cli","binary":binary.label,"command":label,"exit_code":code,"stdout_bytes":output.total,"stdout_sha256":sha(&output.bytes),"stderr_bytes":error.total,"retained_stderr_sha256":sha(&error.bytes),"receipt_id":value["receipt_id"],"error_code":value["error"]["code"],"checked_owner":{"root_id":owner.record.root_id,"epoch":owner.record.epoch,"build":owner.record.build,"registry":owner.record.registry,"port":owner.record.port,"retained_child_alive":true,"protected_record_unchanged":true,"canonical_root_unchanged":true,"runtime_bootstrap_guard_held":true},"lease_age_ms":{"prehash":prehash_lease_age_ms,"posthash":posthash_lease_age_ms,"post_cli":post_cli_lease_age_ms}}))?;
    Ok((value, code, error))
}
