//! Loopback coverage for Stop before and during a native preview open.
use super::*;
use axum::{
    Json, Router,
    extract::Path as RoutePath,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    routing::{delete, get, post},
};
use tokio::{
    net::TcpListener,
    sync::{Notify, mpsc, oneshot},
};

const BEARER: &str = "native-stop-owner";

fn check_bearer(headers: &HeaderMap) {
    assert_eq!(
        headers.get(AUTHORIZATION).unwrap().to_str().unwrap(),
        format!("Bearer {BEARER}")
    );
}

async fn verify_stop_during_attachment() {
    let root = tempfile::tempdir().unwrap();
    let root_path = std::fs::canonicalize(root.path()).unwrap();
    let build = "native-stop-test";
    let client = NativeClient::from_identity(
        root_path.clone(),
        None,
        None,
        build.into(),
        ClientLifetime::LongLived,
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let record = OwnerRecord {
        canonical_root: nw_platform::files::path_text(&root_path).unwrap(),
        root_id: "native-stop-root".into(),
        epoch: "native-stop-epoch".into(),
        build: build.into(),
        release_id: None,
        registry: registry_fingerprint(),
        port,
        bearer: BEARER.into(),
    };
    let runtime = nw_platform::security::private_directory(&root_path.join("runtime")).unwrap();
    nw_platform::security::write_private(
        &runtime.join("owner.json"),
        &serde_json::to_vec(&record).unwrap(),
        false,
    )
    .unwrap();
    let (seen, mut observed) = mpsc::unbounded_channel();
    let release = Arc::new(Notify::new());
    let health = {
        let release = release.clone();
        move |headers: HeaderMap| {
            let release = release.clone();
            let seen = seen.clone();
            let record = record.clone();
            async move {
                check_bearer(&headers);
                seen.send(()).unwrap();
                release.notified().await;
                Json(serde_json::json!({
                    "epoch": record.epoch,
                    "root_id": record.root_id,
                    "build": record.build,
                    "registry": record.registry,
                }))
            }
        }
    };
    let router = Router::new().route("/health", get(health));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let stop = CancellationToken::new();
    let (attached, ()) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(client.attach_native_picture(stop.cancelled()), async {
            observed.recv().await.unwrap();
            stop.cancel();
        })
    })
    .await
    .unwrap();
    assert!(attached.unwrap().is_none());
    assert!(client.native_picture_attachment.try_lock().is_err());
    assert!(client.cached.lock().await.is_none());
    release.notify_one();
    let gate = tokio::time::timeout(
        Duration::from_secs(2),
        client.native_picture_attachment.lock(),
    )
    .await
    .unwrap();
    assert_eq!(
        client
            .cached
            .lock()
            .await
            .as_ref()
            .map(|record| record.port),
        Some(port)
    );
    drop(gate);
    assert!(observed.try_recv().is_err());
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}

async fn verify_stop_during_open(descriptor: &Descriptor) {
    let Format::Rgba8 { width, height, .. } = descriptor.format else {
        panic!("Native Stop fixture requires a picture");
    };
    let input = OpenRequest {
        project_id: descriptor.project_id.clone(),
        sequence_id: descriptor.sequence_id.clone(),
        revision: descriptor.revision,
        range: descriptor.range,
        width,
        height,
        audio: false,
    };
    for (already_stopped, mismatched, withheld) in [
        (true, false, false),
        (false, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let client = NativeClient::from_identity(
            root.path().to_owned(),
            None,
            None,
            "native-stop-test".into(),
            ClientLifetime::LongLived,
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!(
            "http://{}/internal/native-previews",
            listener.local_addr().unwrap()
        );
        let (opened_tx, mut observed_open) = mpsc::unbounded_channel();
        let (closed_tx, mut observed_close) = mpsc::unbounded_channel();
        let release = Arc::new(Notify::new());
        let open = {
            let release = release.clone();
            let mut opened = Opened {
                picture: descriptor.clone(),
                sound: None,
            };
            if mismatched {
                opened.picture.revision = nw_domain::projects::Revision(descriptor.revision.0 + 1);
            }
            move |headers: HeaderMap, Json(request): Json<OpenRequest>| {
                let opened = opened.clone();
                let release = release.clone();
                let opened_tx = opened_tx.clone();
                async move {
                    check_bearer(&headers);
                    opened_tx.send(request).unwrap();
                    release.notified().await;
                    Json(opened)
                }
            }
        };
        let close = move |headers: HeaderMap, RoutePath(id): RoutePath<String>| {
            let closed_tx = closed_tx.clone();
            async move {
                check_bearer(&headers);
                closed_tx.send(id).unwrap();
                StatusCode::NO_CONTENT
            }
        };
        let router = Router::new()
            .route("/internal/native-previews", post(open))
            .route("/internal/native-previews/{id}", delete(close));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let stop = CancellationToken::new();
        if already_stopped {
            stop.cancel();
        }
        let (stop_observed, stopped) = oneshot::channel();
        let opening = client.open_native_picture(&base, BEARER, &input, async {
            stop.cancelled().await;
            let _ = stop_observed.send(());
        });
        let control = async {
            if already_stopped {
                return;
            }
            let posted = observed_open.recv().await.unwrap();
            assert_eq!(
                serde_json::to_value(posted).unwrap(),
                serde_json::to_value(&input).unwrap()
            );
            stop.cancel();
            stopped.await.unwrap();
            if !withheld {
                release.notify_one();
            }
        };
        let (opened, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(opening, control)
        })
        .await
        .unwrap();
        assert!(opened.unwrap().is_none());
        if !already_stopped && !mismatched && !withheld {
            assert_eq!(
                observed_close.try_recv().unwrap(),
                descriptor.session_id.as_str()
            );
        }
        assert!(observed_close.try_recv().is_err());
        assert!(observed_open.try_recv().is_err());
        if withheld {
            release.notify_one();
        }
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
    }
}

pub(super) async fn verify_native_stop(descriptor: &Descriptor) {
    verify_stop_during_attachment().await;
    verify_stop_during_open(descriptor).await;
}
