//! Public sessions own their listener independently of background/private work.
use super::*;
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
        let mut active = self.public.lock().await;
        let busy = self.public_active.load(Ordering::Acquire) != 0
            || leases.values().any(|lease| lease.public);
        if let Some(listener) = active.as_ref()
            && idle_elapsed(&listener.last_used, Instant::now(), busy)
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
    use tokio::io::AsyncWriteExt;

    async fn reap(owner: &Owner) {
        let leases = owner.leases.lock().await;
        owner.reap_public(&leases).await.unwrap();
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
        let service = Service::open(root.path().to_owned(), None).await.unwrap();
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
                canonical_root: "test".into(),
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
        let private_routes = router(owner.clone(), private_port, owner.stop.clone(), None);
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
        let existing = publish().send().await.unwrap();
        assert_eq!(existing.status(), StatusCode::OK);
        let endpoint = existing.json::<Value>().await.unwrap();
        assert_eq!(endpoint["endpoint"], origin);
        assert_eq!(endpoint["listener_id"], listener_id.to_string());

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
        let issued = issue().send().await.unwrap();
        assert_eq!(issued.status(), StatusCode::OK);
        let issued = issued.json::<Value>().await.unwrap();
        let old = issued["bearer"].as_str().unwrap();
        assert!(service.authenticate_at(old, Some(&origin), true).is_ok());

        let expired = Instant::now() - Duration::from_secs(16);
        *clock.lock().unwrap() = expired;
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
        }

        // Hold a genuine HTTP body before the handler. The only lease is private.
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
        let edit = call("projects.list").send().await.unwrap();
        assert_eq!(edit.status(), StatusCode::OK);
        assert!(edit.json::<commands::Response>().await.unwrap().ok);
        wait_for_public_work(&owner, 0).await;
        assert!(*clock.lock().unwrap() > expired);
        reap(&owner).await;
        assert!(!stop.is_cancelled());

        for (id, renews) in [("jobs.list", false), ("projects.list", true)] {
            *clock.lock().unwrap() = expired;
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
            assert_eq!(*clock.lock().unwrap() > expired, renews);
        }

        *clock.lock().unwrap() = expired;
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
