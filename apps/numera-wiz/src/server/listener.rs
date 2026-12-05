//! Public sessions own their listener independently of background/private work.
use super::*;
#[cfg(test)]
mod launcher_startup;
pub(super) struct PublicListener {
    pub id: uuid::Uuid,
    pub port: u16,
    pub stop: CancellationToken,
    pub last_used: Arc<SyncMutex<Instant>>,
}
#[derive(Clone)]
pub(super) struct PublicRoute(pub bool);
impl Owner {
    async fn reap_public(
        &self,
        leases: &tokio::sync::MutexGuard<'_, HashMap<String, Lease>>,
    ) -> anyhow::Result<()> {
        // A credential worker can hold the listener lock while storage settles.
        // Keep the shared admission lock available and retry on the next monitor sample.
        let Ok(mut active) = self.public.try_lock() else {
            return Ok(());
        };
        if let Some(listener) = active.as_ref()
            && idle_elapsed(
                &listener.last_used,
                Instant::now(),
                self.public_active.load(Ordering::Acquire) != 0
                    || leases.values().any(|lease| {
                        lease.public && lease.listener_id.is_none_or(|id| id == listener.id)
                    }),
            )
        {
            let listener = active.take().expect("selected listener");
            listener.stop.cancel();
            self.service
                .advance_origin(&format!("http://127.0.0.1:{}", listener.port))?;
            self.pairing.lock().await.clear();
            tracing::info!(
                port = listener.port,
                "Public listener drained independently of private owner work"
            );
        }
        Ok(())
    }
    pub(super) async fn monitor(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let mut leases = self.leases.lock().await;
            leases.retain(|_, lease| {
                lease.expires > Instant::now()
                    && self
                        .service
                        .client_lease_allowed(&Context {
                            principal: lease.principal.clone(),
                            profile: lease.profile.clone(),
                        })
                        .is_ok()
            });
            // Admission takes this same lease guard before observing listener shutdown.
            if let Err(error) = self.reap_public(&leases).await {
                tracing::error!(%error,"Public listener drain failed");
                self.stop.cancel();
                break;
            }
            // A completed command publishes its idle timestamp before leaving the active count.
            let busy = self.service.busy()
                || self.active.load(Ordering::Acquire) != 0
                || !leases.is_empty();
            if self.idle_grace_elapsed(Instant::now(), busy) {
                self.stop.cancel();
                break;
            }
        }
    }

    pub(super) fn idle_grace_elapsed(&self, now: Instant, busy: bool) -> bool {
        idle_elapsed(&self.idle_since, now, busy)
    }
}

fn idle_elapsed(last_used: &SyncMutex<Instant>, now: Instant, busy: bool) -> bool {
    let mut last = last_used
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if busy {
        *last = (*last).max(now);
    }
    now.saturating_duration_since(*last) >= Duration::from_secs(15)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use tokio::io::AsyncWriteExt;

    const EXISTING_TOKEN_FILE: &[u8] = b"existing private file";

    enum LauncherReplyFault {
        HideAcknowledgement,
        OccupyTokenFile(PathBuf),
    }

    async fn fault_after_issuance(
        State(fault): State<Arc<SyncMutex<Option<LauncherReplyFault>>>>,
        request: Request,
        next: Next,
    ) -> Response {
        let issues_token = request.uri().path() == "/internal/credential";
        let response = next.run(request).await;
        if issues_token && response.status().is_success() {
            match fault.lock().unwrap().take() {
                Some(LauncherReplyFault::HideAcknowledgement) => {
                    return failure(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "TRANSPORT_ERROR",
                        "Fixture withheld the accepted reply",
                    );
                }
                Some(LauncherReplyFault::OccupyTokenFile(path)) => {
                    nw_platform::security::write_private(&path, EXISTING_TOKEN_FILE, false)
                        .unwrap();
                }
                None => {}
            }
        }
        response
    }

    async fn observe_lease_conflict(
        State(conflict): State<Arc<tokio::sync::Notify>>,
        request: Request,
        next: Next,
    ) -> Response {
        let lease = request.uri().path() == "/internal/lease";
        let response = next.run(request).await;
        if lease && response.status() == StatusCode::CONFLICT {
            conflict.notify_one();
        }
        response
    }

    async fn refuse_fixture_pairing(
        State(refuse): State<Arc<AtomicBool>>,
        request: Request,
        next: Next,
    ) -> Response {
        if request.uri().path() == "/internal/pair" && refuse.swap(false, Ordering::AcqRel) {
            return failure(
                StatusCode::CONFLICT,
                "BROWSER_PAIRING_UNAVAILABLE",
                "Fixture refused browser pairing",
            );
        }
        next.run(request).await
    }

    async fn launcher_pairing_failure(
        owner: &Owner,
        refuse: &AtomicBool,
        public_port: u16,
        data: &std::path::Path,
    ) {
        let client = || {
            crate::client::NativeClient::for_test_owner(owner.record.clone(), None, false).unwrap()
        };
        let bound = Duration::from_secs(10);
        refuse.store(true, Ordering::Release);
        let error = tokio::time::timeout(
            bound,
            serve_browser_until(
                client(),
                public_port,
                None,
                "browser".into(),
                true,
                std::future::pending::<()>(),
            ),
        )
        .await
        .unwrap()
        .unwrap_err()
        .downcast::<nw_domain::DomainError>()
        .unwrap();
        assert_eq!(error.code, "BROWSER_PAIRING_UNAVAILABLE");
        assert!(owner.leases.lock().await.is_empty());
        assert!(!refuse.load(Ordering::Acquire));

        let token_directory = nw_platform::security::private_directory(&data.join("paired setup"))
            .expect("Create the launcher fixture's protected token directory");
        let target = token_directory.join("access.token");
        let origin = format!("http://127.0.0.1:{public_port}");
        refuse.store(true, Ordering::Release);
        tokio::time::timeout(
            bound,
            serve_browser_until(
                client(),
                public_port,
                Some(target.clone()),
                "browser".into(),
                true,
                async {
                    loop {
                        if owner.leases.lock().await.values().any(|lease| {
                            lease.public && lease.launcher_phase == Some(LauncherPhase::Ready)
                        }) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    assert!(!refuse.load(Ordering::Acquire));
                    let bytes = nw_platform::security::read_private(&target, 128).unwrap();
                    let bearer = std::str::from_utf8(&bytes).unwrap();
                    assert!(
                        owner
                            .service
                            .authenticate_at(bearer, Some(&origin), false)
                            .is_ok()
                    );
                },
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(target.is_file());
        assert!(owner.leases.lock().await.is_empty());
    }

    async fn verify_expired_credential(owner: &Arc<Owner>, port: u16) {
        let rows = || {
            owner
                .service
                .store
                .rows::<Value>("credential/", 10000)
                .unwrap()
        };
        let before = rows();
        let public = owner.public.lock().await;
        let permit = owner.slots.clone().try_acquire_owned().unwrap();
        let bound = Duration::from_secs(5);
        let work = http_routes::admit_work(
            owner,
            &owner.stop,
            permit,
            true,
            tokio::time::Instant::now() + bound,
        )
        .await
        .ok()
        .unwrap();
        let issued = http_routes::credential(
            State(owner.clone()),
            axum::Extension(Arc::new(work)),
            axum::Extension(tokio::time::Instant::now()),
            Json(nw_domain::access::CredentialInput {
                profile: "browser".into(),
                port: Some(port),
                expected_principal: None,
            }),
        );
        tokio::pin!(issued);
        std::future::poll_fn(|cx| {
            assert!(std::future::Future::poll(issued.as_mut(), cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        drop(public);
        let response = tokio::time::timeout(bound, issued).await.unwrap();
        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
        let payload = axum::body::to_bytes(response.into_body(), 512)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&payload).unwrap()["error"]["code"],
            "REQUEST_TIMEOUT"
        );
        assert_eq!(rows(), before);
    }

    async fn launcher_token_failures(
        owner: &Owner,
        fault: &SyncMutex<Option<LauncherReplyFault>>,
        public_port: u16,
        root: &std::path::Path,
        original_bearer: &str,
    ) {
        let origin = format!("http://127.0.0.1:{public_port}");
        let path = root.join("launcher collision").join("access.token");
        let read_credentials = || {
            owner
                .service
                .store
                .rows::<Value>("credential/", 10000)
                .unwrap()
        };
        let launch = async || {
            let client =
                crate::client::NativeClient::for_test_owner(owner.record.clone(), None, false)
                    .unwrap();
            tokio::time::timeout(
                Duration::from_secs(10),
                crate::server::serve(client, public_port, path.clone(), "browser".into()),
            )
            .await
            .unwrap()
            .unwrap_err()
            .downcast::<nw_domain::DomainError>()
            .unwrap()
        };

        let before = read_credentials();
        *fault.lock().unwrap() = Some(LauncherReplyFault::HideAcknowledgement);
        let error = launch().await;
        assert_eq!(error.code, "TRANSPORT_ERROR");
        assert_eq!(
            error.message,
            "Credential issuance could not be confirmed after one owner request"
        );
        assert!(!path.exists());
        assert!(fault.lock().unwrap().is_none());
        let original = read_credentials();
        assert_eq!(original.len(), before.len() + 1);
        assert!(
            owner
                .leases
                .lock()
                .await
                .values()
                .all(|lease| !lease.public)
        );

        // The fixture inserts the file only after the actual owner issues the bearer.
        *fault.lock().unwrap() = Some(LauncherReplyFault::OccupyTokenFile(path.clone()));
        let error = launch().await;
        assert_eq!(error.code, "CREDENTIAL_DELIVERY_FAILED");
        assert_eq!(
            error.message,
            "Token file publication failed; the issued token was revoked"
        );
        assert_eq!(
            nw_platform::security::read_private(&path, 128).unwrap(),
            EXISTING_TOKEN_FILE
        );
        assert!(fault.lock().unwrap().is_none());
        let after = read_credentials();
        assert_eq!(after.len(), original.len() + 1);
        let (_, added) = after
            .iter()
            .find(|(id, _)| original.iter().all(|(previous, _)| previous != id))
            .unwrap();
        assert_eq!(added["origin"], origin);
        assert_eq!(added["revoked"], true);
        assert!(
            owner
                .service
                .authenticate_at(original_bearer, Some(&origin), false)
                .is_ok()
        );
        assert!(
            owner
                .leases
                .lock()
                .await
                .values()
                .all(|lease| !lease.public)
        );

        assert_eq!(launch().await.code, "OUTPUT_COLLISION");
        assert_eq!(read_credentials(), after);
        assert!(
            owner
                .leases
                .lock()
                .await
                .values()
                .all(|lease| !lease.public)
        );
    }

    async fn reap(owner: &Owner) {
        let leases = owner.leases.lock().await;
        owner.reap_public(&leases).await.unwrap();
    }

    async fn verify_admission_deadline(owner: &Owner) {
        let lease_guard = owner.leases.lock().await;
        let slots = owner.slots.available_permits();
        let permit = owner.slots.clone().try_acquire_owned().unwrap();
        let response = http_routes::admit_work(
            owner,
            &owner.stop,
            permit,
            true,
            tokio::time::Instant::now(),
        )
        .await
        .err()
        .expect("Held lease admission must time out");
        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
        assert_eq!(owner.active.load(Ordering::Acquire), 0);
        assert_eq!(owner.public_active.load(Ordering::Acquire), 0);
        assert_eq!(owner.slots.available_permits(), slots);
        drop(lease_guard);
        let bytes = axum::body::to_bytes((*response).into_body(), 512)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["error"]["code"],
            "REQUEST_TIMEOUT"
        );
    }

    async fn wait_for_public_work(owner: &Owner, expected: usize) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while owner.public_active.load(Ordering::Acquire) != expected {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn private_editor_lease_does_not_keep_a_public_listener_or_its_old_tokens_live() {
        let root = tempfile::tempdir().unwrap();
        let data = std::fs::canonicalize(root.path()).unwrap();
        let service = Service::open(data.clone(), None).await.unwrap();
        let private = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let private_port = private.local_addr().unwrap().port();
        let public = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let public_port = public.local_addr().unwrap().port();
        let origin = format!("http://127.0.0.1:{public_port}");
        let owner = Arc::new(Owner {
            record: OwnerRecord {
                canonical_root: nw_platform::files::path_text(&data).unwrap(),
                root_id: service.store.root_id().into(),
                epoch: service.epoch.clone(),
                build: "test".into(),
                registry: registry_fingerprint(),
                port: private_port,
                bearer: "private-test".into(),
            },
            service: service.clone(),
            leases: Mutex::new(HashMap::new()),
            public: Mutex::new(None),
            public_active: Arc::new(AtomicUsize::new(0)),
            stop: CancellationToken::new(),
            active: Arc::new(AtomicUsize::new(0)),
            idle_since: SyncMutex::new(Instant::now()),
            slots: Arc::new(Semaphore::new(32)),
            pairing: Mutex::new(HashMap::new()),
        });
        verify_admission_deadline(&owner).await;
        let runtime = nw_platform::security::private_directory(&data.join("runtime")).unwrap();
        nw_platform::security::write_private(
            &runtime.join("owner.json"),
            &serde_json::to_vec(&owner.record).unwrap(),
            false,
        )
        .unwrap();
        let issuance_fault = Arc::new(SyncMutex::new(None));
        let lease_conflict = Arc::new(tokio::sync::Notify::new());
        let refuse_pairing = Arc::new(AtomicBool::new(false));
        let private_routes = router(owner.clone(), private_port, owner.stop.clone(), None)
            .layer(middleware::from_fn_with_state(
                issuance_fault.clone(),
                fault_after_issuance,
            ))
            .layer(middleware::from_fn_with_state(
                lease_conflict.clone(),
                observe_lease_conflict,
            ))
            .layer(middleware::from_fn_with_state(
                refuse_pairing.clone(),
                refuse_fixture_pairing,
            ));
        let task = tokio::spawn(async move {
            axum::serve(private, private_routes).await.unwrap();
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let request = |route: &str| {
            client
                .post(format!("http://127.0.0.1:{private_port}/{route}"))
                .bearer_auth(&owner.record.bearer)
        };
        let editor = uuid::Uuid::new_v4();
        let launcher = uuid::Uuid::new_v4();
        let renewal = |id| {
            request("internal/lease").json(&json!({
                "id":launcher, "public":true, "listener_id":id
            }))
        };
        let issue = || {
            request("internal/credential").json(&json!({"profile":"browser", "port":public_port}))
        };
        let publish = || request("internal/public").json(&json!({"port":public_port}));
        let in_use = publish().send().await.unwrap();
        assert_eq!(in_use.status(), StatusCode::CONFLICT);
        assert_eq!(
            in_use.json::<Value>().await.unwrap()["error"]["code"],
            "PORT_IN_USE"
        );
        let (listener_id, stop, clock) = {
            let mut active = owner.public.lock().await;
            let response = http_routes::start_bound_public_listener(
                owner.clone(),
                &mut active,
                public,
                public_port,
            );
            assert_eq!(response.status(), StatusCode::OK);
            let listener = active.as_ref().unwrap();
            (
                listener.id,
                listener.stop.clone(),
                listener.last_used.clone(),
            )
        };
        launcher_startup::exercise(&owner, &client, listener_id).await;
        launcher_startup::prime(&owner, &client, launcher, listener_id).await;
        let prior_expiry = owner.leases.lock().await[&launcher.to_string()].expires;
        let held_public = owner.public.lock().await;
        tokio::time::timeout(Duration::from_secs(5), reap(&owner))
            .await
            .expect("The idle monitor must not wait for a busy public listener lock");
        let busy = renewal(listener_id).send().await.unwrap();
        assert_eq!(busy.status(), StatusCode::CONFLICT);
        assert_eq!(
            busy.json::<Value>().await.unwrap()["error"]["code"],
            PUBLIC_LISTENER_BUSY
        );
        lease_conflict.notified().await;
        let launcher_client =
            crate::client::NativeClient::for_test_owner(owner.record.clone(), None, false).unwrap();
        let (stop_renewal, shutdown) = tokio::sync::oneshot::channel();
        let launcher_id = launcher.to_string();
        let heartbeat_id = launcher_id.clone();
        let attached_owner = owner.record.clone();
        let renewal_task = tokio::spawn(async move {
            maintain_public_launcher_lease(
                &launcher_client,
                &attached_owner,
                &heartbeat_id,
                listener_id,
                tokio::time::Instant::now(),
                shutdown,
            )
            .await
        });
        tokio::time::timeout(Duration::from_secs(5), lease_conflict.notified())
            .await
            .expect("The real launcher must attempt renewal during contention");
        let health = client
            .get(format!("http://127.0.0.1:{private_port}/health"))
            .bearer_auth(&owner.record.bearer)
            .send()
            .await
            .unwrap();
        assert_eq!(health.status(), StatusCode::OK);
        assert_eq!(
            health.json::<Value>().await.unwrap()["epoch"],
            owner.record.epoch
        );
        assert_eq!(
            owner.leases.lock().await[&launcher_id].expires,
            prior_expiry
        );
        drop(held_public);
        tokio::time::timeout(Duration::from_secs(5), async {
            while owner.leases.lock().await[&launcher_id].expires <= prior_expiry {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("The launcher must recover with the same live generation");
        stop_renewal.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), renewal_task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let released = request("internal/lease")
            .json(&json!({"id":launcher,"release":true}))
            .send()
            .await
            .unwrap();
        assert_eq!(released.status(), StatusCode::OK);
        assert!(owner.leases.lock().await.is_empty());
        let existing = publish().send().await.unwrap();
        assert_eq!(existing.status(), StatusCode::OK);
        let endpoint = existing.json::<Value>().await.unwrap();
        assert_eq!(endpoint["endpoint"], origin);
        assert_eq!(endpoint["listener_id"], listener_id.to_string());

        let issued = issue().send().await.unwrap();
        assert_eq!(issued.status(), StatusCode::OK);
        let issued = issued.json::<Value>().await.unwrap();
        let old = issued["bearer"].as_str().unwrap();
        assert!(service.authenticate_at(old, Some(&origin), true).is_ok());
        launcher_token_failures(&owner, &issuance_fault, public_port, &data, old).await;
        launcher_pairing_failure(&owner, &refuse_pairing, public_port, &data).await;
        verify_expired_credential(&owner, public_port).await;

        let expired = Instant::now() - Duration::from_secs(16);
        *clock.lock().unwrap() = expired;
        *owner.idle_since.lock().unwrap() = expired;
        let call = |id| {
            client
                .post(format!("{origin}/api/v1/commands"))
                .bearer_auth(old)
                .json(&commands::Request::query(id, json!({})))
        };
        for (id, ok) in [
            ("commands.list", true),
            ("jobs.list", true),
            ("unknown.listener.command", false),
        ] {
            let response = call(id).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.json::<commands::Response>().await.unwrap().ok, ok);
            assert_eq!(*clock.lock().unwrap(), expired);
            assert_eq!(*owner.idle_since.lock().unwrap(), expired);
        }

        // An admitted public body protects its listener without a lease.
        wait_for_public_work(&owner, 0).await;
        let mut held = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, public_port))
            .await
            .unwrap();
        let headers = format!(
            "POST /api/v1/commands HTTP/1.1\r\nHost: 127.0.0.1:{public_port}\r\nAuthorization: Bearer {old}\r\nContent-Length: 2\r\nContent-Type: application/json\r\n\r\n"
        );
        held.write_all(headers.as_bytes()).await.unwrap();
        wait_for_public_work(&owner, 1).await;
        reap(&owner).await;
        assert!(!stop.is_cancelled());
        drop(held);
        wait_for_public_work(&owner, 0).await;

        *clock.lock().unwrap() = expired;
        assert!(owner.leases.lock().await.is_empty());
        assert!(owner.idle_grace_elapsed(Instant::now(), false));
        let edit = call("projects.list").send().await.unwrap();
        assert_eq!(edit.status(), StatusCode::OK);
        assert!(edit.json::<commands::Response>().await.unwrap().ok);
        wait_for_public_work(&owner, 0).await;
        let completed = *clock.lock().unwrap();
        assert!(completed > expired);
        assert_eq!(*owner.idle_since.lock().unwrap(), completed);
        assert!(!owner.idle_grace_elapsed(completed + Duration::from_millis(14_999), false));
        assert!(owner.idle_grace_elapsed(completed + Duration::from_secs(15), false));
        reap(&owner).await;
        assert!(!stop.is_cancelled());

        for (id, renews) in [("jobs.list", false), ("projects.list", true)] {
            *clock.lock().unwrap() = expired;
            *owner.idle_since.lock().unwrap() = expired;
            let response = client
                .post(format!("{origin}/mcp"))
                .bearer_auth(old)
                .header("MCP-Protocol-Version", "2026-07-28")
                .header(header::ACCEPT, "application/json, text/event-stream")
                .header("Mcp-Method", "tools/call")
                .header("Mcp-Name", id)
                .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                    "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
                    "name":id,"arguments":{"params":{}}
                }}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body = response.text().await.unwrap();
            let reply = serde_json::from_str::<Value>(&body)
                .ok()
                .or_else(|| {
                    body.lines()
                        .filter_map(|line| line.strip_prefix("data:"))
                        .find_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
                })
                .unwrap();
            assert_eq!(reply["result"]["structuredContent"]["ok"], true);
            wait_for_public_work(&owner, 0).await;
            let completed = *clock.lock().unwrap();
            assert_eq!(completed > expired, renews);
            assert_eq!(*owner.idle_since.lock().unwrap(), completed);
        }

        *clock.lock().unwrap() = expired;
        *owner.idle_since.lock().unwrap() = expired;
        let private_edit = request("api/v1/commands")
            .json(&commands::Request::query("projects.list", json!({})))
            .send()
            .await
            .unwrap();
        assert_eq!(private_edit.status(), StatusCode::OK);
        assert!(private_edit.json::<commands::Response>().await.unwrap().ok);
        assert!(*owner.idle_since.lock().unwrap() > expired);
        assert_eq!(*clock.lock().unwrap(), expired);

        let private_lease = request("internal/lease")
            .json(&json!({"id":editor}))
            .send()
            .await
            .unwrap();
        assert_eq!(private_lease.status(), StatusCode::OK);
        assert!(
            private_lease.json::<Value>().await.unwrap()["ok"]
                .as_bool()
                .unwrap()
        );
        *clock.lock().unwrap() = expired;
        launcher_startup::prime(&owner, &client, launcher, listener_id).await;
        let lease = renewal(listener_id).send().await.unwrap();
        assert_eq!(lease.status(), StatusCode::OK);
        assert_eq!(lease.json::<Value>().await.unwrap()["ok"], true);
        reap(&owner).await;
        assert!(!stop.is_cancelled());
        assert!(*clock.lock().unwrap() > expired);
        let released = request("internal/lease")
            .json(&json!({"id":launcher,"release":true}))
            .send()
            .await
            .unwrap();
        assert_eq!(released.status(), StatusCode::OK);
        assert_eq!(released.json::<Value>().await.unwrap()["ok"], true);
        *clock.lock().unwrap() = expired;
        reap(&owner).await;
        assert!(stop.is_cancelled());
        assert!(owner.public.lock().await.is_none());
        assert!(!owner.stop.is_cancelled());
        assert!(owner.leases.lock().await.contains_key(&editor.to_string()));
        assert!(service.authenticate_at(old, Some(&origin), true).is_err());
        let refused = issue().send().await.unwrap();
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        let refused = refused.json::<Value>().await.unwrap();
        assert_eq!(refused["error"]["code"], "PUBLIC_LISTENER_REQUIRED");
        assert!(refused.get("bearer").is_none());
        let expired_renewal = renewal(listener_id).send().await.unwrap();
        assert_eq!(expired_renewal.status(), StatusCode::CONFLICT);
        assert_eq!(
            expired_renewal.json::<Value>().await.unwrap()["error"]["code"],
            "PUBLIC_LISTENER_EXPIRED"
        );

        // Model the next listener on the same port without a platform-specific
        // TCP rebind delay. The actual issuance and renewal routes stay active.
        service.advance_origin(&origin).unwrap();
        let replacement = uuid::Uuid::new_v4();
        let replacement_clock = Arc::new(SyncMutex::new(Instant::now()));
        *owner.public.lock().await = Some(PublicListener {
            id: replacement,
            port: public_port,
            stop: owner.stop.child_token(),
            last_used: replacement_clock.clone(),
        });
        assert_eq!(
            renewal(listener_id).send().await.unwrap().status(),
            StatusCode::CONFLICT
        );
        assert_eq!(owner.leases.lock().await.len(), 1);
        launcher_startup::prime(&owner, &client, launcher, replacement).await;
        assert_eq!(
            renewal(replacement).send().await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(owner.leases.lock().await.len(), 2);
        let renewed = issue().send().await.unwrap();
        assert_eq!(renewed.status(), StatusCode::OK);
        let renewed = renewed.json::<Value>().await.unwrap();
        assert!(
            service
                .authenticate_at(renewed["bearer"].as_str().unwrap(), Some(&origin), true)
                .is_ok()
        );
        assert!(service.authenticate_at(old, Some(&origin), true).is_err());
        assert!(!Arc::ptr_eq(&clock, &replacement_clock));
        owner.stop.cancel();
        task.abort();
        let _ = task.await;
    }
}
