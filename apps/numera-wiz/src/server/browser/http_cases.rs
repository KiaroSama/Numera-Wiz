//! Actual HTTP boundary and pairing invalidation assertions.
use super::{
    test_harness::{fixture, pairing},
    *,
};

pub(super) async fn embedded_namespace_pairing_and_leases_enforce_the_actual_http_boundary() {
    let fixture = fixture().await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for asset in crate::web_assets::ASSETS {
        let path = if asset.path == "index.html" {
            "/".into()
        } else {
            format!("/{}", asset.path)
        };
        let response = client
            .get(format!("{}{path}", fixture.endpoint))
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        assert_eq!(response.headers()["X-Content-Type-Options"], "nosniff");
        assert_eq!(response.headers()[header::CONTENT_TYPE], asset.mime);
        assert!(
            response.headers()["Content-Security-Policy"]
                .to_str()
                .unwrap()
                .contains("script-src 'self' 'wasm-unsafe-eval'")
        );
        assert_eq!(response.bytes().await.unwrap().as_ref(), asset.bytes);
    }
    assert_eq!(
        client
            .get(format!("{}/assets/upload.html", fixture.endpoint))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    let url = pairing(&fixture).await;
    let proof = url.split("#pair=").nth(1).unwrap();
    let route = format!("{}/api/v1/pairing/exchange", fixture.endpoint);
    assert_eq!(
        client
            .post(&route)
            .header(header::ORIGIN, "null")
            .json(&json!({"proof":proof}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    let response = client
        .post(&route)
        .header(header::ORIGIN, &fixture.endpoint)
        .json(&json!({"proof":proof}))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let credential: Value = response.json().await.unwrap();
    let bearer = credential["bearer"].as_str().unwrap();
    assert_eq!(
        client
            .post(&route)
            .header(header::ORIGIN, &fixture.endpoint)
            .json(&json!({"proof":proof}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let health: Value = client
        .post(format!("{}/api/v1/session", fixture.endpoint))
        .bearer_auth(bearer)
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["ui_source"], crate::web_assets::UI_SOURCE);
    assert_eq!(health["registry"], registry_fingerprint());
    let id = uuid::Uuid::new_v4().to_string();
    let lease = format!("{}/api/v1/lease", fixture.endpoint);
    assert!(
        client
            .post(&lease)
            .bearer_auth(bearer)
            .json(&json!({"id":id}))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert_eq!(fixture.owner.leases.lock().await.len(), 1);
    assert!(
        client
            .post(&lease)
            .bearer_auth(bearer)
            .json(&json!({"id":id,"release":true}))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert!(fixture.owner.leases.lock().await.is_empty());
    let agent = fixture
        .owner
        .service
        .credential_for_origin("agent", Some(fixture.endpoint.clone()))
        .unwrap();
    assert_eq!(
        client
            .post(&lease)
            .bearer_auth(agent)
            .json(&json!({"id":id}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
}
pub(super) async fn old_pairing_proof_cannot_reactivate_when_the_same_origin_reopens() {
    let fixture = fixture().await;
    let old = pairing(&fixture).await;
    let proof = old.split("#pair=").nth(1).unwrap().to_owned();
    {
        let mut listener = fixture.owner.public.lock().await;
        let listener = listener.as_mut().unwrap();
        listener.stop.cancel();
        listener.stop = CancellationToken::new();
    }
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{}/api/v1/pairing/exchange", fixture.endpoint))
        .header(header::ORIGIN, &fixture.endpoint)
        .json(&json!({"proof":proof}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
