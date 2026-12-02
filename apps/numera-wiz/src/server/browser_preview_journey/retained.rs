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
