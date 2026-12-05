//! Shared private credential delivery. Secret bytes never enter printed results.
use crate::client::NativeClient;
use anyhow::{Context as _, Result};
use nw_domain::{
    DomainError,
    commands::{Request, Response},
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use tokio_util::sync::CancellationToken;

pub(crate) fn is_issue(id: &str) -> bool {
    matches!(id, "access.tokens.issue" | "access.credentials.issue")
}

pub(crate) async fn deliver(
    client: &NativeClient,
    request: &Request,
    out: &Path,
    cancel: &CancellationToken,
) -> Result<Response> {
    if client.profile.is_some() {
        return Ok(Response::error(
            &request.request_id,
            DomainError::new(
                "PERMISSION_DENIED",
                "Credential file delivery requires explicit native owner authority",
            ),
        ));
    }
    if !is_issue(&request.command.id) {
        return Ok(Response::error(
            &request.request_id,
            DomainError::new(
                "VALIDATION_ERROR",
                "Credential file delivery requires an issuance command",
            ),
        ));
    }
    if cancel.is_cancelled() {
        return Ok(Response::error(
            &request.request_id,
            DomainError::new("CANCELLED", "Credential delivery cancelled before issuance"),
        ));
    }
    if out.try_exists()? {
        return Ok(Response::error(
            &request.request_id,
            DomainError::new(
                "OUTPUT_COLLISION",
                "Token file already exists; no credential was issued",
            ),
        ));
    }
    // Establish a representable metadata path before any credential is issued.
    let file = nw_platform::files::path_text(out)?;
    if cancel.is_cancelled() {
        return Ok(Response::error(
            &request.request_id,
            DomainError::new("CANCELLED", "Credential delivery cancelled before issuance"),
        ));
    }
    // After the issuance request starts, retain its result through publication
    // or compensation; dropping it on cancellation could strand an issued secret.
    let mut issued = client.issue_credential_once(request).await?;
    if !issued.ok {
        return Ok(issued);
    }
    let result = issued
        .result
        .take()
        .context("Issued credential metadata is missing")?;
    let bearer = result["bearer"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 256)
        .context("Issued credential omitted its bounded value")?;
    let token_id = match publish(client, out, bearer).await {
        Ok(token_id) => token_id,
        Err(error) => return Ok(Response::error(&request.request_id, error)),
    };
    let mut metadata = Map::new();
    for name in ["principal", "profile", "expires_at", "expires_in_seconds"] {
        if let Some(value) = result.get(name) {
            metadata.insert(name.into(), value.clone());
        }
    }
    metadata.insert("token_id".into(), json!(token_id));
    metadata.insert("file".into(), json!(file));
    issued.result = Some(Value::Object(metadata));
    Ok(issued)
}

pub(crate) async fn publish(
    client: &NativeClient,
    out: &Path,
    bearer: &str,
) -> std::result::Result<String, DomainError> {
    let token_id = hex::encode(Sha256::digest(bearer.as_bytes()));
    if let Err(error) = nw_platform::security::write_private(out, bearer.as_bytes(), false) {
        let revoked = revoke(client, &token_id).await;
        tracing::error!(token_id, revoked, code=%error.code, "Credential file delivery failed; no bearer was printed");
        return Err(DomainError::new(
            "CREDENTIAL_DELIVERY_FAILED",
            if revoked {
                "Token file publication failed; the issued token was revoked"
            } else {
                "Token file publication failed; issued-token revocation could not be confirmed"
            },
        ));
    }
    Ok(token_id)
}

pub(crate) async fn discard_unpublished(
    client: &NativeClient,
    bearer: &str,
) -> std::result::Result<(), DomainError> {
    let token_id = hex::encode(Sha256::digest(bearer.as_bytes()));
    if revoke(client, &token_id).await {
        return Ok(());
    }
    Err(DomainError::new(
        "CREDENTIAL_DELIVERY_FAILED",
        "Shutdown interrupted token delivery and issued-token revocation could not be confirmed",
    ))
}

async fn revoke(client: &NativeClient, token_id: &str) -> bool {
    super::durable(client, "access.tokens.revoke", json!({"token_id":token_id}))
        .await
        .is_ok_and(|response| {
            response.ok
                && response.result.is_some_and(|result| {
                    result["token_id"] == token_id && result["revoked"] == true
                })
        })
}
