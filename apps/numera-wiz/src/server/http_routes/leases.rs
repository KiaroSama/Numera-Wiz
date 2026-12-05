//! Bind native launcher lease transitions to the live listener generation.
use super::*;

#[derive(Deserialize)]
pub(super) struct LeaseInput {
    id: String,
    #[serde(default)]
    release: bool,
    #[serde(default)]
    public: bool,
    listener_id: Option<uuid::Uuid>,
    launcher_phase: Option<LauncherPhase>,
}
pub(super) async fn lease(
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
    if input.launcher_phase.is_some() && input.listener_id.is_none()
        || input.listener_id.is_some()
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
    let now = Instant::now();
    leases.retain(|_, lease| lease.expires > now);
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
        return Json(json!({"ok":true,"expires_in_seconds":PUBLIC_LEASE_DURATION.as_secs()}))
            .into_response();
    }
    let existing = leases.get(&id);
    if leases.len() >= 64 && existing.is_none() {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "RESOURCE_LIMIT",
            "Client lease budget reached",
        );
    }
    let Some((phase, expires)) = next_lease(&input, existing, now) else {
        return failure(
            StatusCode::CONFLICT,
            "PUBLIC_LISTENER_EXPIRED",
            "The launcher setup lease ended. Restart the launcher to issue a fresh credential.",
        );
    };
    leases.insert(
        id,
        Lease {
            principal: context.principal,
            profile: context.profile,
            public: purpose.0 || input.public,
            listener_id: input.listener_id,
            launcher_phase: phase,
            expires,
        },
    );
    Json(json!({"ok":true,"expires_in_seconds":expires.saturating_duration_since(now).as_secs()}))
        .into_response()
}

fn next_lease(
    input: &LeaseInput,
    existing: Option<&Lease>,
    now: Instant,
) -> Option<(Option<LauncherPhase>, Instant)> {
    use LauncherPhase::{Ready, Starting};

    let ordinary = now + PUBLIC_LEASE_DURATION;
    let same_listener = |lease: &Lease| lease.listener_id == input.listener_id;
    match (input.launcher_phase, existing) {
        (Some(Starting), Some(lease))
            if lease.launcher_phase == Some(Starting) && same_listener(lease) =>
        {
            Some((Some(Starting), lease.expires))
        }
        (Some(Starting), Some(lease))
            if lease.public && lease.listener_id.is_none() && lease.launcher_phase.is_none() =>
        {
            Some((Some(Starting), now + PUBLIC_LAUNCHER_STARTUP))
        }
        (Some(Ready), Some(lease)) if lease.launcher_phase.is_some() && same_listener(lease) => {
            Some((Some(Ready), ordinary))
        }
        (None, Some(lease)) if lease.launcher_phase == Some(Ready) && same_listener(lease) => {
            Some((Some(Ready), ordinary))
        }
        (None, existing)
            if input.listener_id.is_none()
                && existing.is_none_or(|lease| {
                    lease.launcher_phase.is_none() && lease.listener_id.is_none()
                }) =>
        {
            Some((None, ordinary))
        }
        _ => None,
    }
}
