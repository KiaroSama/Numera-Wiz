//! Persist intent before receiving bytes, then seal a verified managed object.
use super::*;
mod quota;
use nw_domain::ingest::{UploadInput, UploadTicket};
use tokio::io::AsyncWriteExt;
const FILE_LIMIT: u64 = 1024 * 1024 * 1024;
const ROOT_LIMIT: u64 = 4 * FILE_LIMIT;
#[derive(Clone, Serialize, Deserialize)]
struct Upload {
    id: String,
    principal: String,
    profile: Option<String>,
    display_name: String,
    expected: u64,
    expected_hash: Option<String>,
    expires: u64,
    phase: String,
    staging: String,
    sealed: Option<nw_domain::records::FileIdentity>,
}
pub struct UploadWriter {
    service: Arc<Service>,
    upload: Upload,
    file: Option<tokio::fs::File>,
    count: u64,
    hash: Sha256,
    completed: bool,
}
impl Drop for UploadWriter {
    fn drop(&mut self) {
        self.file.take();
        if !self.completed {
            self.upload.phase = "interrupted".into();
            let _ = self
                .service
                .store
                .put(&format!("upload/{}", self.upload.id), &self.upload);
            let _ = std::fs::remove_file(&self.upload.staging);
        }
    }
}
impl UploadWriter {
    pub async fn write(&mut self, chunk: &[u8]) -> Result<()> {
        if chunk.len() > 1024 * 1024
            || self.count.saturating_add(chunk.len() as u64) > self.upload.expected
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Upload frame or declared length exceeded",
            ));
        }
        let service = self.service.clone();
        let context = Context {
            principal: self.upload.principal.clone(),
            profile: self.upload.profile.clone(),
        };
        tokio::task::spawn_blocking(move || service.upload_allowed(&context))
            .await
            .map_err(|_| {
                DomainError::new("WORKER_FAILED", "Upload authorization worker failed")
            })??;
        self.file
            .as_mut()
            .ok_or_else(|| DomainError::new("INGEST_NOT_READY", "Writer is closed"))?
            .write_all(chunk)
            .await
            .map_err(files::io_error)?;
        self.count += chunk.len() as u64;
        self.hash.update(chunk);
        Ok(())
    }
    pub async fn finish(mut self) -> Result<UploadTicket> {
        if self.count != self.upload.expected {
            return Err(DomainError::new(
                "INGEST_TRUNCATED",
                "Upload did not match its declared byte length",
            ));
        }
        let digest = hex::encode(self.hash.clone().finalize());
        if self
            .upload
            .expected_hash
            .as_ref()
            .is_some_and(|hash| hash != &digest)
        {
            return Err(DomainError::new(
                "VERIFICATION_FAILED",
                "Upload digest differs from its declared digest",
            ));
        }
        self.file
            .as_mut()
            .ok_or_else(|| DomainError::new("INGEST_NOT_READY", "Writer closed"))?
            .sync_all()
            .await
            .map_err(files::io_error)?;
        self.file.take();
        // The blocking worker keeps writer custody even if the requester stops waiting.
        tokio::task::spawn_blocking(move || {
            self.upload = self.service.seal_upload(&self.upload, &digest)?;
            self.completed = true;
            if let Err(error) = std::fs::remove_file(&self.upload.staging)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(upload_id = %self.upload.id, kind = ?error.kind(),
                    "Committed upload staging cleanup remains pending");
            }
            Ok(UploadTicket {
                upload_id: self.upload.id.clone(),
                expected_bytes: self.upload.expected.to_string(),
                expires_at: self.upload.expires.to_string(),
            })
        })
        .await
        .map_err(|_| DomainError::new("WORKER_FAILED", "Upload seal worker failed"))?
    }
}
impl Service {
    fn upload_allowed(&self, context: &Context) -> Result<()> {
        if let Some(profile) = self.policy(context)?
            && (!profile.allows_command("assets.register") || profile.mode != ProfileMode::Operate)
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Intake requires asset registration authority",
            ));
        }
        Ok(())
    }
    pub fn create_upload(&self, context: &Context, input: UploadInput) -> Result<UploadTicket> {
        let _admission = self.ordinary_admission()?;
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        self.upload_allowed(context)?;
        let expected = input.bytes.parse::<u64>().map_err(|_| {
            DomainError::new(
                "VALIDATION_ERROR",
                "Upload bytes must be a canonical decimal string",
            )
        })?;
        if expected == 0
            || expected > FILE_LIMIT
            || expected.to_string() != input.bytes
            || input.display_name.is_empty()
            || input.display_name.len() > 255
            || input.display_name.chars().any(char::is_control)
            || input.sha256.as_ref().is_some_and(|hash| {
                hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Invalid filename, digest or declared upload length (maximum 1 GiB)",
            ));
        }
        self.recover_uploads()?;
        let now = self.clock.now()?;
        let mut active = 0;
        let mut count = 0;
        let mut promises = std::collections::BTreeMap::new();
        let assets = nw_platform::security::private_directory(&self.root.join("assets"))?;
        let staging = nw_platform::security::private_directory(&self.root.join("ingest"))?;
        for (key, upload) in self.store.rows::<Upload>("upload/", 10000)? {
            if upload.expires <= now && upload.phase != "receiving" {
                // Remaining disk entries are accounted independently. Expiring
                // a row is not authority to remove its current staging name.
                self.store.remove(&key)?;
                continue;
            }
            count += 1;
            if matches!(upload.phase.as_str(), "reserved" | "receiving") {
                active += 1;
                let id = Uuid::parse_str(&upload.id).map_err(|_| {
                    DomainError::new("INVALID_RECORD", "Active upload has an invalid staging ID")
                })?;
                let path = staging.join(format!("{id}.part"));
                if path != Path::new(&upload.staging)
                    || promises.insert(path, upload.expected).is_some()
                {
                    return Err(DomainError::new(
                        "INVALID_RECORD",
                        "Active upload has an invalid or repeated staging path",
                    ));
                }
            }
        }
        if active >= 8
            || count >= 128
            || quota::charged_bytes(&assets, &staging, &promises)?.saturating_add(expected)
                > ROOT_LIMIT
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Intake count or 4 GiB managed storage quota reached",
            ));
        }
        let id = Uuid::new_v4().to_string();
        let upload = Upload {
            id: id.clone(),
            principal: context.principal.clone(),
            profile: context.profile.clone(),
            display_name: input.display_name,
            expected,
            expected_hash: input.sha256.map(|hash| hash.to_ascii_lowercase()),
            expires: now + 3600,
            phase: "reserved".into(),
            staging: files::path_text(&staging.join(format!("{id}.part")))?,
            sealed: None,
        };
        self.store.put(&named("upload", &id)?, &upload)?;
        Ok(UploadTicket {
            upload_id: id,
            expected_bytes: expected.to_string(),
            expires_at: upload.expires.to_string(),
        })
    }
    pub fn begin_upload(self: &Arc<Self>, context: &Context, id: &str) -> Result<UploadWriter> {
        let _admission = self.ordinary_admission()?;
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        self.upload_allowed(context)?;
        self.recover_uploads()?;
        let key = named("upload", id)?;
        let mut upload: Upload = self
            .store
            .get(&key)?
            .ok_or_else(|| DomainError::new("INGEST_NOT_FOUND", "Intake handle does not exist"))?;
        if upload.principal != context.principal
            || upload.expires <= self.clock.now()?
            || upload.phase != "reserved"
        {
            return Err(DomainError::new(
                "INGEST_NOT_READY",
                "Intake is expired, consumed or belongs to another principal",
            ));
        }
        upload.phase = "receiving".into();
        self.store.put(&key, &upload)?;
        nw_platform::security::write_private(Path::new(&upload.staging), &[], false)?;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&upload.staging)
            .map_err(files::io_error)?;
        Ok(UploadWriter {
            service: self.clone(),
            upload,
            file: Some(tokio::fs::File::from_std(file)),
            count: 0,
            hash: Sha256::new(),
            completed: false,
        })
    }
    fn seal_upload(&self, upload: &Upload, digest: &str) -> Result<Upload> {
        let _admission = self.ordinary_admission()?;
        let context = Context {
            principal: upload.principal.clone(),
            profile: upload.profile.clone(),
        };
        self.upload_allowed(&context)?;
        let extension = Path::new(&upload.display_name)
            .extension()
            .and_then(|value| value.to_str())
            .filter(|value| {
                value.len() <= 12 && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
            .unwrap_or("bin")
            .to_ascii_lowercase();
        let output = self
            .root
            .join("assets")
            .join(format!("{digest}.{extension}"));
        match std::fs::hard_link(&upload.staging, &output) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(files::io_error(error)),
        }
        let identity = files::identity(&output, &CancellationToken::new())?;
        if identity.bytes != upload.expected.to_string() || identity.sha256 != digest {
            return Err(DomainError::new(
                "VERIFICATION_FAILED",
                "Managed object differs from the verified intake",
            ));
        }
        #[cfg(unix)]
        std::fs::File::open(self.root.join("assets"))
            .and_then(|file| file.sync_all())
            .map_err(files::io_error)?;
        let mut ready = upload.clone();
        ready.phase = "ready".into();
        ready.sealed = Some(identity);
        self.store.put(&named("upload", &ready.id)?, &ready)?;
        Ok(ready)
    }
    pub(super) fn managed_read(&self, context: &Context, path: &Path) -> Result<()> {
        if let Some(profile) = self.policy(context)?
            && (profile.mode != ProfileMode::Operate || !profile.owned_object_access)
        {
            return Err(DomainError::object_not_found());
        }
        let text = files::path_text(path)?;
        let key = format!(
            "managed-read/{}/{}",
            hex::encode(Sha256::digest(text.as_bytes())),
            context.principal
        );
        if self.store.get::<bool>(&key)? == Some(true) {
            return Ok(());
        }
        for upload in self.store.list::<Upload>("upload/", 128)? {
            if upload.principal == context.principal
                && upload.phase == "ready"
                && upload.expires > self.clock.now()?
                && upload
                    .sealed
                    .as_ref()
                    .is_some_and(|identity| identity.path == text)
            {
                return Ok(());
            }
        }
        Err(DomainError::new(
            "PERMISSION_DENIED",
            "A managed filename is not an asset-read capability for this principal",
        ))
    }
    pub(super) fn resolve_upload(&self, context: &Context, id: &str) -> Result<(PathBuf, String)> {
        let (identity, display_name) = self.resolve_upload_reference(context, id)?;
        files::revalidate(&identity, &CancellationToken::new())?;
        Ok((PathBuf::from(identity.path), display_name))
    }
    pub(super) fn resolve_upload_reference(
        &self,
        context: &Context,
        id: &str,
    ) -> Result<(nw_domain::records::FileIdentity, String)> {
        self.upload_allowed(context)?;
        let upload: Upload = self
            .store
            .get(&named("upload", id)?)?
            .ok_or_else(|| DomainError::new("INGEST_NOT_FOUND", "Intake handle does not exist"))?;
        if upload.principal != context.principal
            || upload.expires <= self.clock.now()?
            || upload.phase != "ready"
        {
            return Err(DomainError::new(
                "INGEST_NOT_READY",
                "Only this principal's verified, unexpired intake can be registered",
            ));
        }
        let identity = upload
            .sealed
            .ok_or_else(|| DomainError::new("INGEST_NOT_READY", "Intake is not sealed"))?;
        Ok((identity, upload.display_name))
    }
    // Startup and intake call this under the mutation lock before a writer can start.
    pub(super) fn recover_uploads(&self) -> Result<()> {
        if self.uploads_recovered.load(Ordering::Acquire) {
            return Ok(());
        }
        for (key, mut upload) in self.store.rows::<Upload>("upload/", 10000)? {
            if upload.phase == "receiving" || upload.expires <= self.clock.now()? {
                let _ = std::fs::remove_file(&upload.staging);
                upload.phase = "interrupted".into();
                self.store.put(&key, &upload)?;
            }
        }
        self.uploads_recovered.store(true, Ordering::Release);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn finish_keeps_the_ready_upload(
        service: &Arc<Service>,
        browser: &Context,
        detach: bool,
    ) {
        let bytes: &[u8] = if detach {
            b"detached upload seal"
        } else {
            b"committed upload cleanup"
        };
        let digest = hex::encode(Sha256::digest(bytes));
        let ticket = service
            .create_upload(
                browser,
                UploadInput {
                    display_name: "upload-custody.mkv".into(),
                    bytes: bytes.len().to_string(),
                    sha256: Some(digest.clone()),
                },
            )
            .unwrap();
        let mut writer = service.begin_upload(browser, &ticket.upload_id).unwrap();
        let staging = PathBuf::from(&writer.upload.staging);
        let managed = service.root.join("assets").join(format!("{digest}.mkv"));
        writer.write(bytes).await.unwrap();

        let (held, holding) = tokio::sync::oneshot::channel();
        let (unblock, blocked) = std::sync::mpsc::channel();
        let blocker = service.clone();
        let store_writer = tokio::task::spawn_blocking(move || {
            blocker
                .store
                .issue_scope_with_clock("upload-seal-fixture", || {
                    held.send(()).unwrap();
                    blocked.recv_timeout(Duration::from_secs(20)).unwrap();
                    blocker.clock.now()
                })
        });
        tokio::time::timeout(Duration::from_secs(8), holding)
            .await
            .unwrap()
            .unwrap();
        let mut finish = Box::pin(writer.finish());
        let link_ready = tokio::time::timeout(Duration::from_secs(8), async {
            while !managed.is_file() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        tokio::select! {
            _ = &mut finish => panic!("The upload finished before the real store writer released"),
            observed = link_ready => observed.unwrap(),
        }
        let key = named("upload", &ticket.upload_id).unwrap();
        assert_eq!(
            service.store.get::<Upload>(&key).unwrap().unwrap().phase,
            "receiving"
        );
        assert_eq!(std::fs::read(&managed).unwrap().as_slice(), bytes);

        if detach {
            let mut dropped = tokio::task::spawn_blocking(move || drop(finish));
            let during_commit = tokio::time::timeout(Duration::from_secs(3), &mut dropped).await;
            // Release before asserting so a failing implementation cannot strand the writer.
            unblock.send(()).unwrap();
            tokio::time::timeout(Duration::from_secs(8), store_writer)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            if during_commit.is_err() {
                tokio::time::timeout(Duration::from_secs(8), dropped)
                    .await
                    .unwrap()
                    .unwrap();
            }
            assert!(
                matches!(during_commit, Ok(Ok(()))),
                "The caller retained writer custody"
            );
            tokio::time::timeout(Duration::from_secs(8), async {
                while staging.exists()
                    || service.store.get::<Upload>(&key).unwrap().unwrap().phase != "ready"
                {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
        } else {
            // The linked object is already intact. Occupy only the old staging name.
            std::fs::remove_file(&staging).unwrap();
            std::fs::create_dir(&staging).unwrap();
            unblock.send(()).unwrap();
            tokio::time::timeout(Duration::from_secs(8), store_writer)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let confirmed = tokio::time::timeout(Duration::from_secs(8), finish)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(confirmed.upload_id, ticket.upload_id);
            assert!(staging.is_dir());
            assert_eq!(
                service.store.get::<Upload>(&key).unwrap().unwrap().staging,
                files::path_text(&staging).unwrap()
            );
            std::fs::remove_dir(&staging).unwrap();
        }
        let (retained, _) = service.resolve_upload(browser, &ticket.upload_id).unwrap();
        assert_eq!(std::fs::read(retained).unwrap().as_slice(), bytes);
    }

    #[tokio::test]
    async fn streamed_intake_is_principal_scoped_and_only_exact_bytes_become_ready() {
        let root = tempfile::tempdir().unwrap();
        let service = Service::open_runtime(root.path().to_owned(), None, false, true)
            .await
            .unwrap();
        let owner = service.owner();
        let browser = service.profile_context("browser").unwrap();
        let agent = service.profile_context("agent").unwrap();
        let input = UploadInput {
            display_name: "../../label.mkv".into(),
            bytes: "6".into(),
            sha256: Some(hex::encode(Sha256::digest(b"abcdef"))),
        };
        let interrupted = Uuid::new_v4().to_string();
        let interrupted_key = named("upload", &interrupted).unwrap();
        let ingest =
            nw_platform::security::private_directory(&service.root.join("ingest")).unwrap();
        let part = ingest.join(format!("{interrupted}.part"));
        std::fs::write(&part, b"abc").unwrap();
        service
            .store
            .put(
                &interrupted_key,
                &Upload {
                    id: interrupted,
                    principal: browser.principal.clone(),
                    profile: browser.profile.clone(),
                    display_name: input.display_name.clone(),
                    expected: 6,
                    expected_hash: input.sha256.clone(),
                    expires: service.clock.now().unwrap() + 3600,
                    phase: "receiving".into(),
                    staging: files::path_text(&part).unwrap(),
                    sealed: None,
                },
            )
            .unwrap();
        assert!(service.create_upload(&agent, input.clone()).is_err());
        assert!(part.is_file());
        let ticket = service.create_upload(&browser, input.clone()).unwrap();
        assert!(!part.exists());
        assert_eq!(
            service
                .store
                .get::<Upload>(&interrupted_key)
                .unwrap()
                .unwrap()
                .phase,
            "interrupted"
        );
        assert!(service.begin_upload(&owner, &ticket.upload_id).is_err());
        let mut writer = service.begin_upload(&browser, &ticket.upload_id).unwrap();
        writer.write(b"abc").await.unwrap();
        service.dispatcher_ready.store(true, Ordering::Release);
        let recovering = service.clone();
        assert!(
            !tokio::task::spawn_blocking(move || recovering.resume_dispatcher())
                .await
                .unwrap()
                .unwrap()
        );
        writer.write(b"def").await.unwrap();
        writer.finish().await.unwrap();
        let (path, label) = service.resolve_upload(&browser, &ticket.upload_id).unwrap();
        assert_eq!(label, "../../label.mkv");
        assert!(path.starts_with(std::fs::canonicalize(root.path().join("assets")).unwrap()));
        assert_eq!(std::fs::read(&path).unwrap(), b"abcdef");
        assert!(service.resolve_upload(&owner, &ticket.upload_id).is_err());
        assert!(service.managed_read(&browser, &path).is_ok());
        assert!(service.managed_read(&agent, &path).is_err());
        assert!(service.begin_upload(&browser, &ticket.upload_id).is_err());
        quota::exercise_intake_quota(&service, &browser, &ticket, &input, &path).await;
        finish_keeps_the_ready_upload(&service, &browser, true).await;
        finish_keeps_the_ready_upload(&service, &browser, false).await;
        let truncated = service.create_upload(&browser, input.clone()).unwrap();
        let mut writer = service
            .begin_upload(&browser, &truncated.upload_id)
            .unwrap();
        writer.write(b"abc").await.unwrap();
        assert!(writer.finish().await.is_err());
        assert!(
            service
                .resolve_upload(&browser, &truncated.upload_id)
                .is_err()
        );
        let wrong = service.create_upload(&browser, input).unwrap();
        let mut writer = service.begin_upload(&browser, &wrong.upload_id).unwrap();
        writer.write(b"abcdeg").await.unwrap();
        assert!(writer.finish().await.is_err());
        assert!(service.resolve_upload(&browser, &wrong.upload_id).is_err());

        // Native folder intake retains rejected media instead of silently dropping it.
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("folder-source");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::create_dir_all(source.join("excluded")).unwrap();
        std::fs::write(source.join("z-invalid.MKV"), b"not admitted media").unwrap();
        std::fs::write(source.join("nested").join("notes.txt"), b"companion").unwrap();
        std::fs::write(source.join("excluded").join("hidden.mkv"), b"not scanned").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(source.join("nested"), source.join("link")).unwrap();
        let scope = service
            .store
            .issue_scope(&owner.principal, service.clock.now().unwrap())
            .unwrap();
        let mut request = Request::query(
            "assets.register_folder",
            json!({
                "path":source,"recursive":true,"exclude_relative":["excluded"],
                "companion_policy":"inventory"
            }),
        );
        request.replay_scope = Some(scope);
        request.idempotency_key = Some("folder-intake".into());
        let busy = service
            .batch_preflights
            .clone()
            .acquire_many_owned(2)
            .await
            .unwrap();
        let limited = service.dispatch(owner.clone(), request.clone()).await;
        assert_eq!(limited.error.unwrap().code, "RESOURCE_LIMIT");
        assert!(limited.receipt_id.is_none());
        drop(busy);
        // The unchanged request can be accepted after transient resource pressure.
        let registered = service.dispatch(owner.clone(), request.clone()).await;
        assert!(registered.ok, "{:?}", registered.error);
        let snapshot = registered.result.clone().unwrap();
        assert_eq!(snapshot["complete"], true);
        let entries = snapshot["entries"].as_array().unwrap();
        let names = entries
            .iter()
            .map(|entry| entry["relative_path"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
        let media = entries
            .iter()
            .find(|entry| entry["relative_path"] == "z-invalid.MKV")
            .unwrap();
        assert_eq!(media["outcome"], "probe_failed");
        assert_eq!(media["error"]["code"], "COMPONENT_UNAVAILABLE");
        let companion = entries
            .iter()
            .find(|entry| entry["relative_path"] == "nested/notes.txt")
            .unwrap();
        assert_eq!(companion["outcome"], "companion_inventoried");
        assert_eq!(
            companion["identity"]["sha256"],
            hex::encode(Sha256::digest(b"companion"))
        );
        assert!(entries.iter().any(|entry| entry["relative_path"] == "excluded" && entry["outcome"] == "excluded"));
        assert!(!names.iter().any(|name| name.contains("hidden.mkv")));
        #[cfg(unix)]
        assert!(entries.iter().any(
            |entry| entry["relative_path"] == "link" && entry["error"]["code"] == "PATH_DENIED"
        ));
        assert_eq!(
            service
                .dispatch(owner.clone(), request.clone())
                .await
                .receipt_id,
            registered.receipt_id
        );
        let inspected = service
            .dispatch(
                owner.clone(),
                Request::query("assets.folder_inspect", json!({"id":snapshot["id"]})),
            )
            .await;
        assert_eq!(inspected.result, Some(snapshot.clone()));
        let denied = service
            .dispatch(
                browser.clone(),
                Request::query("assets.folder_inspect", json!({"id":snapshot["id"]})),
            )
            .await;
        assert_eq!(denied.error.unwrap().code, "OBJECT_NOT_FOUND");
        std::fs::write(
            source.join("nested").join("notes.txt"),
            b"changed after intake",
        )
        .unwrap();
        let inspected = service
            .dispatch(
                owner.clone(),
                Request::query("assets.folder_inspect", json!({"id":snapshot["id"]})),
            )
            .await;
        assert_eq!(inspected.result, Some(snapshot));

        let mut browser_request = Request::query("assets.register_folder", request.params.clone());
        browser_request.replay_scope = Some(
            service
                .store
                .issue_scope(&browser.principal, service.clock.now().unwrap())
                .unwrap(),
        );
        browser_request.idempotency_key = Some("browser-folder".into());
        let denied = service
            .dispatch(browser.clone(), browser_request.clone())
            .await;
        assert_eq!(denied.error.unwrap().code, "PATH_DENIED");
        let mut profile: AccessProfile = service.store.get("profile/browser").unwrap().unwrap();
        profile
            .read_roots
            .push(files::path_text(&std::fs::canonicalize(&source).unwrap()).unwrap());
        profile.revision += 1;
        service.store.put("profile/browser", &profile).unwrap();
        let browser_registered = service
            .dispatch(browser.clone(), browser_request.clone())
            .await;
        assert!(browser_registered.ok, "{:?}", browser_registered.error);
        let browser_snapshot = browser_registered.result.clone().unwrap();
        assert!(
            browser_snapshot["entries"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|entry| entry["error"].is_object())
                .all(|entry| entry["error"]["message"].is_null())
        );
        profile.owned_object_access = false;
        profile.revision += 1;
        service.store.put("profile/browser", &profile).unwrap();
        let inspect = Request::query(
            "assets.folder_inspect",
            json!({"id":browser_snapshot["id"]}),
        );
        let denied = service.dispatch(browser.clone(), inspect.clone()).await;
        assert_eq!(denied.error.unwrap().code, "OBJECT_NOT_FOUND");
        profile.owned_object_access = true;
        profile.read_roots.clear();
        profile.revision += 1;
        service.store.put("profile/browser", &profile).unwrap();
        let denied = service.dispatch(browser.clone(), inspect).await;
        assert_eq!(denied.error.unwrap().code, "PATH_DENIED");
        let restricted = service.dispatch(browser, browser_request).await;
        assert_eq!(restricted.receipt_id, browser_registered.receipt_id);
        assert_eq!(restricted.error.unwrap().code, "RECEIPT_RESULT_RESTRICTED");

        // Exactly the manifest limit is complete; a further candidate makes omission explicit.
        let boundary = folder.path().join("boundary");
        std::fs::create_dir(&boundary).unwrap();
        for index in 0..nw_domain::ingest::MAX_FOLDER_ENTRIES {
            std::fs::write(
                boundary.join(format!("{index:02}.txt")),
                b"excluded companion",
            )
            .unwrap();
        }
        request.params = json!({"path":boundary,"recursive":true,"exclude_relative":[],"companion_policy":"exclude"});
        request.idempotency_key = Some("folder-exact-limit".into());
        let exact = service.dispatch(owner.clone(), request.clone()).await;
        assert!(exact.ok, "{:?}", exact.error);
        assert_eq!(exact.result.as_ref().unwrap()["complete"], true);
        assert_eq!(
            exact.result.as_ref().unwrap()["entries"]
                .as_array()
                .unwrap()
                .len(),
            nw_domain::ingest::MAX_FOLDER_ENTRIES
        );
        std::fs::write(boundary.join("extra.txt"), b"not silently omitted").unwrap();
        request.idempotency_key = Some("folder-over-limit".into());
        let incomplete = service.dispatch(owner, request).await;
        assert!(incomplete.ok, "{:?}", incomplete.error);
        let incomplete = incomplete.result.unwrap();
        assert_eq!(incomplete["complete"], false);
        assert_eq!(incomplete["scan_error"]["code"], "RESOURCE_LIMIT");
        assert_eq!(
            incomplete["entries"].as_array().unwrap().len(),
            nw_domain::ingest::MAX_FOLDER_ENTRIES
        );
    }
}
