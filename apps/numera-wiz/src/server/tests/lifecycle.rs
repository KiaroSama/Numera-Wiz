//! Private credential release and native client lifecycle cases.
use super::super::*;

#[derive(Default)]
struct LifecycleProbe {
    bootstraps: AtomicUsize,
    commands: AtomicUsize,
    releases: AtomicUsize,
    reject_commands: AtomicUsize,
    discard_command_reply: AtomicUsize,
    acknowledgement: AtomicUsize,
    release_admission: SyncMutex<Option<Arc<Semaphore>>>,
    stop: CancellationToken,
}

async fn observe_lifecycle(
    State(probe): State<Arc<LifecycleProbe>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let release = path == "/internal/credential/release";
    let command = path == "/api/v1/commands";
    if command {
        probe.commands.fetch_add(1, Ordering::AcqRel);
    }
    if path == "/internal/credential" {
        probe.bootstraps.fetch_add(1, Ordering::AcqRel);
    }
    if release {
        probe.releases.fetch_add(1, Ordering::AcqRel);
    }
    let blocked = if release {
        probe
            .release_admission
            .lock()
            .unwrap()
            .take()
            .map(|slots| slots.try_acquire_many_owned(32).unwrap())
    } else {
        None
    };
    let response = next.run(request).await;
    drop(blocked);
    if command && probe.discard_command_reply.swap(0, Ordering::AcqRel) == 1 {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "TRANSPORT_ERROR",
            "Fixture discarded the completed command response",
        );
    }
    if command
        && probe
            .reject_commands
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                count.checked_sub(1)
            })
            .is_ok()
    {
        return failure(
            StatusCode::UNAUTHORIZED,
            "AUTHENTICATION_REQUIRED",
            "Fixture reconnect",
        );
    }
    if release {
        match probe.acknowledgement.load(Ordering::Acquire) {
            1 => return Json(json!({"not_released":true})).into_response(),
            2 => {
                // The real handler has completed. Keep the lost acknowledgement
                // bounded by fixture teardown, without sleeping or retrying.
                drop(response);
                probe.stop.cancelled().await;
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            _ => {}
        }
    }
    response
}

fn lifecycle_error<T>(result: Result<T>) -> anyhow::Error {
    match result {
        Err(error) => error,
        Ok(_) => panic!("The lifecycle operation must retain its original error"),
    }
}

pub(super) async fn native_one_shot_lifecycle_uses_real_private_routes() {
    use crate::client::NativeClient;
    let data = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(data.path()).unwrap();
    let service = Service::open(root.clone(), None).await.unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let record = OwnerRecord {
        canonical_root: nw_platform::files::path_text(&root).unwrap(),
        root_id: service.store.root_id().into(),
        epoch: service.epoch.clone(),
        build: "lifecycle-fixture".into(),
        release_id: None,
        registry: registry_fingerprint(),
        port,
        bearer: "lifecycle-fixture-owner".into(),
    };
    // Real reconnect reads the protected fixture record and verifies /health;
    // it never hashes a test executable or launches an owner process.
    let runtime = nw_platform::security::private_directory(&root.join("runtime")).unwrap();
    nw_platform::security::write_private(
        &runtime.join("owner.json"),
        &serde_json::to_vec(&record).unwrap(),
        false,
    )
    .unwrap();
    let owner = Arc::new(Owner {
        service,
        record: record.clone(),
        leases: Mutex::new(HashMap::new()),
        public: Mutex::new(None),
        public_active: Arc::new(AtomicUsize::new(0)),
        stop: CancellationToken::new(),
        active: Arc::new(AtomicUsize::new(0)),
        idle_since: SyncMutex::new(Instant::now()),
        slots: Arc::new(Semaphore::new(32)),
        pairing: Mutex::new(HashMap::new()),
    });
    let probe = Arc::new(LifecycleProbe::default());
    let listener_stop = CancellationToken::new();
    let routes = router(owner.clone(), port, listener_stop.clone(), None).layer(
        middleware::from_fn_with_state(probe.clone(), observe_lifecycle),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, routes).await.unwrap();
    });
    let new_client = |one_shot| {
        NativeClient::for_test_owner(record.clone(), Some("agent".into()), one_shot).unwrap()
    };
    let query = commands::Request::query("commands.list", json!({}));
    let body_token = owner.service.credential("agent").unwrap();
    let body_client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let release_url = format!("http://127.0.0.1:{port}/internal/credential/release");
    assert_eq!(
        body_client
            .post(&release_url)
            .bearer_auth(&body_token)
            .json(&json!([]))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert!(owner.service.authenticate(&body_token).is_ok());
    assert_eq!(
        body_client
            .post(&release_url)
            .bearer_auth(&body_token)
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert!(owner.service.authenticate(&body_token).is_err());
    probe.releases.store(0, Ordering::Release);
    let survivor = new_client(false);
    assert!(survivor.request(&query).await.unwrap().ok);
    assert_eq!(survivor.finish().await.attempted, 0);
    assert!(survivor.request(&query).await.unwrap().ok);
    assert_eq!(probe.bootstraps.load(Ordering::Acquire), 1);
    assert_eq!(probe.releases.load(Ordering::Acquire), 0);

    let one_shot = new_client(true);
    let response = crate::finish_one_shot(&one_shot, one_shot.request(&query))
        .await
        .unwrap();
    assert!(response.ok);
    assert_eq!(response.request_id, query.request_id);
    assert_eq!(probe.releases.load(Ordering::Acquire), 1);
    assert_eq!(one_shot.finish().await.attempted, 0);
    assert!(!one_shot.has_cached_credential().await);
    let before = probe.bootstraps.load(Ordering::Acquire);
    let error = lifecycle_error(one_shot.request(&query).await);
    assert_eq!(
        error.downcast_ref::<nw_domain::DomainError>().unwrap().code,
        "CLIENT_CLOSED"
    );
    assert_eq!(probe.bootstraps.load(Ordering::Acquire), before);
    assert!(survivor.request(&query).await.unwrap().ok);

    let denied = commands::Request::query("unknown.lifecycle.command", json!({}));
    let one_shot = new_client(true);
    let before = probe.releases.load(Ordering::Acquire);
    let result: Result<()> = crate::finish_one_shot(&one_shot, async {
        let response = one_shot.request(&denied).await?;
        assert!(!response.ok);
        assert_eq!(response.request_id, denied.request_id);
        Err(response
            .error
            .expect("Canonical error must remain present")
            .into())
    })
    .await;
    assert_eq!(
        lifecycle_error(result)
            .downcast_ref::<nw_domain::DomainError>()
            .unwrap()
            .code,
        "UNKNOWN_COMMAND"
    );
    assert_eq!(probe.releases.load(Ordering::Acquire), before + 1);

    for rejections in [1, 2] {
        let one_shot = new_client(true);
        let bootstraps = probe.bootstraps.load(Ordering::Acquire);
        let releases = probe.releases.load(Ordering::Acquire);
        probe.reject_commands.store(rejections, Ordering::Release);
        let result = crate::finish_one_shot(&one_shot, async {
            let result = one_shot.request(&query).await;
            if rejections == 2 {
                assert!(!one_shot.has_cached_credential().await);
            }
            result
        })
        .await;
        if rejections == 1 {
            assert!(result.unwrap().ok);
        } else {
            let error = lifecycle_error(result);
            assert_eq!(
                error.downcast_ref::<nw_domain::DomainError>().unwrap().code,
                "AUTHENTICATION_REQUIRED"
            );
        }
        assert_eq!(probe.bootstraps.load(Ordering::Acquire), bootstraps + 2);
        assert_eq!(probe.releases.load(Ordering::Acquire), releases + 2);
        assert_eq!(one_shot.finish().await.attempted, 0);
        assert!(one_shot.request(&query).await.is_err());
        assert_eq!(probe.bootstraps.load(Ordering::Acquire), bootstraps + 2);
        assert!(survivor.request(&query).await.unwrap().ok);
    }

    let one_shot = new_client(true);
    assert!(one_shot.request(&query).await.unwrap().ok);
    let releases = probe.releases.load(Ordering::Acquire);
    *probe.release_admission.lock().unwrap() = Some(owner.slots.clone());
    let cleanup = one_shot.finish().await;
    assert_eq!(cleanup.code, "complete");
    assert_eq!((cleanup.attempted, cleanup.released), (1, 1));
    assert_eq!(cleanup.remaining, Some(0));
    assert_eq!(probe.releases.load(Ordering::Acquire), releases + 2);
    assert!(survivor.request(&query).await.unwrap().ok);

    // Malformed acknowledgement preserves the original successful response.
    let one_shot = new_client(true);
    probe.acknowledgement.store(1, Ordering::Release);
    let response = crate::finish_one_shot(&one_shot, one_shot.request(&query))
        .await
        .unwrap();
    assert!(response.ok);
    assert_eq!(response.request_id, query.request_id);
    probe.acknowledgement.store(0, Ordering::Release);
    assert!(survivor.request(&query).await.unwrap().ok);

    // Two known owned credentials, one total deadline, and no second release
    // attempt after the first acknowledgement consumes that entire deadline.
    let one_shot = new_client(true);
    probe.reject_commands.store(1, Ordering::Release);
    assert!(one_shot.request(&query).await.unwrap().ok);
    let bootstraps = probe.bootstraps.load(Ordering::Acquire);
    let releases = probe.releases.load(Ordering::Acquire);
    probe.acknowledgement.store(2, Ordering::Release);
    let result: Result<()> = tokio::time::timeout(
        Duration::from_secs(10),
        crate::finish_one_shot(&one_shot, async {
            let response = one_shot.request(&denied).await?;
            assert!(!response.ok);
            Err(response
                .error
                .expect("Canonical error must remain present")
                .into())
        }),
    )
    .await
    .expect("Total one-second finish must remain bounded");
    assert_eq!(
        lifecycle_error(result)
            .downcast_ref::<nw_domain::DomainError>()
            .unwrap()
            .code,
        "UNKNOWN_COMMAND"
    );
    assert_eq!(probe.releases.load(Ordering::Acquire), releases + 1);
    assert_eq!(probe.bootstraps.load(Ordering::Acquire), bootstraps);
    assert_eq!(one_shot.finish().await.attempted, 0);
    assert!(one_shot.request(&query).await.is_err());
    assert_eq!(probe.bootstraps.load(Ordering::Acquire), bootstraps);
    assert!(survivor.request(&query).await.unwrap().ok);

    // Pre-attachment input errors and owner-only finite operations mint nothing.
    let unused = new_client(true);
    let result: Result<()> = crate::finish_one_shot(&unused, async {
        Err(nw_domain::DomainError::new("VALIDATION_ERROR", "Fixture input error").into())
    })
    .await;
    assert_eq!(
        lifecycle_error(result)
            .downcast_ref::<nw_domain::DomainError>()
            .unwrap()
            .code,
        "VALIDATION_ERROR"
    );
    let unscoped = NativeClient::for_test_owner(record.clone(), None, true).unwrap();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let commands_before = probe.commands.load(Ordering::Acquire);
    let credentials_before = owner
        .service
        .store
        .rows::<serde_json::Value>("credential/", 10000)
        .unwrap()
        .len();
    let forbidden = root.join("cancelled-delivery-must-not-exist/token");
    let result = crate::access::credential_file::deliver(
        &unscoped,
        &commands::Request::query("access.credentials.issue", json!({"profile":"agent"})),
        &forbidden,
        &cancelled,
    )
    .await
    .unwrap();
    assert_eq!(result.error.unwrap().code, "CANCELLED");
    assert!(!forbidden.parent().unwrap().exists());
    assert_eq!(probe.commands.load(Ordering::Acquire), commands_before);
    assert_eq!(
        owner
            .service
            .store
            .rows::<serde_json::Value>("credential/", 10000)
            .unwrap()
            .len(),
        credentials_before
    );
    assert!(
        crate::finish_one_shot(&unscoped, unscoped.request(&query))
            .await
            .unwrap()
            .ok
    );
    assert_eq!(probe.bootstraps.load(Ordering::Acquire), bootstraps);
    assert_eq!(probe.releases.load(Ordering::Acquire), releases + 1);

    probe.acknowledgement.store(0, Ordering::Release);
    let current = new_client(true);
    assert!(current.request(&query).await.unwrap().ok);
    let stale = OwnerRecord {
        epoch: "fixture-retired-epoch".into(),
        bearer: "fixture-retired-owner".into(),
        ..record
    };
    let denied = tokio::time::timeout(
        Duration::from_secs(5),
        current.issue_scoped_token_for_test(&stale),
    )
    .await
    .unwrap();
    assert_eq!(
        lifecycle_error(denied)
            .downcast_ref::<nw_domain::DomainError>()
            .unwrap()
            .code,
        "AUTHENTICATION_REQUIRED"
    );
    let releases = probe.releases.load(Ordering::Acquire);
    let cleanup = current.finish().await;
    assert_eq!(cleanup.code, "complete");
    assert_eq!((cleanup.attempted, cleanup.released), (1, 1));
    assert_eq!(cleanup.remaining, Some(0));
    assert_eq!(probe.releases.load(Ordering::Acquire), releases + 1);

    #[cfg(feature = "desktop")]
    super::native_credential_delivery_retains_the_selected_task(&owner, &root).await;
    super::lost_credential_reply_is_never_reissued(
        &owner,
        &root,
        &probe.commands,
        &probe.discard_command_reply,
    )
    .await;
    private_command_idle_grace(&owner, &body_client).await;
    probe.stop.cancel();
    owner.stop.cancel();
    listener_stop.cancel();
    task.abort();
    let _ = task.await;
}

async fn private_command_idle_grace(owner: &Owner, client: &reqwest::Client) {
    let origin = format!("http://127.0.0.1:{}", owner.record.port);
    let expired = Instant::now() - Duration::from_secs(16);
    *owner.idle_since.lock().unwrap() = expired;
    let request = |path: &str| {
        client
            .post(format!("{origin}{path}"))
            .bearer_auth(&owner.record.bearer)
    };
    assert_eq!(
        client
            .get(format!("{origin}/health"))
            .bearer_auth(&owner.record.bearer)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        request("/api/v1/session").send().await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request("/api/v1/session")
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let commands = || request("/api/v1/commands");
    assert_eq!(
        commands()
            .header(header::CONTENT_TYPE, "application/json")
            .body("{")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    for (id, ok) in [
        ("commands.list", true),
        ("jobs.list", true),
        ("unknown.lifecycle.command", false),
    ] {
        let response = commands()
            .json(&commands::Request::query(id, json!({})))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.json::<commands::Response>().await.unwrap().ok, ok);
        assert_eq!(*owner.idle_since.lock().unwrap(), expired);
    }
    assert!(owner.idle_grace_elapsed(Instant::now(), false));

    let response = commands()
        .json(&commands::Request::query("projects.list", json!({})))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.json::<commands::Response>().await.unwrap().ok);
    let completed = *owner.idle_since.lock().unwrap();
    assert!(completed > expired);
    assert!(!owner.idle_grace_elapsed(completed + Duration::from_millis(14_999), false));
    assert!(owner.idle_grace_elapsed(completed + Duration::from_secs(15), false));
    let sampled_busy = completed + Duration::from_secs(16);
    assert!(!owner.idle_grace_elapsed(sampled_busy, true));
    assert_eq!(*owner.idle_since.lock().unwrap(), sampled_busy);
}

pub(super) async fn private_credential_self_release_preserves_admission_and_survivors() {
    let data = tempfile::tempdir().unwrap();
    let service = Service::open(data.path().to_owned(), None).await.unwrap();
    let private_listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let public_listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let private_port = private_listener.local_addr().unwrap().port();
    let public_port = public_listener.local_addr().unwrap().port();
    assert_ne!(private_port, public_port);
    let private_endpoint = format!("http://127.0.0.1:{private_port}");
    let public_endpoint = format!("http://127.0.0.1:{public_port}");
    let record = OwnerRecord {
        canonical_root: "unit".into(),
        root_id: service.store.root_id().into(),
        epoch: service.epoch.clone(),
        build: "unit".into(),
        release_id: None,
        registry: registry_fingerprint(),
        port: private_port,
        bearer: "private-release-owner-token".into(),
    };
    let owner = Arc::new(Owner {
        service: service.clone(),
        record,
        leases: Mutex::new(HashMap::new()),
        public: Mutex::new(None),
        public_active: Arc::new(AtomicUsize::new(0)),
        stop: CancellationToken::new(),
        active: Arc::new(AtomicUsize::new(0)),
        idle_since: SyncMutex::new(Instant::now()),
        slots: Arc::new(Semaphore::new(32)),
        pairing: Mutex::new(HashMap::new()),
    });
    let private_stop = CancellationToken::new();
    let public_stop = CancellationToken::new();
    let private_routes = router(owner.clone(), private_port, private_stop.clone(), None);
    let public_routes = router(
        owner.clone(),
        public_port,
        public_stop.clone(),
        Some(Arc::new(SyncMutex::new(Instant::now()))),
    );
    let private_task = tokio::spawn(async move {
        axum::serve(private_listener, private_routes).await.unwrap();
    });
    let public_task = tokio::spawn(async move {
        axum::serve(public_listener, public_routes).await.unwrap();
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let profile = service.profile_context("agent").unwrap();
    let mut tokens = Vec::new();
    for _ in 0..32 {
        let (token, context) = service
            .credential_for_origin_bound("agent", None, Some(&profile.principal))
            .unwrap();
        assert!(
            context.principal == profile.principal && context.profile == profile.profile,
            "Every admitted credential must retain the same seeded profile and principal"
        );
        assert!(
            !tokens.contains(&token),
            "Each admitted credential must have a distinct bearer"
        );
        tokens.push(token);
    }
    let at_capacity = || {
        let error =
            match service.credential_for_origin_bound("agent", None, Some(&profile.principal)) {
                Err(error) => error,
                Ok(_) => panic!("A thirty-third live credential must be rejected"),
            };
        assert_eq!(error.code, "RESOURCE_LIMIT");
    };
    at_capacity();
    let target = &tokens[0];
    let survivor = &tokens[1];
    for bearer in [target, survivor] {
        assert_eq!(
            client
                .get(format!("{private_endpoint}/health"))
                .bearer_auth(bearer)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK,
            "Admitted private credentials must authenticate before release"
        );
    }

    // This actual HTTP status is the first intended RED on an owner without
    // private self-release. Later safety oracles require that route to exist.
    let release_endpoint = format!("{private_endpoint}/internal/credential/release");
    let mut released = client
        .post(&release_endpoint)
        .bearer_auth(target)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        released.status(),
        StatusCode::OK,
        "Private scoped self-release must be available after quota admission"
    );
    let mut acknowledgement = Vec::new();
    while let Some(chunk) = released.chunk().await.unwrap() {
        assert!(
            acknowledgement.len() + chunk.len() <= 64,
            "Self-release acknowledgement must be finite"
        );
        acknowledgement.extend_from_slice(&chunk);
    }
    let acknowledgement =
        commands::decode_json(&acknowledgement).expect("Self-release acknowledgement must be JSON");
    assert!(
        acknowledgement == json!({"released": true}),
        "Self-release must acknowledge only the exact completed release"
    );
    for (bearer, status) in [
        (target, StatusCode::UNAUTHORIZED),
        (survivor, StatusCode::OK),
    ] {
        assert_eq!(
            client
                .get(format!("{private_endpoint}/health"))
                .bearer_auth(bearer)
                .send()
                .await
                .unwrap()
                .status(),
            status,
            "Self-release must remove only its authenticated bearer"
        );
    }
    let (replacement, context) = service
        .credential_for_origin_bound("agent", None, Some(&profile.principal))
        .unwrap();
    assert!(
        context.principal == profile.principal && context.profile == profile.profile,
        "Replacement admission must retain the original authority"
    );
    assert!(
        !tokens.contains(&replacement),
        "Replacement admission must issue a fresh bearer"
    );
    at_capacity();

    let (public_token, public_context) = service
        .credential_for_origin_bound("browser", Some(public_endpoint.clone()), None)
        .unwrap();
    assert!(
        public_context.principal != profile.principal,
        "The public audience control must not consume the private principal's quota"
    );
    assert_eq!(
        client
            .get(format!("{public_endpoint}/health"))
            .bearer_auth(&public_token)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK,
        "The public-origin control bearer must authenticate on its actual listener"
    );
    let release = || client.post(&release_endpoint).json(&json!({}));
    for (label, request, expected) in [
        (
            "A deleted bearer cannot release twice",
            release().bearer_auth(target),
            Some(StatusCode::UNAUTHORIZED),
        ),
        (
            "The native owner bearer cannot self-release",
            release().bearer_auth(&owner.record.bearer),
            Some(StatusCode::FORBIDDEN),
        ),
        (
            "Self-release is unavailable on the public listener",
            client
                .post(format!("{public_endpoint}/internal/credential/release"))
                .bearer_auth(&public_token)
                .json(&json!({})),
            None,
        ),
        (
            "A public-origin bearer cannot release on the private listener",
            release().bearer_auth(&public_token),
            Some(StatusCode::UNAUTHORIZED),
        ),
        (
            "Self-release preserves exact Host validation",
            release()
                .bearer_auth(survivor)
                .header("Host", "other.invalid"),
            Some(StatusCode::FORBIDDEN),
        ),
        (
            "Self-release preserves present Origin validation",
            release().bearer_auth(survivor).header("Origin", "null"),
            Some(StatusCode::FORBIDDEN),
        ),
        (
            "Self-release requires POST",
            client.get(&release_endpoint).bearer_auth(survivor),
            None,
        ),
        (
            "Self-release rejects a target supplied in the body",
            client
                .post(&release_endpoint)
                .bearer_auth(survivor)
                .json(&json!({"target": "another"})),
            None,
        ),
    ] {
        let status = request.send().await.unwrap().status();
        if let Some(expected) = expected {
            assert_eq!(status, expected, "{label}");
        } else {
            assert!(!status.is_success(), "{label}");
        }
        assert_eq!(
            client
                .get(format!("{private_endpoint}/health"))
                .bearer_auth(survivor)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK,
            "A denied release must preserve the same-principal survivor: {label}"
        );
    }
    for path in [
        "/internal/credential",
        "/internal/lease",
        "/internal/public",
        "/internal/pair",
    ] {
        assert_eq!(
            client
                .post(format!("{private_endpoint}{path}"))
                .bearer_auth(survivor)
                .json(&json!({}))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN,
            "Self-release must not grant other internal controls"
        );
        assert_eq!(
            client
                .get(format!("{private_endpoint}/health"))
                .bearer_auth(survivor)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK,
            "Denied internal controls must preserve the same-principal survivor"
        );
    }
    at_capacity();
    owner.stop.cancel();
    private_stop.cancel();
    public_stop.cancel();
    private_task.abort();
    public_task.abort();
    let _ = private_task.await;
    let _ = public_task.await;
}
