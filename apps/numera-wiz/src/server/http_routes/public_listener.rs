//! Keep public startup serialized while the admitted origin transition finishes.
use super::*;

pub(super) async fn public(
    State(owner): State<Arc<Owner>>,
    axum::Extension(work): axum::Extension<Arc<Work>>,
    axum::Extension(expires): axum::Extension<tokio::time::Instant>,
    Json(input): Json<PublicInput>,
) -> Response {
    if input.port == 0 {
        return failure(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "Public port must be explicit and nonzero",
        );
    }
    let cancel = owner.stop.child_token();
    let _cancel_on_drop = cancel.clone().drop_guard();
    // The request may disappear while the blocking transition is settling.
    // The task still owns admission and the listener lock until it has settled.
    match tokio::spawn(open(owner, input.port, work, expires, cancel)).await {
        Ok(response) => response,
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "WORKER_FAILED",
            "Public listener startup did not complete",
        ),
    }
}

async fn open(
    owner: Arc<Owner>,
    port: u16,
    work: Arc<Work>,
    expires: tokio::time::Instant,
    cancel: CancellationToken,
) -> Response {
    let mut active = tokio::select! {
        biased;
        _ = cancel.cancelled() => return stopping(),
        _ = tokio::time::sleep_until(expires) => return timeout(),
        active = owner.public.lock() => active,
    };
    if let Some(listener) = active.as_ref() {
        let active_port = listener.port;
        return if active_port == port {
            endpoint(port, listener.id)
        } else {
            failure(
                StatusCode::CONFLICT,
                PUBLIC_LISTENER_CONFLICT,
                &format!(
                    "{PUBLIC_LISTENER_CONFLICT_PREFIX}{active_port}{PUBLIC_LISTENER_CONFLICT_SUFFIX}"
                ),
            )
        };
    }
    // This is a literal loopback address. No DNS lookup is needed during startup.
    let listener = match TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await {
        Ok(listener) => listener,
        Err(_) => {
            return failure(
                StatusCode::CONFLICT,
                "PORT_IN_USE",
                "The requested port is busy; it was not silently incremented",
            );
        }
    };
    start_bound(
        owner.clone(),
        &mut active,
        listener,
        port,
        work,
        expires,
        &cancel,
    )
    .await
}

async fn start_bound(
    owner: Arc<Owner>,
    active: &mut Option<PublicListener>,
    listener: TcpListener,
    port: u16,
    work: Arc<Work>,
    expires: tokio::time::Instant,
    cancel: &CancellationToken,
) -> Response {
    let service = owner.service.clone();
    let worker_cancel = cancel.clone();
    let transition = scoped_auth::credential_worker(work.clone(), move || {
        service.advance_origin_before(
            &format!("http://127.0.0.1:{port}"),
            &worker_cancel,
            expires.into_std(),
        )
    })
    .await;
    if let Some(response) = interrupted(cancel, expires) {
        return response;
    }
    match transition {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error":error})),
            )
                .into_response();
        }
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "WORKER_FAILED",
                "Public listener audience did not advance",
            );
        }
    }
    let stop = owner.stop.child_token();
    let listener_id = uuid::Uuid::new_v4();
    let last_used = Arc::new(SyncMutex::new(Instant::now()));
    let routes = router(owner, port, stop.clone(), Some(last_used.clone()));
    if let Some(response) = interrupted(cancel, expires) {
        return response;
    }
    *active = Some(PublicListener {
        id: listener_id,
        port,
        stop: stop.clone(),
        last_used,
    });
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, routes)
            .with_graceful_shutdown(stop.cancelled_owned())
            .await
        {
            tracing::error!(target: crate::server::LOG_TARGET, %error,"Public listener stopped");
        }
    });
    endpoint(port, listener_id)
}

fn endpoint(port: u16, listener_id: uuid::Uuid) -> Response {
    Json(json!({"endpoint":format!("http://127.0.0.1:{port}"),"listener_id":listener_id}))
        .into_response()
}

fn timeout() -> Response {
    failure(
        StatusCode::REQUEST_TIMEOUT,
        "REQUEST_TIMEOUT",
        "Bounded request deadline exceeded",
    )
}

fn stopping() -> Response {
    failure(
        StatusCode::SERVICE_UNAVAILABLE,
        "OWNER_STOPPING",
        "Public listener startup stopped",
    )
}

fn interrupted(cancel: &CancellationToken, expires: tokio::time::Instant) -> Option<Response> {
    if tokio::time::Instant::now() >= expires {
        Some(timeout())
    } else if cancel.is_cancelled() {
        Some(stopping())
    } else {
        None
    }
}

#[cfg(test)]
pub(in crate::server) async fn start_bound_public_fixture(
    owner: Arc<Owner>,
    listener: TcpListener,
    port: u16,
) -> Response {
    let expires = tokio::time::Instant::now() + Duration::from_secs(5);
    let cancel = owner.stop.child_token();
    let work = admit_work(
        &owner,
        &cancel,
        owner.slots.clone().try_acquire_owned().unwrap(),
        true,
        expires,
    )
    .await
    .unwrap_or_else(|_| panic!("Public listener fixture must admit its startup"));
    let mut active = owner.public.lock().await;
    start_bound(
        owner.clone(),
        &mut active,
        listener,
        port,
        Arc::new(work),
        expires,
        &cancel,
    )
    .await
}
