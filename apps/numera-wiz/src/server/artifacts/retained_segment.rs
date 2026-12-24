//! Hand retained preview bytes to HTTP under the current media and transport guards.
use super::*;
use bytes::Bytes;
use nw_service::BrowserSegmentDelivery;
use tokio_util::sync::DropGuard;

struct Prepared {
    delivery: BrowserSegmentDelivery,
    transport: Option<ArtifactFrameGrant>,
    bytes: Bytes,
}

fn prepare(
    authority: DownloadAuthority,
    id: String,
    cancel: CancellationToken,
    retained: Option<(BrowserSegmentDelivery, Bytes)>,
) -> tokio::task::JoinHandle<nw_domain::Result<Prepared>> {
    tokio::task::spawn_blocking(move || {
        // Capture transport first so a later profile update cannot ride on a new grant.
        let transport = authority.frame_grant()?;
        let delivery = authority.owner.service.prepare_browser_segment_delivery(
            &authority.context,
            &id,
            &cancel,
        )?;
        authority.ensure_running()?;
        let bytes = match retained {
            Some((previous, bytes)) if delivery.same_retained_segment(&previous) => bytes,
            Some(_) => return Err(DomainError::object_not_found()),
            None => Bytes::copy_from_slice(delivery.bytes()),
        };
        Ok(Prepared {
            delivery,
            transport,
            bytes,
        })
    })
}

struct RetainedBody {
    id: String,
    authority: DownloadAuthority,
    prepared: Option<Prepared>,
    pending: Option<tokio::task::JoinHandle<nw_domain::Result<Prepared>>>,
    remaining: u64,
    cancel: CancellationToken,
    _guard: DropGuard,
}

impl RetainedBody {
    fn fail(&mut self, error: DomainError) -> FramePoll {
        self.cancel.cancel();
        self.remaining = 0;
        self.prepared = None;
        self.pending = None;
        Poll::Ready(Some(Err(body_error(error))))
    }
}

impl http_body::Body for RetainedBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> FramePoll {
        let state = self.get_mut();
        if state.remaining == 0 {
            return Poll::Ready(None);
        }
        if let Err(error) = state.authority.ensure_running() {
            return state.fail(error);
        }
        let prepared = if let Some(prepared) = state.prepared.take() {
            if prepared.delivery.requires_source_recheck() {
                // The response may have waited before its first body demand.
                // Keep the original frame grant and bytes while checking the file.
                state.pending = Some(tokio::task::spawn_blocking(move || {
                    prepared.delivery.revalidate_source()?;
                    Ok(prepared)
                }));
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            prepared
        } else if let Some(pending) = state.pending.as_mut() {
            let result = std::task::ready!(std::future::Future::poll(Pin::new(pending), cx));
            state.pending = None;
            match result {
                Ok(Ok(prepared)) => prepared,
                Ok(Err(error)) => return state.fail(error),
                Err(_) => return state.fail(worker_failed()),
            }
        } else {
            return state.fail(worker_failed());
        };
        let service = &state.authority.owner.service;
        let handoff = || {
            let frame = || {
                state.authority.ensure_running()?;
                Ok(http_body::Frame::data(prepared.bytes.clone()))
            };
            if let Some(grant) = prepared.transport.as_ref() {
                match service.try_handoff_artifact_frame(grant, (), |()| frame())? {
                    Ok(frame) => frame.map(Some),
                    Err(()) => Ok(None),
                }
            } else {
                frame().map(Some)
            }
        };
        match service.try_handoff_browser_segment(
            &state.authority.context,
            &state.id,
            &prepared.delivery,
            handoff,
        ) {
            Ok(Some(frame)) => {
                state.remaining = 0;
                Poll::Ready(Some(Ok(frame)))
            }
            Ok(None) => {
                state.pending = Some(prepare(
                    state.authority.clone(),
                    state.id.clone(),
                    state.cancel.clone(),
                    Some((prepared.delivery, prepared.bytes)),
                ));
                cx.waker().wake_by_ref();
                Poll::Pending
            }
            Err(error) => state.fail(error),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.remaining == 0
    }

    fn size_hint(&self) -> http_body::SizeHint {
        http_body::SizeHint::with_exact(self.remaining)
    }
}

fn worker_failed() -> DomainError {
    DomainError::new("WORKER_FAILED", "Preview delivery failed")
}

pub(in crate::server) async fn response(
    owner: Arc<Owner>,
    authority: DownloadAuthority,
    id: String,
) -> Response {
    let cancel = authority.listener_stop.child_token();
    let guard = cancel.clone().drop_guard();
    let worker = prepare(authority.clone(), id.clone(), cancel.clone(), None);
    let result = tokio::select! {
        biased;
        _ = owner.stop.cancelled() => {
            return rejected(DomainError::new("OWNER_STOPPING", "Artifact listener is draining"));
        }
        result = worker => result,
    };
    let prepared = match result {
        Ok(Ok(prepared)) => prepared,
        Ok(Err(error)) => return rejected(error),
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "WORKER_FAILED",
                "Preview delivery failed",
            );
        }
    };
    (
        [
            (header::CONTENT_TYPE, "video/mp4"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        axum::body::Body::new(RetainedBody {
            id,
            authority,
            remaining: prepared.bytes.len() as u64,
            prepared: Some(prepared),
            pending: None,
            cancel,
            _guard: guard,
        }),
    )
        .into_response()
}
