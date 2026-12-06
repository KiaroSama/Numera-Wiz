//! Establish a live authorized segment before testing a change in its authority.
use nw_domain::{commands::Request, preview::PROGRAM_SEGMENT_COMMAND};
use nw_service::{Context, Service};
use std::sync::Arc;

pub(super) async fn checked_segment_url(
    client: &reqwest::Client,
    service: &Arc<Service>,
    context: &Context,
    endpoint: &str,
    bearer: &str,
    request: Request,
) -> String {
    let program = request.command.id == PROGRAM_SEGMENT_COMMAND;
    let response = service.dispatch(context.clone(), request).await;
    assert!(
        response.ok,
        "Retained preview request: {:?}",
        response.error
    );
    let result = response.result.unwrap();
    let playback = if program {
        &result["playback"]
    } else {
        &result
    };
    let id = playback["segment_id"].as_str().unwrap();
    let url = format!("{endpoint}/api/v1/previews/{id}/mp4");
    let fresh = client
        .get(&url)
        .bearer_auth(bearer)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(fresh.headers()[reqwest::header::CONTENT_TYPE], "video/mp4");
    assert_eq!(fresh.headers()[reqwest::header::CACHE_CONTROL], "no-store");
    let body = fresh.bytes().await.unwrap();
    assert_eq!(body.len() as u64, playback["bytes"].as_u64().unwrap());
    assert_eq!(
        nw_domain::projects::hash(&body),
        playback["sha256"].as_str().unwrap()
    );
    url
}

pub(super) async fn buffer_before_edit(
    fixture: &super::super::tests::Fixture,
    context: &Context,
    bearer: &str,
    url: &str,
) -> axum::body::Body {
    use super::super::super::artifacts::{DownloadAuthority, preview_segment};
    let url = reqwest::Url::parse(url).unwrap();
    let id = url.path_segments().unwrap().nth(3).unwrap().to_owned();
    let owner = fixture.owner.clone();
    let listener_stop = owner.public.lock().await.as_ref().unwrap().stop.clone();
    let authority = DownloadAuthority {
        owner: owner.clone(),
        token: Some(bearer.to_owned()),
        origin: Some(fixture.endpoint.clone()),
        context: context.clone(),
        listener_stop,
    };
    let response = preview_segment(
        axum::extract::State(owner),
        axum::extract::Path(id),
        axum::Extension(authority),
        axum::http::Request::builder()
            .uri(url.path())
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    response.into_body()
}

pub(super) async fn assert_buffer_invalidated(body: axum::body::Body) {
    // The request finished validation before the neighboring real project edit.
    // No media frame may escape even though the response was already admitted.
    let error = axum::body::to_bytes(body, 1).await.unwrap_err();
    assert_eq!(error.to_string(), "STALE_REVISION");
}
