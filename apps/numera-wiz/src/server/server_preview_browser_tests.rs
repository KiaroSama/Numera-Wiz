//! Deterministic offline coverage tests for browser pairing/headers, program_preview helpers,
//! retained_segment delivery, and artifact HTTP validation paths.
use super::*;
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Extension, OriginalUri, Path, State},
    http::{HeaderMap, HeaderValue, Method, Request as HttpRequest, StatusCode, Uri, header},
    middleware,
    routing::get,
};
use bytes::Bytes;
use http_body::Body as HttpBody;
use nw_domain::{
    DomainError,
    preview::{ProgramPlaybackRequest, ProgramPreviewResolution, ProgramSegmentInput},
    projects::{EntityId, ProjectId, Revision},
    time::{Rational, TimeRange},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::Ipv4Addr,
    pin::Pin,
    sync::{
        Arc, Mutex as SyncMutex,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context as TaskContext, Poll, Waker},
    time::{Duration, Instant},
};
use tokio::{
    net::TcpListener,
    sync::{Mutex, Semaphore},
};
use tokio_util::sync::CancellationToken;

const EXPECTED_CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; script-src-attr 'none'; style-src 'self'; style-src-attr 'unsafe-inline'; img-src 'self' blob:; media-src 'self' blob:; connect-src 'self'; font-src 'self'; worker-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";

async fn test_owner() -> (tempfile::TempDir, Arc<Owner>, String, String) {
    let data = tempfile::tempdir().expect("tempdir");
    let service = Service::open(data.path().to_owned(), None)
        .await
        .expect("open service");
    let port = 43222;
    let origin = format!("http://127.0.0.1:{port}");
    let token = service
        .credential_for_origin("browser", Some(origin.clone()))
        .expect("issue browser token");
    let record = OwnerRecord {
        canonical_root: "unit-preview-browser-coverage".into(),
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
    (data, owner, origin, token)
}

fn auth(
    owner: &Arc<Owner>,
    origin: Option<String>,
    token: Option<String>,
    listener_stop: CancellationToken,
) -> artifacts::DownloadAuthority {
    let context = owner.service.profile_context("browser").expect("ctx");
    artifacts::DownloadAuthority {
        owner: Arc::clone(owner),
        token,
        origin,
        context,
        listener_stop,
    }
}

fn sample_playback() -> ProgramPlaybackRequest {
    ProgramPlaybackRequest {
        project_id: ProjectId::parse(uuid::Uuid::new_v4().to_string()).expect("project id"),
        selection: ProgramSegmentInput {
            sequence_id: EntityId::parse(uuid::Uuid::new_v4().to_string()).expect("seq id"),
            revision: Revision::parse("1").expect("rev"),
            range: TimeRange {
                start: Rational::ZERO,
                end: Rational::new(1, 1).expect("end"),
            },
            resolution: ProgramPreviewResolution::Compact,
        },
    }
}

async fn resp_json(response: Response) -> (StatusCode, HeaderMap, Value) {
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("body");
    (
        status,
        headers,
        serde_json::from_slice(&bytes).expect("json"),
    )
}

async fn spawn_router(app: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("client")
}

fn hex_proof(byte: u8) -> String {
    format!("{byte:02x}").repeat(32)
}

fn hdr_eq(headers: &HeaderMap, name: &'static str, expected: &str) {
    assert_eq!(
        headers.get(name).and_then(|v| v.to_str().ok()),
        Some(expected)
    );
}

fn assert_err(st: StatusCode, body: &Value, expected: StatusCode, code: &str) {
    assert_eq!((st, body["error"]["code"].as_str()), (expected, Some(code)));
}

async fn post_exchange(
    client: &reqwest::Client,
    url: &str,
    origin: Option<&str>,
    proof: &str,
) -> (StatusCode, Value) {
    let mut req = client.post(url).json(&json!({"proof": proof}));
    if let Some(o) = origin {
        req = req.header("Origin", o);
    }
    let resp = req.send().await.expect("exchange send");
    let st = resp.status();
    (st, resp.json().await.expect("exchange json"))
}

fn get_with(headers: &[(&str, HeaderValue)]) -> HttpRequest<Body> {
    let mut b = HttpRequest::builder()
        .method(Method::GET)
        .uri("/api/v1/artifacts/id/bytes");
    for (k, v) in headers {
        b = b.header(*k, v.clone());
    }
    b.body(Body::empty()).expect("req")
}

#[tokio::test]
async fn browser_secure_headers_enforce_host_origin_csp_and_cache_control() {
    let app = Router::new()
        .route("/plain", get(|| async { (StatusCode::OK, "ok") }))
        .route(
            "/cached",
            get(|| async {
                (
                    StatusCode::OK,
                    [(header::CACHE_CONTROL, "public, max-age=60")],
                    "cached",
                )
            }),
        )
        .layer(middleware::from_fn_with_state(
            browser::OriginGuard {
                host: "127.0.0.1:43222".into(),
                origin: "http://127.0.0.1:43222".into(),
            },
            browser::secure_headers,
        ));
    let (endpoint, handle) = spawn_router(app).await;
    let client = http_client();

    let wrong_host = client
        .get(format!("{endpoint}/plain"))
        .header("Host", "evil.example")
        .send()
        .await
        .expect("wrong host");
    assert_eq!(wrong_host.status(), StatusCode::FORBIDDEN);
    hdr_eq(wrong_host.headers(), "x-content-type-options", "nosniff");
    hdr_eq(
        wrong_host.headers(),
        "content-security-policy",
        EXPECTED_CSP,
    );
    hdr_eq(wrong_host.headers(), "cache-control", "no-store");
    assert_eq!(
        wrong_host.json::<Value>().await.unwrap()["error"]["code"],
        "HOST_DENIED"
    );

    for bad_origin in ["null", "http://127.0.0.1:9999"] {
        let resp = client
            .get(format!("{endpoint}/plain"))
            .header("Host", "127.0.0.1:43222")
            .header("Origin", bad_origin)
            .send()
            .await
            .expect("bad origin");
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            resp.json::<Value>().await.unwrap()["error"]["code"],
            "ORIGIN_DENIED"
        );
    }

    let ok_plain = client
        .get(format!("{endpoint}/plain"))
        .header("Host", "127.0.0.1:43222")
        .send()
        .await
        .expect("ok plain");
    assert_eq!(ok_plain.status(), StatusCode::OK);
    hdr_eq(ok_plain.headers(), "cache-control", "no-store");

    let ok_cached = client
        .get(format!("{endpoint}/cached"))
        .header("Host", "127.0.0.1:43222")
        .header("Origin", "http://127.0.0.1:43222")
        .send()
        .await
        .expect("ok cached");
    assert_eq!(ok_cached.status(), StatusCode::OK);
    hdr_eq(ok_cached.headers(), "cache-control", "public, max-age=60");
    hdr_eq(ok_cached.headers(), "content-security-policy", EXPECTED_CSP);
    handle.abort();
}

#[tokio::test]
async fn browser_create_pairing_and_exchange_cover_all_guard_and_admission_branches() {
    let (_data, owner, origin, _token) = test_owner().await;

    #[cfg(not(feature = "embedded-web"))]
    {
        let input = serde_json::from_value(json!({"profile": "browser"})).expect("input");
        let (st, _, body) =
            resp_json(browser::create_pairing(State(Arc::clone(&owner)), Json(input)).await).await;
        assert_err(
            st,
            &body,
            StatusCode::SERVICE_UNAVAILABLE,
            "WEB_ASSETS_MISSING",
        );
    }

    let (endpoint, handle) = spawn_router(browser::routes(Arc::clone(&owner))).await;
    let client = http_client();
    let url = format!("{endpoint}/api/v1/pairing/exchange");

    // Invalid length, non-hex, and well-formed absent proof.
    for bad in ["abcd".to_owned(), "z".repeat(64), hex_proof(0x11)] {
        let (st, body) = post_exchange(&client, &url, Some(&origin), &bad).await;
        assert_err(st, &body, StatusCode::UNAUTHORIZED, "PAIRING_INVALID");
    }

    // Malformed / duplicate-key JSON and oversized body rejected by bootstrap_admit.
    for raw in [r#"{not-json"#, r#"{"proof":"a","proof":"b"}"#] {
        let resp = client
            .post(&url)
            .header("Content-Type", "application/json")
            .body(raw)
            .send()
            .await
            .expect("bad json");
        let st = resp.status();
        let body: Value = resp.json().await.expect("json");
        assert_err(st, &body, StatusCode::BAD_REQUEST, "VALIDATION_ERROR");
    }
    let oversized = format!(r#"{{"proof":"{}"}}"#, "a".repeat(17_000));
    let resp = client
        .post(&url)
        .header("Content-Type", "application/json")
        .body(oversized)
        .send()
        .await
        .expect("oversized");
    let st = resp.status();
    let body: Value = resp.json().await.expect("json");
    assert_err(st, &body, StatusCode::PAYLOAD_TOO_LARGE, "RESOURCE_LIMIT");

    // Cancelled listener, expired proof, origin mismatch, missing profile.
    let stopped_listener = CancellationToken::new();
    stopped_listener.cancel();
    let cases = [
        (0x22, "browser", origin.as_str(), 60i64, stopped_listener),
        (
            0x33,
            "browser",
            origin.as_str(),
            -1i64,
            CancellationToken::new(),
        ),
        (
            0x44,
            "browser",
            "http://127.0.0.1:9999",
            60i64,
            CancellationToken::new(),
        ),
        (
            0x55,
            "does-not-exist",
            origin.as_str(),
            60i64,
            CancellationToken::new(),
        ),
    ];
    for (byte, profile, req_origin, ttl, stop) in cases {
        let proof = hex_proof(byte);
        let expires = if ttl >= 0 {
            Instant::now() + Duration::from_secs(ttl as u64)
        } else {
            Instant::now() - Duration::from_secs(1)
        };
        owner.pairing.lock().await.insert(
            proof.clone(),
            browser::Pairing::test_new(profile.into(), origin.clone(), expires, stop),
        );
        let (st, body) = post_exchange(&client, &url, Some(req_origin), &proof).await;
        assert_err(st, &body, StatusCode::UNAUTHORIZED, "PAIRING_INVALID");
        assert!(!owner.pairing.lock().await.contains_key(&proof));
    }

    // Valid one-use exchange succeeds, replay fails.
    let p_valid = hex_proof(0x66);
    owner.pairing.lock().await.insert(
        p_valid.clone(),
        browser::Pairing::test_new(
            "browser".into(),
            origin.clone(),
            Instant::now() + Duration::from_secs(60),
            CancellationToken::new(),
        ),
    );
    let (st, exchanged) = post_exchange(&client, &url, Some(&origin), &p_valid).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(exchanged["expires_in_seconds"], 28800);
    assert_eq!(exchanged["root_id"], owner.record.root_id);
    assert_eq!(exchanged["epoch"], owner.record.epoch);
    assert!(exchanged["bearer"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(
        exchanged["principal"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );

    let (st, _) = post_exchange(&client, &url, Some(&origin), &p_valid).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Wait briefly for ActiveBody drop to return the permit, then saturate.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while owner.slots.available_permits() < 32 && tokio::time::Instant::now() < deadline {
        tokio::task::yield_now().await;
    }
    let permits = owner
        .slots
        .clone()
        .acquire_many_owned(32)
        .await
        .expect("slots");
    let (st, body) = post_exchange(&client, &url, Some(&origin), &hex_proof(0x77)).await;
    assert_err(st, &body, StatusCode::SERVICE_UNAVAILABLE, "RESOURCE_LIMIT");
    drop(permits);

    // Stopped owner -> 503 OWNER_STOPPING.
    owner.stop.cancel();
    let (st, body) = post_exchange(&client, &url, Some(&origin), &hex_proof(0x88)).await;
    assert_err(st, &body, StatusCode::SERVICE_UNAVAILABLE, "OWNER_STOPPING");

    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while (owner.active.load(Ordering::Acquire) != 0
        || owner.public_active.load(Ordering::Acquire) != 0)
        && tokio::time::Instant::now() < deadline
    {
        tokio::task::yield_now().await;
    }
    assert_eq!(owner.active.load(Ordering::Acquire), 0);
    assert_eq!(owner.public_active.load(Ordering::Acquire), 0);
    handle.abort();
}

#[tokio::test]
async fn program_preview_helpers_and_body_enforce_authority_and_monitor_binding() {
    let (_data, owner, origin, token) = test_owner().await;
    let valid = auth(
        &owner,
        Some(origin.clone()),
        Some(token.clone()),
        CancellationToken::new(),
    );
    let private_ipc = auth(&owner, None, None, CancellationToken::new());
    let wrong_origin = auth(
        &owner,
        Some("http://127.0.0.1:9999".into()),
        Some(token.clone()),
        CancellationToken::new(),
    );
    let stopped_tok = CancellationToken::new();
    stopped_tok.cancel();
    let stopped = auth(&owner, Some(origin), Some(token), stopped_tok);

    assert!(
        program_preview::transport_grant(private_ipc.clone())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        program_preview::transport_grant(valid.clone())
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        program_preview::transport_grant(stopped.clone())
            .await
            .err()
            .unwrap()
            .code,
        "OWNER_STOPPING"
    );
    assert!(
        program_preview::check_authority(private_ipc.clone())
            .await
            .is_ok()
    );
    assert!(
        program_preview::check_authority(valid.clone())
            .await
            .is_ok()
    );
    assert_eq!(
        program_preview::check_authority(wrong_origin.clone())
            .await
            .unwrap_err()
            .code,
        "AUTHENTICATION_REQUIRED"
    );

    let mut mismatch = valid.clone();
    mismatch.context.principal = "other-principal".into();
    assert_eq!(
        program_preview::check_authority(mismatch)
            .await
            .unwrap_err()
            .code,
        "AUTHENTICATION_REQUIRED"
    );

    let frame = program_preview::frame_under_authority(
        &valid,
        program_preview::ProgramPart::Data(Bytes::from_static(b"mp4")),
    )
    .expect("frame")
    .expect("some");
    assert_eq!(frame.into_data().expect("data").as_ref(), b"mp4");
    assert!(
        program_preview::frame_under_authority(&valid, program_preview::ProgramPart::End)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        program_preview::frame_under_authority(
            &stopped,
            program_preview::ProgramPart::Data(Bytes::from_static(b"mp4"))
        )
        .unwrap_err()
        .code,
        "OWNER_STOPPING"
    );

    let b1 = program_preview::monitor_binding(&valid);
    assert_eq!(b1, program_preview::monitor_binding(&valid));
    assert_ne!(b1, program_preview::monitor_binding(&wrong_origin));
    assert_ne!(b1, program_preview::monitor_binding(&private_ipc));

    let mut cx = TaskContext::from_waker(Waker::noop());
    let mut ended = program_preview::ProgramBody::for_test(valid.clone(), true);
    assert!(ended.is_end_stream());
    assert!(matches!(
        Pin::new(&mut ended).poll_frame(&mut cx),
        Poll::Ready(None)
    ));

    let mut body_stopped = program_preview::ProgramBody::for_test(stopped, false);
    assert!(!body_stopped.is_end_stream());
    match Pin::new(&mut body_stopped).poll_frame(&mut cx) {
        Poll::Ready(Some(Err(err))) => assert!(err.to_string().contains("OWNER_STOPPING")),
        other => panic!("expected OWNER_STOPPING, got {other:?}"),
    }
    assert!(body_stopped.is_end_stream());

    let mut body_fail = program_preview::ProgramBody::for_test(valid, false);
    match body_fail.fail_for_test(DomainError::new("STREAM_ABORTED", "aborted")) {
        Poll::Ready(Some(Err(err))) => assert!(err.to_string().contains("STREAM_ABORTED")),
        other => panic!("expected STREAM_ABORTED, got {other:?}"),
    }
    assert!(body_fail.is_end_stream());

    let uri = |s: &str| OriginalUri(s.parse::<Uri>().expect("uri"));
    let (st, _, body) = resp_json(
        program_preview::open(
            State(Arc::clone(&owner)),
            Extension(private_ipc),
            uri("/api/v1/previews/program"),
            None,
            HeaderMap::new(),
            Json(sample_playback()),
        )
        .await,
    )
    .await;
    assert_err(st, &body, StatusCode::NOT_FOUND, "OBJECT_NOT_FOUND");

    let mid = uuid::Uuid::new_v4();
    let muri = format!("/api/v1/previews/program/{mid}/monitor");
    let (st, hdr, body) = resp_json(
        program_preview::refresh_monitor(Path(mid), Extension(wrong_origin.clone()), uri(&muri))
            .await,
    )
    .await;
    assert_err(
        st,
        &body,
        StatusCode::UNAUTHORIZED,
        "AUTHENTICATION_REQUIRED",
    );
    hdr_eq(
        &hdr,
        program_preview::TEST_MONITOR_DECISION,
        "AUTHENTICATION_REQUIRED",
    );

    let (st, hdr, body) = resp_json(
        program_preview::close_monitor(Path(mid), Extension(wrong_origin), uri(&muri)).await,
    )
    .await;
    assert_err(
        st,
        &body,
        StatusCode::UNAUTHORIZED,
        "AUTHENTICATION_REQUIRED",
    );
    assert!(hdr.get(program_preview::TEST_MONITOR_DECISION).is_none());
}

#[tokio::test]
async fn retained_segment_and_artifacts_handlers_reject_invalid_requests_and_map_statuses() {
    let (_data, owner, origin, token) = test_owner().await;
    let valid = auth(
        &owner,
        Some(origin.clone()),
        Some(token.clone()),
        CancellationToken::new(),
    );
    let bad_token = auth(
        &owner,
        Some(origin.clone()),
        Some("bad-token".into()),
        CancellationToken::new(),
    );
    let private_ipc = auth(&owner, None, None, CancellationToken::new());
    let stopped_tok = CancellationToken::new();
    stopped_tok.cancel();
    let stopped = auth(&owner, Some(origin), Some(token), stopped_tok);

    for (code, expected) in [
        ("OBJECT_NOT_FOUND", StatusCode::NOT_FOUND),
        ("ARTIFACT_UNAVAILABLE", StatusCode::NOT_FOUND),
        ("ARTIFACT_CHANGED", StatusCode::PRECONDITION_FAILED),
        ("PERMISSION_DENIED", StatusCode::FORBIDDEN),
        ("RESOURCE_LIMIT", StatusCode::SERVICE_UNAVAILABLE),
        ("AUTHENTICATION_REQUIRED", StatusCode::UNAUTHORIZED),
        ("OWNER_STOPPING", StatusCode::BAD_REQUEST),
        ("COMPONENT_UNAVAILABLE", StatusCode::BAD_REQUEST),
    ] {
        let (st, hdr, body) =
            resp_json(artifacts::rejected(DomainError::new(code, "detail"))).await;
        assert_err(st, &body, expected, code);
        hdr_eq(&hdr, "cache-control", "no-store");
    }

    let r416 = artifacts::unsatisfiable_range(42);
    assert_eq!(r416.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    hdr_eq(r416.headers(), "content-range", "bytes */42");
    hdr_eq(r416.headers(), "cache-control", "no-store");
    assert!(
        artifacts::body_error(DomainError::new("PERMISSION_DENIED", "no"))
            .to_string()
            .contains("PERMISSION_DENIED")
    );

    let req = |method: Method, uri: &str| {
        HttpRequest::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .expect("req")
    };
    let call_recv = |owner: &Arc<Owner>,
                     id: &str,
                     authority: artifacts::DownloadAuthority,
                     r: HttpRequest<Body>| {
        artifacts::receive(
            State(Arc::clone(owner)),
            Path(id.to_owned()),
            Extension(authority),
            r,
        )
    };

    for bad_req in [
        req(Method::POST, "/api/v1/previews/s/mp4"),
        req(Method::GET, "/api/v1/previews/s/mp4?download=1"),
    ] {
        let (st, _, body) = resp_json(
            artifacts::preview_segment(
                State(Arc::clone(&owner)),
                Path("s".into()),
                Extension(valid.clone()),
                bad_req,
            )
            .await,
        )
        .await;
        assert_err(st, &body, StatusCode::BAD_REQUEST, "VALIDATION_ERROR");
    }

    let missing_id = uuid::Uuid::new_v4().to_string();
    for (authority, expected_status, expected_code) in [
        (stopped, StatusCode::BAD_REQUEST, "OWNER_STOPPING"),
        (
            bad_token.clone(),
            StatusCode::UNAUTHORIZED,
            "AUTHENTICATION_REQUIRED",
        ),
        (valid.clone(), StatusCode::NOT_FOUND, "OBJECT_NOT_FOUND"),
        (private_ipc, StatusCode::NOT_FOUND, "OBJECT_NOT_FOUND"),
    ] {
        let (st, _, body) = resp_json(
            artifacts::preview_segment(
                State(Arc::clone(&owner)),
                Path(missing_id.clone()),
                Extension(authority),
                req(Method::GET, "/api/v1/previews/s/mp4"),
            )
            .await,
        )
        .await;
        assert_err(st, &body, expected_status, expected_code);
    }

    let etag_a = HeaderValue::from_str(&format!("\"{}\"", "a".repeat(64))).unwrap();
    let etag_b = HeaderValue::from_str(&format!("\"{}\"", "b".repeat(64))).unwrap();
    let bad_requests = [
        (
            req(Method::GET, "/api/v1/artifacts/id/bytes?q=1"),
            valid.clone(),
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
        ),
        (
            req(Method::POST, "/api/v1/artifacts/id/bytes"),
            valid.clone(),
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
        ),
        (
            get_with(&[("if-match", HeaderValue::from_static("weak"))]),
            valid.clone(),
            StatusCode::PRECONDITION_FAILED,
            "ARTIFACT_CHANGED",
        ),
        (
            get_with(&[
                ("range", HeaderValue::from_static("bytes=0-1")),
                ("range", HeaderValue::from_static("bytes=2-3")),
            ]),
            valid.clone(),
            StatusCode::BAD_REQUEST,
            "INVALID_RANGE",
        ),
        (
            get_with(&[("if-match", etag_a.clone()), ("if-match", etag_b)]),
            valid.clone(),
            StatusCode::BAD_REQUEST,
            "INVALID_RANGE",
        ),
        (
            get_with(&[("range", HeaderValue::from_bytes(b"bytes=\xff-1").unwrap())]),
            valid.clone(),
            StatusCode::BAD_REQUEST,
            "INVALID_RANGE",
        ),
        (
            get_with(&[
                ("range", HeaderValue::from_static("bytes=0-3")),
                ("if-match", etag_a),
            ]),
            valid.clone(),
            StatusCode::NOT_FOUND,
            "OBJECT_NOT_FOUND",
        ),
        (
            get_with(&[]),
            bad_token,
            StatusCode::UNAUTHORIZED,
            "AUTHENTICATION_REQUIRED",
        ),
    ];
    for (r, authority, expected_status, expected_code) in bad_requests {
        let (st, _, body) = resp_json(call_recv(&owner, &missing_id, authority, r).await).await;
        assert_err(st, &body, expected_status, expected_code);
    }

    owner.stop.cancel();
    let (st, _, body) =
        resp_json(artifacts::retained_segment::response(owner, valid, missing_id).await).await;
    assert_err(st, &body, StatusCode::BAD_REQUEST, "OWNER_STOPPING");
}
