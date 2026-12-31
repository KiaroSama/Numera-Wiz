//! One-use, origin-bound pairing is the only unauthenticated service bootstrap.
use super::*;
#[derive(Clone)]
pub(super) struct OriginGuard {
    pub host: String,
    pub origin: String,
}
pub(super) struct Pairing {
    profile: String,
    origin: String,
    expires: Instant,
    listener_stop: CancellationToken,
}
#[cfg(test)]
impl Pairing {
    pub(super) fn test_new(
        profile: String,
        origin: String,
        expires: Instant,
        listener_stop: CancellationToken,
    ) -> Self {
        Self {
            profile,
            origin,
            expires,
            listener_stop,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    proof: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PairingInput {
    profile: String,
}
const BASE_CSP_PREFIX: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'";
const BASE_CSP_SUFFIX: &str = "; script-src-attr 'none'; style-src 'self'; style-src-attr 'unsafe-inline'; img-src 'self' blob:; media-src 'self' blob:; connect-src 'self'; font-src 'self'; worker-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";

fn inline_script_csp_hashes(html: &str) -> String {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};

    let lower = html.to_ascii_lowercase();
    let lower_bytes = lower.as_bytes();
    let raw_bytes = html.as_bytes();
    let mut out = String::new();
    let mut pos = 0;
    while let Some(rel_open) = lower[pos..].find("<script") {
        let open = pos + rel_open;
        let after_tag = open + "<script".len();
        let Some(&next_b) = lower_bytes.get(after_tag) else {
            break;
        };
        if !matches!(next_b, b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/') {
            pos = after_tag;
            continue;
        }
        let Some(rel_gt) = lower[after_tag..].find('>') else {
            break;
        };
        let gt = after_tag + rel_gt;
        let attrs = &lower[after_tag..gt];
        let body_start = gt + 1;
        let Some(rel_close) = lower[body_start..].find("</script>") else {
            break;
        };
        let body_end = body_start + rel_close;
        if !attrs.contains("src=") && body_end > body_start {
            let digest = Sha256::digest(&raw_bytes[body_start..body_end]);
            let encoded = base64::engine::general_purpose::STANDARD.encode(digest);
            out.push_str(" 'sha256-");
            out.push_str(&encoded);
            out.push('\'');
        }
        pos = body_end + "</script>".len();
    }
    out
}

fn content_security_policy() -> axum::http::HeaderValue {
    static CSP: std::sync::OnceLock<axum::http::HeaderValue> = std::sync::OnceLock::new();
    CSP.get_or_init(|| {
        let hashes = crate::web_assets::ASSETS
            .iter()
            .find(|asset| asset.path == "index.html")
            .and_then(|asset| std::str::from_utf8(asset.bytes).ok())
            .map(inline_script_csp_hashes)
            .unwrap_or_default();
        let policy = format!("{BASE_CSP_PREFIX}{hashes}{BASE_CSP_SUFFIX}");
        axum::http::HeaderValue::from_str(&policy).unwrap_or_else(|_| {
            axum::http::HeaderValue::from_static(
                "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; script-src-attr 'none'; style-src 'self'; style-src-attr 'unsafe-inline'; img-src 'self' blob:; media-src 'self' blob:; connect-src 'self'; font-src 'self'; worker-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
            )
        })
    })
    .clone()
}

pub(super) async fn secure_headers(
    State(origin): State<OriginGuard>,
    request: Request,
    next: Next,
) -> Response {
    let mut response = if request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        != Some(origin.host.as_str())
    {
        failure(
            StatusCode::FORBIDDEN,
            "HOST_DENIED",
            "Unexpected exact Host",
        )
    } else if request
        .headers()
        .get(header::ORIGIN)
        .is_some_and(|value| value.to_str().ok() != Some(origin.origin.as_str()))
    {
        failure(
            StatusCode::FORBIDDEN,
            "ORIGIN_DENIED",
            "Unexpected or null Origin",
        )
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(
        "X-Content-Type-Options",
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert("Content-Security-Policy", content_security_policy());
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(
            header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
        );
    }
    response
}
pub(super) async fn create_pairing(
    State(owner): State<Arc<Owner>>,
    Json(input): Json<PairingInput>,
) -> Response {
    if crate::web_assets::ASSETS.is_empty() {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "WEB_ASSETS_MISSING",
            "Use a same-build application with embedded browser assets",
        );
    }
    let Some((port, listener_stop)) = owner
        .public
        .lock()
        .await
        .as_ref()
        .map(|listener| (listener.port, listener.stop.clone()))
    else {
        return failure(
            StatusCode::CONFLICT,
            "PUBLIC_LISTENER_REQUIRED",
            "Enable the explicit public listener first",
        );
    };
    if owner.service.profile_context(&input.profile).is_err() {
        return failure(
            StatusCode::FORBIDDEN,
            "PERMISSION_DENIED",
            "Selected pairing profile is missing or revoked",
        );
    }
    let mut proofs = owner.pairing.lock().await;
    proofs.retain(|_, proof| proof.expires > Instant::now());
    if proofs.len() >= 32 {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "RESOURCE_LIMIT",
            "Pairing proof quota reached",
        );
    }
    let proof = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let origin = format!("http://127.0.0.1:{port}");
    proofs.insert(
        proof.clone(),
        Pairing {
            profile: input.profile,
            origin: origin.clone(),
            expires: Instant::now() + Duration::from_secs(60),
            listener_stop,
        },
    );
    Json(json!({"url":format!("{origin}/#pair={proof}"),"expires_in_seconds":60})).into_response()
}
async fn exchange(
    State(owner): State<Arc<Owner>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<Exchange>,
) -> Response {
    if input.proof.len() != 64 || !input.proof.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return failure(
            StatusCode::UNAUTHORIZED,
            "PAIRING_INVALID",
            "Pairing proof is invalid",
        );
    }
    let Some(proof) = owner.pairing.lock().await.remove(&input.proof) else {
        return failure(
            StatusCode::UNAUTHORIZED,
            "PAIRING_INVALID",
            "Proof was consumed or expired",
        );
    };
    if proof.listener_stop.is_cancelled()
        || proof.expires <= Instant::now()
        || headers
            .get(header::ORIGIN)
            .and_then(|value| value.to_str().ok())
            != Some(proof.origin.as_str())
    {
        return failure(
            StatusCode::UNAUTHORIZED,
            "PAIRING_INVALID",
            "Proof expired or origin does not match",
        );
    }
    let service = owner.service.clone();
    let root = service.store.root_id().to_owned();
    let epoch = service.epoch.clone();
    match tokio::task::spawn_blocking(move||{let context=service.profile_context(&proof.profile)?;let bearer=service.credential_for_origin(&proof.profile,Some(proof.origin))?;Ok::<_,nw_domain::DomainError>((context.principal,bearer))}).await {
        Ok(Ok((principal,bearer)))=>Json(json!({"bearer":bearer,"principal":principal,"root_id":root,"epoch":epoch,"expires_in_seconds":28800})).into_response(),
        _=>failure(StatusCode::UNAUTHORIZED,"PAIRING_INVALID","Selected profile is no longer available"),
    }
}
async fn bootstrap_admit(
    State(owner): State<Arc<Owner>>,
    request: Request,
    next: Next,
) -> Response {
    let permit = match owner.slots.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "RESOURCE_LIMIT",
                "Bootstrap admission capacity reached",
            );
        }
    };
    {
        let _guard = owner.leases.lock().await;
        if owner.stop.is_cancelled() {
            return failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "OWNER_STOPPING",
                "Reconnect to the active owner",
            );
        }
        owner.active.fetch_add(1, Ordering::AcqRel);
        owner.public_active.fetch_add(1, Ordering::AcqRel);
    }
    let work = Work {
        active: owner.active.clone(),
        public: Some(owner.public_active.clone()),
        public_mcp: None,
        _permit: permit,
    };
    let expires = tokio::time::Instant::now() + Duration::from_secs(10);
    let (parts, body) = request.into_parts();
    let bytes = match tokio::time::timeout_at(expires, axum::body::to_bytes(body, 16384)).await {
        Ok(Ok(bytes)) => bytes,
        _ => {
            return failure(
                StatusCode::PAYLOAD_TOO_LARGE,
                "RESOURCE_LIMIT",
                "Pairing body limit or deadline exceeded",
            );
        }
    };
    if commands::decode_json(&bytes).is_err() {
        return failure(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "Invalid or ambiguous pairing JSON",
        );
    }
    let response = match tokio::time::timeout_at(
        expires,
        next.run(Request::from_parts(parts, axum::body::Body::from(bytes))),
    )
    .await
    {
        Ok(response) => response,
        Err(_) => {
            return failure(
                StatusCode::REQUEST_TIMEOUT,
                "REQUEST_TIMEOUT",
                "Pairing deadline exceeded",
            );
        }
    };
    let (parts, body) = response.into_parts();
    Response::from_parts(
        parts,
        axum::body::Body::new(ActiveBody::new(body, expires, Arc::new(work))),
    )
}
pub(super) fn routes(owner: Arc<Owner>) -> Router {
    Router::new()
        .route("/api/v1/pairing/exchange", post(exchange))
        .layer(DefaultBodyLimit::max(16384))
        .layer(middleware::from_fn_with_state(
            owner.clone(),
            bootstrap_admit,
        ))
        .with_state(owner)
}

pub(super) async fn launch(url: &str, _lifetime: Duration) -> anyhow::Result<()> {
    use std::process::Stdio;
    #[cfg(target_os = "windows")]
    let mut command = {
        let root = std::env::var_os("SystemRoot")
            .ok_or_else(|| anyhow::anyhow!("Windows browser launcher unavailable"))?;
        let root_path = std::path::PathBuf::from(root);
        if !root_path.is_absolute()
            || root_path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            anyhow::bail!("Invalid Windows SystemRoot path");
        }
        let sys32 = root_path.join("System32");
        let rundll = sys32.join("rundll32.exe");
        if !rundll.is_file() {
            anyhow::bail!("Windows browser launcher missing");
        }
        let mut command = tokio::process::Command::new(rundll);
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        command.arg(format!(
            "{},FileProtocolHandler",
            sys32.join("url.dll").display()
        ));
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = tokio::process::Command::new("/usr/bin/open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = tokio::process::Command::new("xdg-open");
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child =
        nw_platform::process::with_process_launch(|| command.spawn()).map_err(|_| {
            anyhow::anyhow!("BROWSER_LAUNCH_FAILED: open the workspace from a desktop session")
        })?;
    let outcome = tokio::spawn(async move { child.wait().await });
    #[cfg(all(unix, not(target_os = "macos")))]
    match tokio::time::timeout(_lifetime, outcome).await {
        Ok(Ok(Ok(status))) if status.success() => {}
        Ok(_) => {
            anyhow::bail!("BROWSER_LAUNCH_FAILED: open the workspace from a desktop session");
        }
        // On a generic Linux desktop the opener can wait for the browser to exit.
        Err(_) => tracing::info!("Browser opener is still running; handoff is unconfirmed"),
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    drop(outcome);
    tracing::info!("Requested one-use browser pairing; proof omitted from diagnostics");
    Ok(())
}

#[cfg(all(test, feature = "embedded-web"))]
#[allow(
    dead_code,
    reason = "The shared CI fixture also serves deeper media journeys"
)]
#[path = "../../../../test-support/media.rs"]
mod media_fixture;

#[cfg(all(test, feature = "embedded-web"))]
use media_fixture as fixture;

#[cfg(all(test, feature = "embedded-web"))]
#[path = "../../../../test-support/cleanup_parity.rs"]
mod cleanup_parity;

#[cfg(all(test, feature = "embedded-web"))]
#[path = "browser_project_journey.rs"]
mod project_journey;

#[cfg(all(test, feature = "embedded-web"))]
#[path = "browser_preview_journey.rs"]
mod preview_journey;

#[cfg(all(test, feature = "embedded-web"))]
#[path = "browser_inventory_journey.rs"]
mod inventory_journey;

#[cfg(all(test, feature = "embedded-web"))]
mod batch_case;
#[cfg(all(test, feature = "embedded-web"))]
mod cleanup_case;
#[cfg(all(test, feature = "embedded-web"))]
mod discovery;
#[cfg(all(test, feature = "embedded-web"))]
mod folder_case;
#[cfg(all(test, feature = "embedded-web"))]
mod hosted_case;
#[cfg(all(test, feature = "embedded-web"))]
mod http_cases;
#[cfg(all(test, feature = "embedded-web"))]
mod test_harness;

#[cfg(all(test, feature = "embedded-web"))]
mod tests {
    pub(super) use super::test_harness::{
        Fixture, browser_click, browser_key, driver, fixture_with_components, pairing,
    };

    #[tokio::test]
    async fn embedded_namespace_pairing_and_leases_enforce_the_actual_http_boundary() {
        super::http_cases::embedded_namespace_pairing_and_leases_enforce_the_actual_http_boundary()
            .await;
    }

    #[tokio::test]
    async fn old_pairing_proof_cannot_reactivate_when_the_same_origin_reopens() {
        super::http_cases::old_pairing_proof_cannot_reactivate_when_the_same_origin_reopens().await;
    }

    #[tokio::test]
    #[ignore = "Actual Chrome runtime test runs only in the hosted browser job"]
    async fn packaged_browser_boots_shared_wasm_under_the_enforced_policy() {
        super::hosted_case::run().await;
    }
}
