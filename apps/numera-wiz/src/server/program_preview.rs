//! Stream verified MP4 fragments under the paired client's current authority.
use super::{
    artifacts::{DownloadAuthority, rejected},
    *,
};
use axum::{
    Extension,
    body::Body,
    extract::{OriginalUri, Path},
    http::{HeaderMap, HeaderValue},
};
use bytes::Bytes;
use http_body::Frame;
use nw_domain::{
    DomainError,
    preview::{
        ProgramPlaybackRequest,
        program_delivery::{PROGRAM_MONITOR_HEADER, PROGRAM_MONITOR_REQUEST},
    },
};
use nw_service::{BrowserMp4Part, BrowserProgramMonitorCapture, BrowserProgramTransfer};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    pin::Pin,
    task::{Context as TaskContext, Poll},
};

type PartFuture = Pin<
    Box<
        dyn Future<
                Output = (
                    BrowserProgramTransfer,
                    nw_domain::Result<Option<BrowserMp4Part>>,
                ),
            > + Send,
    >,
>;

#[cfg(test)]
pub(super) const TEST_MONITOR_DECISION: &str = "x-numera-test-monitor-decision";

struct ProgramBody {
    initialization: Option<Bytes>,
    transfer: Option<BrowserProgramTransfer>,
    next: Option<PartFuture>,
    authority: DownloadAuthority,
    monitor: Option<BrowserProgramMonitorCapture>,
    ended: bool,
}

impl ProgramBody {
    fn fail(&mut self, error: DomainError) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        self.ended = true;
        self.initialization = None;
        self.transfer = None;
        self.next = None;
        self.monitor = None;
        Poll::Ready(Some(Err(axum::Error::new(std::io::Error::other(
            error.code,
        )))))
    }
}

impl http_body::Body for ProgramBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        if self.ended {
            return Poll::Ready(None);
        }
        if let Err(error) = self.authority.check() {
            return self.fail(error);
        }
        if let Some(initialization) = self.initialization.take() {
            return Poll::Ready(Some(Ok(Frame::data(initialization))));
        }
        if let Some(mut transfer) = self.transfer.take() {
            self.next = Some(Box::pin(async move {
                let part = transfer.next_part().await;
                (transfer, part)
            }));
        }
        let pending = self
            .next
            .as_mut()
            .expect("Program stream owns one fragment read");
        let (transfer, part) = std::task::ready!(pending.as_mut().poll(context));
        self.next = None;
        self.transfer = Some(transfer);
        if let Err(error) = self.authority.check() {
            return self.fail(error);
        }
        match part {
            Ok(Some(BrowserMp4Part::Fragment(bytes))) => {
                Poll::Ready(Some(Ok(Frame::data(bytes.into()))))
            }
            Ok(None) => {
                if let Some(mut monitor) = self.monitor.take()
                    && let Err(error) = monitor.delivered()
                {
                    return self.fail(error);
                }
                self.ended = true;
                self.transfer = None;
                Poll::Ready(None)
            }
            Ok(Some(BrowserMp4Part::Initialization { .. })) => self.fail(DomainError::new(
                "INVALID_BROWSER_PREVIEW",
                "Repeated program initialization",
            )),
            Err(error) => self.fail(error),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.ended
    }
}

pub(super) async fn open(
    State(owner): State<Arc<Owner>>,
    Extension(authority): Extension<DownloadAuthority>,
    OriginalUri(uri): OriginalUri,
    request_headers: HeaderMap,
    Json(input): Json<ProgramPlaybackRequest>,
) -> Response {
    if uri.query().is_some() {
        return rejected(DomainError::new(
            "VALIDATION_ERROR",
            "Program preview does not accept query parameters",
        ));
    }
    let mut monitor_headers = request_headers.get_all(PROGRAM_MONITOR_HEADER).iter();
    let monitored = match (monitor_headers.next(), monitor_headers.next()) {
        (None, None) => false,
        (Some(value), None) if value == PROGRAM_MONITOR_REQUEST => true,
        _ => {
            return rejected(DomainError::new(
                "VALIDATION_ERROR",
                "Invalid program monitor version",
            ));
        }
    };
    let start = tokio::time::timeout(Duration::from_secs(22), async {
        authority.check()?;
        let mut transfer = owner
            .service
            .open_browser_program(
                authority.context.clone(),
                input,
                authority.listener_stop.clone(),
            )
            .await?;
        let Some(BrowserMp4Part::Initialization { mime_type, bytes }) =
            transfer.next_part().await?
        else {
            return Err(DomainError::new(
                "INVALID_BROWSER_PREVIEW",
                "Program preview has no initialization",
            ));
        };
        let content_type = HeaderValue::from_str(&mime_type).map_err(|_| {
            DomainError::new("INVALID_BROWSER_PREVIEW", "Invalid program video settings")
        })?;
        authority.check()?;
        let monitor = if monitored {
            Some(
                transfer
                    .begin_monitor(monitor_binding(&authority), authority.listener_stop.clone())?,
            )
        } else {
            None
        };
        Ok::<_, DomainError>((transfer, content_type, bytes, monitor))
    })
    .await;
    match start {
        Ok(Ok((transfer, content_type, bytes, monitor))) => {
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, content_type);
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            if let Some(monitor) = monitor.as_ref() {
                let Ok(value) = HeaderValue::from_str(&monitor.id().to_string()) else {
                    return rejected(DomainError::new(
                        "INTERNAL_ERROR",
                        "Could not encode the program monitor identity",
                    ));
                };
                headers.insert(PROGRAM_MONITOR_HEADER, value);
            }
            (
                headers,
                Body::new(ProgramBody {
                    initialization: Some(bytes.into()),
                    transfer: Some(transfer),
                    next: None,
                    authority,
                    monitor,
                    ended: false,
                }),
            )
                .into_response()
        }
        Ok(Err(error)) => rejected(error),
        Err(_) => failure(
            StatusCode::REQUEST_TIMEOUT,
            "PROCESS_TIMEOUT",
            "Program playback did not prepare before the deadline",
        ),
    }
}

fn monitor_binding(authority: &DownloadAuthority) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"NumeraWiz.ProgramMonitor.v1\0");
    for field in [&authority.origin, &authority.token] {
        let value = field.as_deref().unwrap_or_default().as_bytes();
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value);
    }
    hash.finalize().into()
}

pub(super) async fn refresh_monitor(
    Path(id): Path<uuid::Uuid>,
    Extension(authority): Extension<DownloadAuthority>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    check_monitor(id, authority, uri, true).await
}

pub(super) async fn close_monitor(
    Path(id): Path<uuid::Uuid>,
    Extension(authority): Extension<DownloadAuthority>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    check_monitor(id, authority, uri, false).await
}

async fn check_monitor(
    id: uuid::Uuid,
    authority: DownloadAuthority,
    uri: axum::http::Uri,
    refresh: bool,
) -> Response {
    if uri.query().is_some() {
        return rejected(DomainError::new(
            "VALIDATION_ERROR",
            "Program monitors do not accept query parameters",
        ));
    }
    let result = tokio::task::spawn_blocking(move || {
        authority.check()?;
        let binding = monitor_binding(&authority);
        let service = &authority.owner.service;
        if refresh {
            service.refresh_program_monitor(id, &authority.context, binding)?;
        } else {
            service.close_program_monitor(id, &authority.context, binding)?;
        }
        authority.check()
    })
    .await;
    match result {
        Ok(Ok(())) => (
            [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))],
            StatusCode::NO_CONTENT,
        )
            .into_response(),
        Ok(Err(error)) => {
            // A HEAD response drops its error body. Keep the exact owner decision
            // observable only in the hosted test binary.
            #[cfg(test)]
            let decision = HeaderValue::from_str(&error.code).ok().filter(|_| refresh);
            let response = rejected(error);
            #[cfg(test)]
            let response = if let Some(code) = decision {
                let mut response = response;
                response.headers_mut().insert(TEST_MONITOR_DECISION, code);
                response
            } else {
                response
            };
            response
        }
        Err(_) => rejected(DomainError::new(
            "WORKER_FAILED",
            "Program monitor authority worker failed",
        )),
    }
}
