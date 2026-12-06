//! Loopback clock acknowledgement and admission cases.
use super::*;
use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::put};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::{Notify, mpsc};

#[derive(Clone, Copy)]
enum Case {
    AdmitRetry,
    RepeatRefusal,
    HandlerLimit,
    WrongAck,
    Stop,
}

pub(super) async fn verify_admission_retry(descriptor: &Descriptor) {
    for case in [
        Case::AdmitRetry,
        Case::RepeatRefusal,
        Case::HandlerLimit,
        Case::WrongAck,
        Case::Stop,
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let route = "/internal/native-previews/00000000-0000-4000-8000-000000000001";
        let session = format!("http://{}{route}", listener.local_addr().unwrap());
        let attempts = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let done = CancellationToken::new();
        let (events, mut updates) = mpsc::channel(3);
        let handler = {
            let attempts = attempts.clone();
            let release = release.clone();
            let done = done.clone();
            move |Json(update): Json<ClockUpdate>| {
                let index = attempts.fetch_add(1, Ordering::AcqRel);
                events.try_send(update).unwrap();
                let release = release.clone();
                let done = done.clone();
                async move {
                    if matches!(case, Case::AdmitRetry) && index == 1 {
                        release.notified().await;
                        return StatusCode::NO_CONTENT.into_response();
                    }
                    if matches!(case, Case::WrongAck) {
                        return StatusCode::OK.into_response();
                    }
                    if matches!(case, Case::Stop) {
                        done.cancel();
                    }
                    let message = if matches!(case, Case::HandlerLimit) {
                        "Native preview worker capacity reached"
                    } else {
                        "HTTP admission capacity reached"
                    };
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(serde_json::json!({"error":{"code":"RESOURCE_LIMIT","message":message}})),
                    )
                        .into_response()
                }
            }
        };
        let router = Router::new().route(&format!("{route}/clock"), put(handler));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let root = tempfile::tempdir().unwrap();
        let client = NativeClient::from_identity(
            root.path().to_owned(),
            None,
            None,
            "clock-admission-test".into(),
            ClientLifetime::LongLived,
        )
        .unwrap();
        let (position, mut reading) = watch::channel(descriptor.range.start);
        let clock = PlaybackClock::Monotonic(tokio::time::Instant::now() - Duration::from_secs(1));
        let advance = client.advance_native_picture(
            &session,
            "clock-admission-test",
            descriptor,
            clock,
            &position,
            &done,
        );
        let expected = if matches!(case, Case::AdmitRetry | Case::RepeatRefusal) {
            2
        } else {
            1
        };
        let authority = async {
            for _ in 0..expected {
                let update = updates.recv().await.unwrap();
                assert_eq!(update.generation, descriptor.generation);
                assert_eq!(update.at, descriptor.range.end);
                assert_eq!(*reading.borrow(), descriptor.range.start);
            }
            if matches!(case, Case::AdmitRetry) {
                release.notify_one();
                reading.changed().await.unwrap();
                assert_eq!(*reading.borrow(), descriptor.range.end);
                done.cancel();
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(advance, authority)
        })
        .await
        .unwrap();
        assert_eq!(attempts.load(Ordering::Acquire), expected);
        assert_eq!(
            result.is_ok(),
            matches!(case, Case::AdmitRetry | Case::Stop)
        );
        if !matches!(case, Case::AdmitRetry) {
            assert_eq!(*reading.borrow(), descriptor.range.start);
        }
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
    }
}
