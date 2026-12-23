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

pub(super) async fn assert_buffer_invalidated(body: axum::body::Body, code: &str) {
    let mut body = std::pin::pin!(body);
    let first =
        std::future::poll_fn(|context| http_body::Body::poll_frame(body.as_mut(), context)).await;
    let error = first
        .expect("An invalidated body must reject its first frame")
        .expect_err("An invalidated body emitted a frame");
    assert_eq!(error.to_string(), code);
}

pub(super) async fn change_source(path: &str) {
    use tokio::io::AsyncWriteExt as _;
    let mut file = tokio::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .await
        .unwrap();
    file.write_all(b"changed").await.unwrap();
    file.flush().await.unwrap();
}

pub(super) async fn verify_scoped_source_handoff(
    service: &Arc<Service>,
    context: &Context,
    url: &str,
) {
    use nw_domain::access::AccessProfile;
    const SOURCE_COMMAND: &str = "previews.source_segment";

    let url = reqwest::Url::parse(url).unwrap();
    let id = url.path_segments().unwrap().nth(3).unwrap().to_owned();
    let context = context.clone();
    let initial = {
        let service = service.clone();
        tokio::task::spawn_blocking(move || {
            service
                .store
                .get::<AccessProfile>("profile/browser")
                .unwrap()
                .unwrap()
        })
        .await
        .unwrap()
    };
    assert_eq!(initial.principal, context.principal);
    assert!(initial.allows_command(SOURCE_COMMAND));
    let prepare = || {
        let service = service.clone();
        let context = context.clone();
        let id = id.clone();
        tokio::task::spawn_blocking(move || {
            service.prepare_browser_segment_delivery(
                &context,
                &id,
                &tokio_util::sync::CancellationToken::new(),
            )
        })
    };
    let cached = prepare().await.unwrap().unwrap();
    assert!(!cached.bytes().is_empty());
    assert_eq!(
        service
            .try_handoff_browser_segment(&context, &id, &cached, || Ok(Some(true)))
            .unwrap(),
        Some(true)
    );

    let owner = service.owner();
    let scope = service
        .dispatch(
            owner.clone(),
            Request::query("access.replay_scope.create", serde_json::json!({})),
        )
        .await;
    let scope = scope.result.unwrap()["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    let update = |key: &str, revision, commands| {
        let mut request = Request::query(
            "access.profiles.update",
            serde_json::json!({
                "name":initial.id,"expected_revision":revision,"enabled":initial.enabled,
                "client_sessions":initial.client_sessions,"mode":initial.mode,
                "owned_object_access":initial.owned_object_access,"allowed_command_ids":commands,
                "object_grants":initial.object_grants,"read_roots":initial.read_roots,
                "write_roots":initial.write_roots
            }),
        );
        request.request_id = key.into();
        request.idempotency_key = Some(key.into());
        request.replay_scope = Some(scope.clone());
        request
    };
    let mut reduced = initial.allowed_command_ids.clone();
    assert!(reduced.remove(SOURCE_COMMAND));
    let revoked = service
        .dispatch(
            owner.clone(),
            update("retained-source-revoke", initial.revision, reduced),
        )
        .await;
    assert!(revoked.ok, "{:?}", revoked.error);
    let revoked: AccessProfile = serde_json::from_value(revoked.result.unwrap()).unwrap();
    assert_eq!(revoked.principal, context.principal);
    assert!(revoked.enabled);
    assert!(
        service
            .try_handoff_browser_segment::<()>(&context, &id, &cached, || {
                panic!("Source part reached handoff under withdrawn policy")
            })
            .unwrap()
            .is_none()
    );
    assert_eq!(
        prepare().await.unwrap().err().unwrap().code,
        "PERMISSION_DENIED"
    );

    let restored = service
        .dispatch(
            owner,
            update(
                "retained-source-restore",
                revoked.revision,
                initial.allowed_command_ids.clone(),
            ),
        )
        .await;
    assert!(restored.ok, "{:?}", restored.error);
    let current = prepare().await.unwrap().unwrap();
    assert!(current.same_retained_segment(&cached));
    assert_eq!(
        service
            .try_handoff_browser_segment(&context, &id, &current, || Ok(Some(true)))
            .unwrap(),
        Some(true)
    );
}
