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
use nw_service::{
    ArtifactFrameGrant, BrowserMp4Part, BrowserProgramMonitorCapture, BrowserProgramTransfer,
};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    pin::Pin,
    task::{Context as TaskContext, Poll},
};

pub(super) enum ProgramPart {
    Data(Bytes),
    End,
}

type AuthorizedPart = (ProgramPart, Option<ArtifactFrameGrant>);
type PartFuture = Pin<
    Box<dyn Future<Output = (BrowserProgramTransfer, nw_domain::Result<AuthorizedPart>)> + Send>,
>;

pub(super) async fn transport_grant(
    authority: DownloadAuthority,
) -> nw_domain::Result<Option<ArtifactFrameGrant>> {
    tokio::task::spawn_blocking(move || authority.frame_grant())
        .await
        .map_err(|_| DomainError::new("WORKER_FAILED", "Program frame authority worker failed"))?
}

fn pending_part(
    authority: DownloadAuthority,
    mut transfer: BrowserProgramTransfer,
    retained: Option<ProgramPart>,
) -> PartFuture {
    Box::pin(async move {
        let result = async {
            // Profile changes after this snapshot invalidate the transport grant.
            // The later program check must run against the same or newer policy.
            let grant = transport_grant(authority).await?;
            let part = if let Some(part) = retained {
                transfer.authorize_handoff().await?;
                part
            } else {
                match transfer.next_part().await? {
                    Some(BrowserMp4Part::Fragment(bytes)) => ProgramPart::Data(bytes.into()),
                    None => ProgramPart::End,
                    Some(BrowserMp4Part::Initialization { .. }) => {
                        return Err(DomainError::new(
                            "INVALID_BROWSER_PREVIEW",
                            "Repeated program initialization",
                        ));
                    }
                }
            };
            Ok((part, grant))
        }
        .await;
        (transfer, result)
    })
}

pub(super) fn frame_under_authority(
    authority: &DownloadAuthority,
    part: ProgramPart,
) -> nw_domain::Result<Option<Frame<Bytes>>> {
    authority.ensure_running()?;
    Ok(match part {
        ProgramPart::Data(bytes) => Some(Frame::data(bytes)),
        ProgramPart::End => None,
    })
}

pub(super) async fn check_authority(authority: DownloadAuthority) -> nw_domain::Result<()> {
    tokio::task::spawn_blocking(move || authority.check())
        .await
        .map_err(|_| DomainError::new("WORKER_FAILED", "Program authority worker failed"))?
}

#[cfg(test)]
pub(super) const TEST_MONITOR_DECISION: &str = "x-numera-test-monitor-decision";

#[cfg(test)]
#[derive(Clone, Default)]
pub(super) struct TestMonitorClock(Arc<SyncMutex<Option<Instant>>>);

#[cfg(all(test, feature = "embedded-web"))]
impl TestMonitorClock {
    pub(super) fn freeze(&self) -> TestMonitorFreeze<'_> {
        let mut value = self.0.lock().unwrap();
        assert!(value.is_none());
        *value = Some(Instant::now());
        TestMonitorFreeze(self)
    }

    fn now(&self) -> Instant {
        self.0.lock().unwrap().unwrap_or_else(Instant::now)
    }
}

#[cfg(all(test, not(feature = "embedded-web")))]
impl TestMonitorClock {
    fn now(&self) -> Instant {
        self.0.lock().unwrap().unwrap_or_else(Instant::now)
    }
}

#[cfg(all(test, feature = "embedded-web"))]
pub(super) struct TestMonitorFreeze<'a>(&'a TestMonitorClock);

#[cfg(all(test, feature = "embedded-web"))]
impl Drop for TestMonitorFreeze<'_> {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap() = None;
    }
}

pub(super) struct ProgramBody {
    initialization: Option<Bytes>,
    transfer: Option<BrowserProgramTransfer>,
    next: Option<PartFuture>,
    authority: DownloadAuthority,
    monitor: Option<BrowserProgramMonitorCapture>,
    ended: bool,
}

impl ProgramBody {
    #[cfg(test)]
    pub(super) fn for_test(authority: DownloadAuthority, ended: bool) -> Self {
        Self {
            initialization: None,
            transfer: None,
            next: None,
            authority,
            monitor: None,
            ended,
        }
    }

    #[cfg(test)]
    pub(super) fn fail_for_test(
        &mut self,
        error: DomainError,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        self.fail(error)
    }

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
        if let Err(error) = self.authority.ensure_running() {
            return self.fail(error);
        }
        if let Some(transfer) = self.transfer.take() {
            let initialization = self.initialization.take().map(ProgramPart::Data);
            self.next = Some(pending_part(
                self.authority.clone(),
                transfer,
                initialization,
            ));
        }
        let pending = self
            .next
            .as_mut()
            .expect("Program stream owns one fragment read");
        let (mut transfer, result) = std::task::ready!(pending.as_mut().poll(context));
        self.next = None;
        let (part, grant) = match result {
            Ok(value) => value,
            Err(error) => return self.fail(error),
        };
        let authority = &self.authority;
        let frame = match transfer.try_handoff(part, |part| {
            if let Some(grant) = grant {
                authority
                    .owner
                    .service
                    .try_handoff_artifact_frame(&grant, part, |part| {
                        frame_under_authority(authority, part)
                    })
            } else {
                Ok(Ok(frame_under_authority(authority, part)))
            }
        }) {
            Ok(Ok(frame)) => frame,
            Ok(Err(part)) => {
                self.next = Some(pending_part(self.authority.clone(), transfer, Some(part)));
                context.waker().wake_by_ref();
                return Poll::Pending;
            }
            Err(error) => return self.fail(error),
        };
        match frame {
            Ok(Some(frame)) => {
                self.transfer = Some(transfer);
                Poll::Ready(Some(Ok(frame)))
            }
            Ok(None) => {
                if let Some(mut monitor) = self.monitor.take()
                    && let Err(error) = monitor.delivered()
                {
                    return self.fail(error);
                }
                self.ended = true;
                Poll::Ready(None)
            }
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
    #[cfg(test)] test_clock: Option<Extension<TestMonitorClock>>,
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
        check_authority(authority.clone()).await?;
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
        check_authority(authority.clone()).await?;
        let monitor = if monitored {
            let binding = monitor_binding(&authority);
            let listener = authority.listener_stop.clone();
            #[cfg(test)]
            let capture = if let Some(Extension(clock)) = test_clock {
                transfer.begin_monitor_with_clock(binding, listener, move || clock.now())?
            } else {
                transfer.begin_monitor(binding, listener)?
            };
            #[cfg(not(test))]
            let capture = transfer.begin_monitor(binding, listener)?;
            Some(capture)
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

pub(super) fn monitor_binding(authority: &DownloadAuthority) -> [u8; 32] {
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
