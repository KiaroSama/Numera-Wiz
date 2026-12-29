//! Real HTTP fixture covering host, origin, bearer, profile, and client lifecycle.
use super::*;

#[path = "tests/lifecycle.rs"]
mod lifecycle;
use lifecycle::{
    native_one_shot_lifecycle_uses_real_private_routes,
    private_credential_self_release_preserves_admission_and_survivors,
};

pub(super) async fn actual_http_checks_host_origin_bearer_and_profile() {
    http_routes::handler_timeout_keeps_its_json_body().await;
    let data = tempfile::tempdir().unwrap();
    let service = Service::open(data.path().to_owned(), None).await.unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let token = service
        .credential_for_origin("agent", Some(format!("http://127.0.0.1:{port}")))
        .unwrap();
    let record = OwnerRecord {
        canonical_root: "unit".into(),
        root_id: service.store.root_id().into(),
        epoch: service.epoch.clone(),
        build: "unit".into(),
        release_id: None,
        registry: registry_fingerprint(),
        port,
        bearer: "private-owner-token".into(),
    };
    let owner = Arc::new(Owner {
        service,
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
    let listener_stop = CancellationToken::new();
    let routes = router(
        owner.clone(),
        port,
        listener_stop.clone(),
        Some(Arc::new(SyncMutex::new(Instant::now()))),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, routes).await.unwrap();
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let endpoint = format!("http://127.0.0.1:{port}");
    assert_eq!(
        client
            .get(format!("{endpoint}/health"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .get(format!("{endpoint}/health"))
            .bearer_auth(&token)
            .header("Origin", "null")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        client
            .get(format!("{endpoint}/health"))
            .bearer_auth(&token)
            .header("Host", "other.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        client
            .get(format!("{endpoint}/health"))
            .bearer_auth("private-owner-token")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    scoped_authentication_failure_retains_the_bearer(&owner, &client, &endpoint, &token).await;
    let editor = owner
        .service
        .credential_for_origin("browser", Some(endpoint.clone()))
        .unwrap();
    let canonical = "12345678-1234-4234-8234-123456789abc";
    for (id, release, remaining) in [
        (canonical, false, 1),
        ("12345678123442348234123456789ABC", false, 1),
        ("12345678-1234-4234-8234-123456789ABC", true, 0),
    ] {
        let response = client
            .post(format!("{endpoint}/api/v1/lease"))
            .bearer_auth(&editor)
            .json(&json!({"id":id,"release":release}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let leases = owner.leases.lock().await;
        assert_eq!(leases.len(), remaining);
        assert_eq!(leases.contains_key(canonical), remaining != 0);
    }
    let fixture: commands::Request =
        serde_json::from_str(include_str!("../../tests/fixtures/clean-resolve.json")).unwrap();
    let denied: commands::Response = client
        .post(format!("{endpoint}/api/v1/commands"))
        .bearer_auth(&token)
        .json(&fixture)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");
    assert_eq!(
        client
            .post(format!("{endpoint}/api/v1/commands"))
            .bearer_auth(&token)
            .header("Content-Type", "application/json")
            .body(r#"{"params":{"index":0,"index":1}}"#)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );

    // Exercise the registered authenticated MCP boundary, including rmcp 3.9's
    // exact media-type parsing. Substring matches must not admit lookalikes.
    let mcp_endpoint = format!("{endpoint}/mcp");
    let list = json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}});
    let request = || {
        client
            .post(&mcp_endpoint)
            .bearer_auth(&token)
            .header("MCP-Protocol-Version", "2025-11-25")
            .body(list.to_string())
    };
    let rpc = |body: &str| {
        serde_json::from_str::<Value>(body)
            .ok()
            .or_else(|| {
                body.lines()
                    .filter_map(|line| line.strip_prefix("data:"))
                    .find_map(|data| serde_json::from_str::<Value>(data.trim()).ok())
            })
            .expect("A JSON or SSE JSON-RPC response is required")
    };
    for content_type in ["application/json", "Application/JSON; charset=UTF-8"] {
        let response = request()
            .header(header::CONTENT_TYPE, content_type)
            .header(header::ACCEPT, "application/json, text/event-stream")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{content_type}");
        let result = rpc(&response.text().await.unwrap());
        assert_eq!(result["id"], 1);
        assert!(
            result["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == "commands.list")
        );
    }
    let response = request()
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "Application/JSON; note=\"a,b;c\";q=1")
        .header(header::ACCEPT, "TEXT/EVENT-STREAM; q=0.5")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(rpc(&response.text().await.unwrap())["result"]["tools"].is_array());
    for content_type in [
        "application/jsonp",
        "application/json-patch+json",
        "text/plain",
    ] {
        assert_eq!(
            request()
                .header(header::CONTENT_TYPE, content_type)
                .header(header::ACCEPT, "application/json, text/event-stream")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "{content_type}"
        );
    }
    for accept in [
        "application/json, text/event-stream;q=0",
        "application/json;q=0.000, text/event-stream",
        "application/jsonp, text/event-stream",
        "application/json, text/event-stream-extra",
        "text/plain; note=\"application/json, text/event-stream\"",
    ] {
        assert_eq!(
            request()
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, accept)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_ACCEPTABLE,
            "{accept}"
        );
    }

    // Standard headers must describe the actual named command. Current tool
    // schemas have no x-mcp-header annotations, so this does not claim coverage
    // of the SDK's annotated Mcp-Param validation path.
    let call = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
        "name":"commands.list","arguments":{"params":{}}
    }});
    let modern = || {
        client
            .post(&mcp_endpoint)
            .bearer_auth(&token)
            .header("MCP-Protocol-Version", "2026-07-28")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .json(&call)
    };
    let response = modern()
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", "commands.list")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        rpc(&response.text().await.unwrap())["result"]["structuredContent"]["ok"],
        true
    );
    for (label, method, name, duplicate_method) in [
        (
            "method mismatch",
            "tools/list",
            axum::http::HeaderValue::from_static("commands.list"),
            false,
        ),
        (
            "name mismatch",
            "tools/call",
            axum::http::HeaderValue::from_static("jobs.cancel"),
            false,
        ),
        (
            "duplicate method",
            "tools/call",
            axum::http::HeaderValue::from_static("commands.list"),
            true,
        ),
        (
            "non-ASCII name",
            "tools/call",
            axum::http::HeaderValue::from_bytes(b"\xff").unwrap(),
            false,
        ),
    ] {
        let mut request = modern()
            .header("Mcp-Method", method)
            .header("Mcp-Name", name);
        if duplicate_method {
            request = request.header("Mcp-Method", method);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{label}");
        let error: Value = response.json().await.unwrap();
        assert_eq!(error["id"], 2, "{label}");
        assert_eq!(error["error"]["code"], -32020, "{label}");
    }

    // A public listener's lifetime is separate from its native owner. This
    // fixture has no media engine and makes no accepted-media-job claim.
    listener_stop.cancel();
    assert!(!owner.stop.is_cancelled());
    assert_eq!(
        client
            .get(format!("{endpoint}/health"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert!(
        owner
            .service
            .dispatch(
                owner.service.owner(),
                commands::Request::query("commands.list", json!({})),
            )
            .await
            .ok
    );
    task.abort();
    private_credential_self_release_preserves_admission_and_survivors().await;
    native_one_shot_lifecycle_uses_real_private_routes().await;
}

#[cfg(feature = "desktop")]
async fn native_credential_delivery_retains_the_selected_task(
    owner: &Owner,
    root: &std::path::Path,
) {
    use crate::{client::NativeClient, desktop::credentials::Delivery};
    use sha2::{Digest, Sha256};

    let count = || {
        owner
            .service
            .store
            .rows::<Value>("credential/", 10000)
            .unwrap()
            .len()
    };
    let original = count();
    let native = NativeClient::for_test_owner(owner.record.clone(), None, false).unwrap();
    let scoped =
        NativeClient::for_test_owner(owner.record.clone(), Some("agent".into()), false).unwrap();
    let output = root.join("desktop-token-fixture").join("token");
    let delivery = Delivery::default();
    let runtime = tokio::runtime::Handle::current();
    let request =
        || commands::Request::query("access.credentials.issue", json!({"profile":"agent"}));
    for (client, path, code) in [
        (native.clone(), None, "CANCELLED"),
        (scoped, Some(output.clone()), "PERMISSION_DENIED"),
    ] {
        let (send, mut receive) = tokio::sync::oneshot::channel();
        delivery.start(
            &runtime,
            client,
            request(),
            path,
            Box::new(move |result| {
                let _ = send.send(result);
            }),
        );
        assert_eq!(
            receive.try_recv().unwrap().unwrap().error.unwrap().code,
            code
        );
        assert_eq!(count(), original);
        assert!(!output.exists());
    }

    let (send, mut receive) = tokio::sync::oneshot::channel();
    delivery.start(
        &runtime,
        native.clone(),
        request(),
        Some(output.clone()),
        Box::new(move |result| {
            let _ = send.send(result);
        }),
    );
    tokio::time::timeout(Duration::from_secs(10), delivery.finish())
        .await
        .unwrap();
    let response = receive.try_recv().unwrap().unwrap();
    assert!(response.ok);
    let metadata = response.result.unwrap();
    let saved = nw_platform::security::read_private(&output, 256).unwrap();
    assert_eq!(metadata["token_id"], hex::encode(Sha256::digest(&saved)));
    assert!(metadata.get("bearer").is_none());
    assert_eq!(count(), original + 1);

    let (send, mut receive) = tokio::sync::oneshot::channel();
    delivery.start(
        &runtime,
        native,
        request(),
        Some(output.clone()),
        Box::new(move |result| {
            let _ = send.send(result);
        }),
    );
    tokio::time::timeout(Duration::from_secs(10), delivery.finish())
        .await
        .unwrap();
    assert_eq!(
        receive.try_recv().unwrap().unwrap().error.unwrap().code,
        "OUTPUT_COLLISION"
    );
    assert_eq!(
        nw_platform::security::read_private(&output, 256).unwrap(),
        saved
    );
    assert_eq!(count(), original + 1);
}

async fn lost_credential_reply_is_never_reissued(
    owner: &Owner,
    root: &std::path::Path,
    command_attempts: &AtomicUsize,
    discard_reply: &AtomicUsize,
) {
    let credentials = || {
        owner
            .service
            .store
            .rows::<Value>("credential/", 10000)
            .unwrap()
            .len()
    };
    let before = credentials();
    let attempts = command_attempts.load(Ordering::Acquire);
    let native =
        crate::client::NativeClient::for_test_owner(owner.record.clone(), None, false).unwrap();
    let request = commands::Request::query("access.credentials.issue", json!({"profile":"agent"}));
    let output = root.join("lost-credential-fixture").join("token");
    discard_reply.store(1, Ordering::Release);
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        crate::access::credential_file::deliver(
            &native,
            &request,
            &output,
            &CancellationToken::new(),
        ),
    )
    .await
    .unwrap();
    let Err(error) = result else {
        panic!("A discarded credential response cannot authorize file delivery");
    };
    assert_eq!(
        error.downcast_ref::<nw_domain::DomainError>().unwrap().code,
        "TRANSPORT_ERROR"
    );
    assert_eq!(discard_reply.load(Ordering::Acquire), 0);
    assert_eq!(command_attempts.load(Ordering::Acquire), attempts + 1);
    assert_eq!(credentials(), before + 1);
    assert!(!output.exists());
}

async fn scoped_authentication_failure_retains_the_bearer(
    owner: &Owner,
    client: &reqwest::Client,
    endpoint: &str,
    token: &str,
) {
    use sha2::{Digest, Sha256};

    let key = format!(
        "credential/{}",
        hex::encode(Sha256::digest(token.as_bytes()))
    );
    let store = &owner.service.store;
    let original: Value = store.get(&key).unwrap().unwrap();
    let call = || client.get(format!("{endpoint}/health")).bearer_auth(token);

    store
        .put(&key, &json!({"fixture":"invalid typed credential"}))
        .unwrap();
    let fault = call().send().await.unwrap();
    assert_eq!(fault.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        fault.json::<Value>().await.unwrap(),
        json!({"error": {
            "code":"AUTHENTICATION_UNAVAILABLE",
            "message":"Owner could not verify the scoped credential"
        }}),
    );

    let mut revoked = original.clone();
    revoked["revoked"] = json!(true);
    store.put(&key, &revoked).unwrap();
    let denied = call().send().await.unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        denied.json::<Value>().await.unwrap()["error"]["code"],
        "AUTHENTICATION_REQUIRED"
    );

    store.put(&key, &original).unwrap();
    assert_eq!(call().send().await.unwrap().status(), StatusCode::OK);
}
