//! Owner HTTP routes, request admission, and scoped credential handling.
use super::{listener::PublicRoute, *};
use axum::routing::get;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use serde::Serialize;

mod scoped_auth;

const HTTP_PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct Auth {
    owner: Arc<Owner>,
    host: String,
    origin: String,
    public_idle: Option<Arc<SyncMutex<Instant>>>,
    listener_stop: CancellationToken,
}
#[derive(Deserialize, Serialize)]
struct LeaseInput {
    id: String,
    #[serde(default)]
    release: bool,
    #[serde(default)]
    public: bool,
    listener_id: Option<uuid::Uuid>,
}
#[derive(Deserialize)]
struct PublicInput {
    port: u16,
}
#[derive(Clone)]
struct ReleaseBearer(String);
#[derive(Clone)]
struct CommandCompleted;

pub(super) async fn admit_work(
    owner: &Owner,
    listener_stop: &CancellationToken,
    permit: OwnedSemaphorePermit,
    private: bool,
    expires: tokio::time::Instant,
) -> std::result::Result<Work, Box<Response>> {
    let _leases = match tokio::time::timeout_at(expires, owner.leases.lock()).await {
        Ok(leases) if tokio::time::Instant::now() < expires => leases,
        _ => {
            return Err(Box::new(failure(
                StatusCode::REQUEST_TIMEOUT,
                "REQUEST_TIMEOUT",
                "Owner request admission deadline exceeded",
            )));
        }
    };
    if owner.stop.is_cancelled() || listener_stop.is_cancelled() {
        return Err(Box::new(failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "OWNER_STOPPING",
            "Reconnect to a compatible owner",
        )));
    }
    owner.active.fetch_add(1, Ordering::AcqRel);
    if !private {
        owner.public_active.fetch_add(1, Ordering::AcqRel);
    }
    Ok(Work {
        active: owner.active.clone(),
        public: (!private).then(|| owner.public_active.clone()),
        public_mcp: None,
        _permit: permit,
    })
}

async fn authenticate(State(auth): State<Auth>, mut request: Request, next: Next) -> Response {
    let private = auth.public_idle.is_none();
    let private_release = private
        && request.method() == axum::http::Method::POST
        && request.uri().path() == "/internal/credential/release";
    let permit = match auth.owner.slots.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            let mut response = failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "RESOURCE_LIMIT",
                "HTTP admission capacity reached",
            );
            if private_release {
                response.headers_mut().insert(
                    crate::client::CREDENTIAL_RELEASE_ADMISSION_REFUSED,
                    header::HeaderValue::from_static("1"),
                );
            }
            return response;
        }
    };

    if request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        != Some(auth.host.as_str())
    {
        return failure(
            StatusCode::FORBIDDEN,
            "HOST_DENIED",
            "Unexpected exact Host",
        );
    }
    if let Some(origin) = request.headers().get(header::ORIGIN)
        && origin.to_str().ok() != Some(auth.origin.as_str())
    {
        return failure(
            StatusCode::FORBIDDEN,
            "ORIGIN_DENIED",
            "Unexpected or null Origin",
        );
    }
    let expires = tokio::time::Instant::now() + HTTP_PREFLIGHT_TIMEOUT;
    let supplied = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_owned();
    let download_token = supplied.clone();
    let (context, permit) = if private
        && bool::from(
            supplied
                .as_bytes()
                .ct_eq(auth.owner.record.bearer.as_bytes()),
        ) {
        (auth.owner.service.owner(), permit)
    } else {
        let service = auth.owner.service.clone();
        let origin = if private {
            None
        } else {
            Some(auth.origin.clone())
        };
        let active = !request.uri().path().ends_with("/lease") && request.uri().path() != "/health";
        match scoped_auth::authenticate(
            permit,
            move || service.authenticate_at(&supplied, origin.as_deref(), active),
            tokio::time::sleep_until(expires),
        )
        .await
        {
            Ok(admitted) => admitted,
            Err(response) => return *response,
        }
    };
    let mut work =
        match admit_work(&auth.owner, &auth.listener_stop, permit, private, expires).await {
            Ok(work) => work,
            Err(response) => return *response,
        };
    if request.uri().path().starts_with("/internal/")
        && context.profile.is_some()
        && !private_release
    {
        return failure(
            StatusCode::FORBIDDEN,
            "PERMISSION_DENIED",
            "Internal controls require native owner authority",
        );
    }
    if request.headers().contains_key("Mcp-Session-Id") {
        return failure(
            StatusCode::BAD_REQUEST,
            "INVALID_SESSION",
            "This endpoint uses official stateless MCP profiles",
        );
    }
    if request.method() == axum::http::Method::POST {
        let (parts, body) = request.into_parts();
        let bytes = match tokio::time::timeout(
            HTTP_PREFLIGHT_TIMEOUT,
            axum::body::to_bytes(body, commands::MAX_COMMAND_BYTES),
        )
        .await
        {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(_)) => {
                return failure(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "RESOURCE_LIMIT",
                    "Request exceeds 1 MiB",
                );
            }
            Err(_) => {
                return failure(
                    StatusCode::REQUEST_TIMEOUT,
                    "REQUEST_TIMEOUT",
                    "Request body deadline exceeded",
                );
            }
        };
        let value = match commands::decode_json(&bytes) {
            Ok(value) => value,
            Err(_) => {
                return failure(
                    StatusCode::BAD_REQUEST,
                    "VALIDATION_ERROR",
                    "Invalid or ambiguous JSON request",
                );
            }
        };
        if private_release && value != json!({}) {
            return failure(
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
                "Scoped credential release requires an empty object",
            );
        }
        request = Request::from_parts(parts, axum::body::Body::from(bytes));
    }
    if private_release {
        request
            .extensions_mut()
            .insert(ReleaseBearer(download_token));
    } else if request.uri().path().starts_with("/api/v1/artifacts/")
        || request.uri().path().starts_with("/api/v1/previews/")
        || (private
            && request
                .uri()
                .path()
                .starts_with("/internal/native-previews"))
    {
        request
            .extensions_mut()
            .insert(artifacts::DownloadAuthority {
                owner: auth.owner.clone(),
                token: context.profile.as_ref().map(|_| download_token),
                origin: (!private).then(|| auth.origin.clone()),
                context: context.clone(),
                listener_stop: auth.listener_stop.clone(),
            });
    }
    request.extensions_mut().insert(context);
    request.extensions_mut().insert(PublicRoute(!private));
    let deadline = if request.method() == axum::http::Method::PUT
        && request.uri().path().starts_with("/api/v1/uploads/")
    {
        900
    } else if private
        && request
            .uri()
            .path()
            .starts_with("/internal/native-previews/")
    {
        nw_domain::preview::native_wire::LIVE_STREAM_TIMEOUT.as_secs()
    } else if request.uri().path() == "/api/v1/previews/program" {
        nw_domain::preview::PROGRAM_PLAYBACK_MAX_SECONDS as u64 + 65
    } else {
        130
    };
    let expires = tokio::time::Instant::now() + Duration::from_secs(deadline);
    let path = request.uri().path();
    let credential_post = private
        && request.method() == axum::http::Method::POST
        && matches!(
            path,
            "/internal/credential" | "/internal/credential/release"
        );
    if let Some(idle) = &auth.public_idle
        && (path == "/mcp" || path.starts_with("/mcp/"))
        && request.method() == axum::http::Method::POST
    {
        let completion = PublicMcpCompletion {
            owner: auth.owner.clone(),
            listener_idle: idle.clone(),
            deadline: expires,
            completed: Arc::new(std::sync::OnceLock::new()),
        };
        request.extensions_mut().insert(completion.clone());
        work.public_mcp = Some(completion);
    }
    let work = Arc::new(work);
    if credential_post {
        request.extensions_mut().insert(work.clone());
        request.extensions_mut().insert(expires);
    }
    bounded_response(
        next.run(request),
        expires,
        work,
        &auth.owner.idle_since,
        auth.public_idle.as_deref(),
    )
    .await
}

async fn bounded_response(
    handler: impl std::future::Future<Output = Response>,
    expires: tokio::time::Instant,
    work: Arc<Work>,
    owner_idle: &SyncMutex<Instant>,
    listener_idle: Option<&SyncMutex<Instant>>,
) -> Response {
    let response = tokio::time::timeout_at(expires, handler).await;
    let completed = tokio::time::Instant::now();
    let response = match response {
        Ok(response) if completed < expires => response,
        Ok(_) | Err(_) => {
            return failure(
                StatusCode::REQUEST_TIMEOUT,
                "REQUEST_TIMEOUT",
                "Bounded request deadline exceeded",
            );
        }
    };
    let (mut parts, body) = response.into_parts();
    if parts.extensions.remove::<CommandCompleted>().is_some() {
        refresh_idle_clocks(owner_idle, listener_idle, completed.into_std());
    }
    Response::from_parts(
        parts,
        axum::body::Body::new(ActiveBody::new(body, expires, work)),
    )
}

#[cfg(test)]
pub(super) async fn handler_timeout_keeps_its_json_body() {
    scoped_auth::verify_permit_survives_unfinished_authentication().await;
    scoped_auth::verify_credential_worker_retains_admission().await;
    response_body::verify_stalled_response_releases_work().await;
    let active = Arc::new(AtomicUsize::new(0));
    let slots = Arc::new(Semaphore::new(1));
    let work = || {
        active.fetch_add(1, Ordering::AcqRel);
        Arc::new(Work {
            active: active.clone(),
            public: None,
            public_mcp: None,
            _permit: slots.clone().try_acquire_owned().unwrap(),
        })
    };
    let expires = tokio::time::Instant::now();
    let expired_anchor = Instant::now() - Duration::from_secs(16);
    let owner_idle = SyncMutex::new(expired_anchor);
    let listener_idle = SyncMutex::new(expired_anchor);
    let timeout = tokio::time::timeout(
        Duration::from_secs(2),
        bounded_response(std::future::pending(), expires, work(), &owner_idle, None),
    )
    .await
    .unwrap();
    assert_eq!(timeout.status(), StatusCode::REQUEST_TIMEOUT);
    assert_eq!(timeout.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(active.load(Ordering::Acquire), 0);
    let payload = axum::body::to_bytes(timeout.into_body(), 512)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&payload).unwrap(),
        json!({"error":{"code":"REQUEST_TIMEOUT","message":"Bounded request deadline exceeded"}})
    );

    let mut reply = "Handler response".into_response();
    reply.extensions_mut().insert(CommandCompleted);
    let handler = std::future::ready(reply);
    let late = bounded_response(handler, expires, work(), &owner_idle, Some(&listener_idle)).await;
    assert_eq!(late.status(), StatusCode::REQUEST_TIMEOUT);
    assert_eq!(active.load(Ordering::Acquire), 0);
    assert_eq!(*owner_idle.lock().unwrap(), expired_anchor);
    assert_eq!(*listener_idle.lock().unwrap(), expired_anchor);
    let payload = axum::body::to_bytes(late.into_body(), 512).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&payload).unwrap(),
        json!({"error":{"code":"REQUEST_TIMEOUT","message":"Bounded request deadline exceeded"}})
    );

    let stream = ActiveBody::new(axum::body::Body::from("Admitted body"), expires, work());
    assert!(
        axum::body::to_bytes(axum::body::Body::new(stream), 512)
            .await
            .is_err()
    );
    assert_eq!(active.load(Ordering::Acquire), 0);
}

async fn dispatch(
    State(owner): State<Arc<Owner>>,
    axum::Extension(context): axum::Extension<Context>,
    Json(request): Json<commands::Request>,
) -> Response {
    let substantive = command_counts_as_activity(&request.command.id);
    let response = owner.service.dispatch(context, request).await;
    match serde_json::to_vec(&response) {
        Ok(bytes) if bytes.len() <= 256 * 1024 => {
            let mut reply = ([(header::CONTENT_TYPE, "application/json")], bytes).into_response();
            if substantive && response.ok {
                reply.extensions_mut().insert(CommandCompleted);
            }
            reply
        }
        _ => failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            "RESOURCE_LIMIT",
            "Response exceeds its admitted byte budget",
        ),
    }
}
async fn lease(
    State(owner): State<Arc<Owner>>,
    axum::Extension(context): axum::Extension<Context>,
    axum::Extension(purpose): axum::Extension<PublicRoute>,
    Json(input): Json<LeaseInput>,
) -> Response {
    if owner.service.client_lease_allowed(&context).is_err() {
        return failure(
            StatusCode::FORBIDDEN,
            "PERMISSION_DENIED",
            "Profile does not admit editor-client leases",
        );
    }
    let Ok(id) = uuid::Uuid::parse_str(&input.id) else {
        return failure(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "Client lease ID must be a UUID",
        );
    };
    let id = id.to_string();
    if input.listener_id.is_some()
        && (purpose.0 || context.profile.is_some() || !input.public || input.release)
    {
        return failure(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "A listener identity requires a native public launcher renewal",
        );
    }
    let mut leases = owner.leases.lock().await;
    // Keep the generation guard through the lease update. A credential
    // worker can hold the public lock while private admission needs leases.
    let _listener = if let Some(listener_id) = input.listener_id {
        let Ok(listener) = owner.public.try_lock() else {
            return failure(
                StatusCode::CONFLICT,
                PUBLIC_LISTENER_BUSY,
                "The public listener is busy. Retry the same launcher renewal.",
            );
        };
        if !listener
            .as_ref()
            .is_some_and(|listener| listener.id == listener_id && !listener.stop.is_cancelled())
        {
            return failure(
                StatusCode::CONFLICT,
                "PUBLIC_LISTENER_EXPIRED",
                "The public listener ended. Restart the launcher to issue a fresh credential.",
            );
        }
        Some(listener)
    } else {
        None
    };
    leases.retain(|_, lease| lease.expires > Instant::now());
    if let Some(lease) = leases.get(&id)
        && lease.principal != context.principal
    {
        return failure(
            StatusCode::FORBIDDEN,
            "PERMISSION_DENIED",
            "Another principal owns this lease",
        );
    }
    if input.release {
        leases.remove(&id);
    } else {
        if leases.len() >= 64 && !leases.contains_key(&id) {
            return failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "RESOURCE_LIMIT",
                "Client lease budget reached",
            );
        }
        leases.insert(
            id,
            Lease {
                principal: context.principal,
                profile: context.profile,
                public: purpose.0 || input.public,
                expires: Instant::now() + Duration::from_secs(90),
            },
        );
    }
    Json(json!({"ok":true,"expires_in_seconds":90})).into_response()
}
async fn health(State(owner): State<Arc<Owner>>) -> Json<Value> {
    Json(
        json!({"product":"Numera Wiz","epoch":owner.record.epoch,"root_id":owner.record.root_id,"build":owner.record.build,"registry":owner.record.registry,"ui_source":crate::web_assets::UI_SOURCE}),
    )
}
pub(super) async fn credential(
    State(owner): State<Arc<Owner>>,
    axum::Extension(work): axum::Extension<Arc<Work>>,
    axum::Extension(expires): axum::Extension<tokio::time::Instant>,
    Json(input): Json<nw_domain::access::CredentialInput>,
) -> Response {
    match scoped_auth::credential_worker(work, move || {
        // A timed-out handler can leave its blocking worker running. Keep the
        // listener guard here so retirement cannot race an admitted issuance.
        let public = input.port.map(|_| owner.public.blocking_lock());
        if tokio::time::Instant::now() >= expires {
            return failure(
                StatusCode::REQUEST_TIMEOUT,
                "REQUEST_TIMEOUT",
                "Bounded request deadline exceeded",
            );
        }
        if let Some(port) = input.port
            && !public
                .as_ref()
                .and_then(|active| active.as_ref())
                .is_some_and(|listener| listener.port == port && !listener.stop.is_cancelled())
        {
            return failure(
                StatusCode::CONFLICT,
                "PUBLIC_LISTENER_REQUIRED",
                "Enable the selected listener before issuing its credential",
            );
        }
        match owner.service.credential_for_origin_bound(
            &input.profile,
            input.port.map(|port| format!("http://127.0.0.1:{port}")),
            input.expected_principal.as_deref(),
        ) {
            Ok((bearer, identity)) => Json(json!({"bearer":bearer,"principal":identity.principal,"profile":identity.profile,"expires_in_seconds":28800})).into_response(),
            Err(error) => (StatusCode::FORBIDDEN, Json(json!({"error":error}))).into_response(),
        }
    })
    .await
    {
        Ok(response) => response,
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "WORKER_FAILED",
            "Credential setup failed",
        ),
    }
}
async fn release_credential(
    State(owner): State<Arc<Owner>>,
    axum::Extension(context): axum::Extension<Context>,
    axum::Extension(ReleaseBearer(bearer)): axum::Extension<ReleaseBearer>,
    axum::Extension(work): axum::Extension<Arc<Work>>,
    Json(_input): Json<commands::Empty>,
) -> Response {
    if context.profile.is_none() {
        return failure(
            StatusCode::FORBIDDEN,
            "PERMISSION_DENIED",
            "Only a scoped credential can release itself",
        );
    }
    let service = owner.service.clone();
    match scoped_auth::credential_worker(work, move || {
        service.release_private_credential(&bearer, &context)
    })
    .await
    {
        Ok(Ok(())) => Json(json!({"released":true})).into_response(),
        Ok(Err(error)) => {
            let (status, code) = match error.code.as_str() {
                "AUTHENTICATION_REQUIRED" => (StatusCode::UNAUTHORIZED, "AUTHENTICATION_REQUIRED"),
                "PERMISSION_DENIED" => (StatusCode::FORBIDDEN, "PERMISSION_DENIED"),
                "OWNER_BUSY" | "RESOURCE_LIMIT" => {
                    (StatusCode::SERVICE_UNAVAILABLE, "RESOURCE_LIMIT")
                }
                _ => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "CREDENTIAL_RELEASE_FAILED",
                ),
            };
            failure(status, code, "Scoped credential release was not confirmed")
        }
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "WORKER_FAILED",
            "Scoped credential release was not confirmed",
        ),
    }
}
pub(super) fn router(
    owner: Arc<Owner>,
    port: u16,
    listener_stop: CancellationToken,
    public_idle: Option<Arc<SyncMutex<Instant>>>,
) -> Router {
    let private = public_idle.is_none();
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://{host}");
    let mut config = StreamableHttpServerConfig::default()
        .with_allowed_hosts([host.clone()])
        .with_allowed_origins([origin.clone()])
        .enforce_origin_validation()
        .with_legacy_session_mode(false)
        .with_cancellation_token(listener_stop.child_token());
    config.max_request_body_bytes = commands::MAX_COMMAND_BYTES;
    let service = owner.service.clone();
    let mcp = StreamableHttpService::new(
        move || Ok(crate::mcp::Bridge::http(service.clone())),
        LocalSessionManager::default().into(),
        config,
    );
    let mut router = Router::new()
        .route(
            "/api/v1/commands",
            post(dispatch).get(
                |State(owner): State<Arc<Owner>>,
                 axum::Extension(context): axum::Extension<Context>| async move {
                    Json(
                        owner
                            .service
                            .dispatch(
                                context,
                                commands::Request::query("commands.list", json!({})),
                            )
                            .await,
                    )
                },
            ),
        )
        .route("/api/v1/artifacts/{id}/bytes", get(artifacts::receive))
        .route("/api/v1/previews/{id}/mp4", get(artifacts::preview_segment))
        .route("/api/v1/previews/program", post(program_preview::open))
        .route(
            "/api/v1/previews/program/{id}/monitor",
            axum::routing::head(program_preview::refresh_monitor)
                .delete(program_preview::close_monitor),
        )
        .route("/api/v1/uploads", post(uploads::create))
        .route("/api/v1/uploads/{id}", axum::routing::put(uploads::receive))
        .route("/api/v1/lease", post(lease))
        .route("/api/v1/session", post(health))
        .route("/health", get(health))
        .nest_service("/mcp", mcp);
    if private {
        router = router
            .route("/internal/credential", post(credential))
            .route("/internal/credential/release", post(release_credential))
            .route("/internal/lease", post(lease))
            .route("/internal/public", post(public))
            .route("/internal/pair", post(browser::create_pairing))
            .route("/internal/native-previews", post(native_preview::open))
            .route(
                "/internal/native-previews/{id}",
                axum::routing::delete(native_preview::close),
            )
            .route(
                "/internal/native-previews/{id}/clock",
                axum::routing::put(native_preview::clock),
            )
            .route(
                "/internal/native-previews/{id}/{track}",
                get(native_preview::receive),
            );
    }
    let routes = router
        .layer(DefaultBodyLimit::max(commands::MAX_COMMAND_BYTES))
        .layer(middleware::from_fn_with_state(
            Auth {
                owner: owner.clone(),
                host,
                origin,
                public_idle,
                listener_stop,
            },
            authenticate,
        ))
        .with_state(owner.clone());
    let routes = if private {
        routes
    } else {
        routes
            .merge(crate::web_assets::router())
            .merge(browser::routes(owner.clone()))
    };
    routes.layer(middleware::from_fn_with_state(
        browser::OriginGuard {
            host: format!("127.0.0.1:{port}"),
            origin: format!("http://127.0.0.1:{port}"),
        },
        browser::secure_headers,
    ))
}
async fn public(State(owner): State<Arc<Owner>>, Json(input): Json<PublicInput>) -> Response {
    if input.port == 0 {
        return failure(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "Public port must be explicit and nonzero",
        );
    }
    let mut active = owner.public.lock().await;
    if let Some(listener) = active.as_ref() {
        let port = listener.port;
        return if port == input.port {
            public_endpoint(port, listener.id)
        } else {
            failure(
                StatusCode::CONFLICT,
                PUBLIC_LISTENER_CONFLICT,
                &format!(
                    "{PUBLIC_LISTENER_CONFLICT_PREFIX}{port}{PUBLIC_LISTENER_CONFLICT_SUFFIX}"
                ),
            )
        };
    }
    let listener = match TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, input.port)).await {
        Ok(listener) => listener,
        Err(_) => {
            return failure(
                StatusCode::CONFLICT,
                "PORT_IN_USE",
                "The requested port is busy; it was not silently incremented",
            );
        }
    };
    start_bound_public_listener(owner.clone(), &mut active, listener, input.port)
}

pub(super) fn start_bound_public_listener(
    owner: Arc<Owner>,
    active: &mut Option<PublicListener>,
    listener: TcpListener,
    port: u16,
) -> Response {
    if let Err(error) = owner
        .service
        .advance_origin(&format!("http://127.0.0.1:{port}"))
    {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":error})),
        )
            .into_response();
    }
    let stop = owner.stop.child_token();
    let listener_id = uuid::Uuid::new_v4();
    let last_used = Arc::new(SyncMutex::new(Instant::now()));
    *active = Some(PublicListener {
        id: listener_id,
        port,
        stop: stop.clone(),
        last_used: last_used.clone(),
    });
    let routes = router(owner.clone(), port, stop.clone(), Some(last_used));
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, routes)
            .with_graceful_shutdown(stop.cancelled_owned())
            .await
        {
            tracing::error!(target: crate::server::LOG_TARGET, %error,"Public listener stopped");
        }
    });
    public_endpoint(port, listener_id)
}

fn public_endpoint(port: u16, listener_id: uuid::Uuid) -> Response {
    Json(json!({"endpoint":format!("http://127.0.0.1:{port}"),"listener_id":listener_id}))
        .into_response()
}
