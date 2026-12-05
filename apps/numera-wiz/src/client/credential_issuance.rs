//! Send non-replayable credential issuance once on the native owner connection.

use super::{CredentialIssuer, NativeClient, OwnerRecord, bounded_json};
use crate::access::credential_file;
use anyhow::Result;
use nw_domain::{
    DomainError,
    commands::{Request, Response},
};
use reqwest::StatusCode;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) fn owner_http_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(130))
}

fn unconfirmed() -> anyhow::Error {
    DomainError::new(
        "TRANSPORT_ERROR",
        "Credential issuance could not be confirmed after one owner request",
    )
    .into()
}

fn issuance_request(
    record: &OwnerRecord,
    bearer: &str,
    route: &str,
    payload: &Value,
) -> Result<reqwest::RequestBuilder> {
    let http = owner_http_builder()
        .retry(reqwest::retry::never())
        .build()?;
    Ok(http
        .post(format!("http://127.0.0.1:{}/{route}", record.port))
        .bearer_auth(bearer)
        .json(payload))
}

async fn issuance_reply(response: reqwest::Response) -> Result<Value> {
    let status = response.status();
    bounded_json(response).await.map_err(|error| {
        if status.is_client_error() {
            error
        } else {
            unconfirmed()
        }
    })
}

impl NativeClient {
    pub(crate) async fn issue_credential_once(&self, request: &Request) -> Result<Response> {
        if self.profile.is_some() || !credential_file::is_issue(&request.command.id) {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Private credential issuance requires the native owner",
            )
            .into());
        }
        let record = self.attach().await?;
        let token = self.scoped_token(&record).await?;
        let payload = serde_json::to_value(request)?;
        let sent = issuance_request(&record, &token, "api/v1/commands", &payload)?
            .send()
            .await;
        let response = match sent {
            Ok(response) => response,
            Err(_) => {
                self.clear_failed_issuance_attachment(&record).await;
                return Err(unconfirmed());
            }
        };
        let status = response.status();
        if matches!(
            status,
            StatusCode::UNAUTHORIZED | StatusCode::SERVICE_UNAVAILABLE
        ) {
            self.clear_failed_issuance_attachment(&record).await;
        }
        let value = issuance_reply(response).await?;
        serde_json::from_value(value).map_err(|_| unconfirmed())
    }

    pub(crate) async fn issue_public_credential_once(
        &self,
        profile: &str,
        port: u16,
    ) -> Result<String> {
        if self.profile.is_some() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Public credential issuance requires the native owner",
            )
            .into());
        }
        let record = self.attach().await?;
        let token = self.scoped_token(&record).await?;
        // Keep the exact attached owner available for launcher lease release.
        let response = issuance_request(
            &record,
            &token,
            "internal/credential",
            &json!({"profile":profile,"port":port}),
        )?
        .send()
        .await
        .map_err(|_| unconfirmed())?;
        let issued = issuance_reply(response).await?;
        issued["bearer"]
            .as_str()
            .filter(|bearer| !bearer.is_empty() && bearer.len() <= 256)
            .map(str::to_owned)
            .ok_or_else(unconfirmed)
    }

    async fn clear_failed_issuance_attachment(&self, record: &OwnerRecord) {
        let mut cached = self.cached.lock().await;
        let issuer = CredentialIssuer::from_owner(record);
        if cached.as_ref().is_some_and(|current| {
            CredentialIssuer::from_owner(current) == issuer && current.bearer == record.bearer
        }) {
            *cached = None;
        }
    }
}
