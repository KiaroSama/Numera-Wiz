//! Keep the real owner transfer open after delivering a measured prefix.
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use std::{
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{net::TcpListener, sync::mpsc, task::JoinHandle};
use tokio_util::sync::CancellationToken;

type BodyFrame = Result<http_body::Frame<Bytes>, std::io::Error>;

#[derive(Clone)]
struct Relay {
    upstream: String,
    artifact_route: String,
    prefix: u64,
    delivered: Arc<AtomicU64>,
    done: CancellationToken,
    client: reqwest::Client,
}

struct RelayBody(mpsc::Receiver<BodyFrame>);
impl http_body::Body for RelayBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<BodyFrame>> {
        self.get_mut().0.poll_recv(context)
    }
}

async fn upstream_response(relay: &Relay, request: Request) -> Option<reqwest::Response> {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path_and_query()?.as_str();
    let body = axum::body::to_bytes(body, 1024 * 1024).await.ok()?;
    let mut upstream = relay
        .client
        .request(parts.method, format!("{}{path}", relay.upstream))
        .body(body);
    for (name, value) in &parts.headers {
        if *name != header::HOST
            && *name != header::CONNECTION
            && *name != header::CONTENT_LENGTH
            && *name != header::TRANSFER_ENCODING
        {
            upstream = upstream.header(name, value);
        }
    }
    upstream.send().await.ok()
}

async fn forward(State(relay): State<Relay>, request: Request) -> Response {
    let hold =
        request.method() == axum::http::Method::GET && request.uri().path() == relay.artifact_route;
    let Some(mut upstream) = upstream_response(&relay, request).await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    if hold
        && (upstream.status() != StatusCode::OK
            || upstream
                .content_length()
                .is_none_or(|bytes| bytes <= relay.prefix))
    {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let status = upstream.status();
    let headers = upstream.headers().clone();
    let (send, receive) = mpsc::channel(2);
    tokio::spawn(async move {
        let mut remaining = relay.prefix;
        loop {
            if hold && remaining == 0 {
                tokio::select! {
                    _ = send.closed() => {}
                    _ = relay.done.cancelled() => {}
                }
                return;
            }
            let piece = tokio::select! {
                _ = send.closed() => return,
                _ = relay.done.cancelled() => return,
                piece = upstream.chunk() => piece,
            };
            match piece {
                Ok(Some(mut bytes)) => {
                    if hold {
                        bytes.truncate(bytes.len().min(remaining as usize));
                        remaining -= bytes.len() as u64;
                    }
                    if send.send(Ok(http_body::Frame::data(bytes))).await.is_err() {
                        return;
                    }
                    if hold {
                        relay
                            .delivered
                            .store(relay.prefix - remaining, Ordering::Release);
                    }
                }
                Ok(None) => return,
                Err(_) => {
                    let _ = send
                        .send(Err(std::io::Error::other("Owner relay ended")))
                        .await;
                    return;
                }
            }
        }
    });
    let mut response = Response::new(Body::new(RelayBody(receive)));
    *response.status_mut() = status;
    for (name, value) in &headers {
        if *name != header::CONNECTION && *name != header::TRANSFER_ENCODING {
            response.headers_mut().append(name, value.clone());
        }
    }
    response
}

pub(super) struct TransferBarrier {
    record: PathBuf,
    original: Vec<u8>,
    redirected: Vec<u8>,
    relay: Relay,
    task: JoinHandle<()>,
}

impl TransferBarrier {
    pub(super) async fn start(data: &std::path::Path, artifact_id: &str) -> Self {
        let record = data.join("runtime/owner.json");
        let original = nw_platform::security::read_private(&record, 16384).unwrap();
        let mut redirected: serde_json::Value = serde_json::from_slice(&original).unwrap();
        let original_port = redirected["port"].as_u64().unwrap();
        assert!((1..=65535).contains(&original_port));
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        redirected["port"] = serde_json::json!(listener.local_addr().unwrap().port());
        let redirected = serde_json::to_vec(&redirected).unwrap();
        let relay = Relay {
            upstream: format!("http://127.0.0.1:{original_port}"),
            artifact_route: format!("/api/v1/artifacts/{artifact_id}/bytes"),
            prefix: 2 * nw_domain::artifacts::ARTIFACT_CHUNK_BYTES as u64,
            delivered: Arc::default(),
            done: CancellationToken::new(),
            client: reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(120))
                .build()
                .unwrap(),
        };
        let proxy = Router::new().fallback(forward).with_state(relay.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, proxy).await.unwrap();
        });
        nw_platform::security::write_private(&record, &redirected, true).unwrap();
        Self {
            record,
            original,
            redirected,
            relay,
            task,
        }
    }

    pub(super) fn held_bytes(&self) -> Option<u64> {
        let delivered = self.relay.delivered.load(Ordering::Acquire);
        (delivered == self.relay.prefix).then_some(delivered)
    }

    pub(super) fn stop(self) {
        assert_eq!(
            nw_platform::security::read_private(&self.record, 16384).unwrap(),
            self.redirected,
        );
        nw_platform::security::write_private(&self.record, &self.original, true).unwrap();
    }
}

impl Drop for TransferBarrier {
    fn drop(&mut self) {
        self.relay.done.cancel();
        self.task.abort();
        if nw_platform::security::read_private(&self.record, 16384)
            .ok()
            .as_deref()
            == Some(self.redirected.as_slice())
        {
            let _ = nw_platform::security::write_private(&self.record, &self.original, true);
        }
    }
}
