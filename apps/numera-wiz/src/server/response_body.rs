use super::{SyncMutex, Work};
use axum::body::Body;
use bytes::Bytes;
use http_body::{Body as HttpBody, Frame, SizeHint};
use std::{
    io,
    pin::Pin,
    sync::{Arc, MutexGuard},
    task::{Context, Poll, Waker},
};
use tokio::time::{Instant, sleep_until};
use tokio_util::task::AbortOnDropHandle;

struct BodyLease {
    // Drop the actual stream and signal its cancellation before releasing its admission.
    body: Pin<Box<Body>>,
    _work: Arc<Work>,
}

struct BodyState {
    lease: Option<BodyLease>,
    expired: bool,
    waker: Option<Waker>,
}

pub(super) struct ActiveBody {
    state: Arc<SyncMutex<BodyState>>,
    deadline: Instant,
    timer: AbortOnDropHandle<()>,
    size: SizeHint,
    inner_end: bool,
    finished: bool,
}

impl ActiveBody {
    pub(super) fn new(body: Body, deadline: Instant, work: Arc<Work>) -> Self {
        let size = body.size_hint();
        let inner_end = body.is_end_stream();
        let state = Arc::new(SyncMutex::new(BodyState {
            lease: Some(BodyLease {
                body: Box::pin(body),
                _work: work,
            }),
            expired: false,
            waker: None,
        }));
        let weak = Arc::downgrade(&state);
        let timer = AbortOnDropHandle::new(tokio::spawn(async move {
            sleep_until(deadline).await;
            if let Some(state) = weak.upgrade() {
                expire(&state);
            }
        }));
        Self {
            state,
            deadline,
            timer,
            size,
            inner_end,
            finished: false,
        }
    }

    fn timeout(&mut self) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        self.finished = true;
        self.timer.abort();
        Poll::Ready(Some(Err(axum::Error::new(io::Error::new(
            io::ErrorKind::TimedOut,
            "Response stream deadline exceeded",
        )))))
    }
}

fn lock(state: &SyncMutex<BodyState>) -> MutexGuard<'_, BodyState> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn expire(state: &SyncMutex<BodyState>) {
    let (lease, waker) = {
        let mut state = lock(state);
        state.expired = true;
        (state.lease.take(), state.waker.take())
    };
    drop(lease);
    if let Some(waker) = waker {
        waker.wake();
    }
}

impl HttpBody for ActiveBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let this = self.get_mut();
        if this.finished {
            return Poll::Ready(None);
        }
        if Instant::now() >= this.deadline {
            expire(&this.state);
        }
        let (lease, previous_waker) = {
            let mut state = lock(&this.state);
            (state.lease.take(), state.waker.take())
        };
        drop(previous_waker);
        let Some(mut lease) = lease else {
            return this.timeout();
        };

        // A current poll owns both the stream and its admission until the poll returns.
        // The deadline can mark expiry concurrently, even if stream code is blocking.
        let frame = lease.body.as_mut().poll_frame(cx);
        let size = lease.body.size_hint();
        let inner_end = lease.body.is_end_stream();
        let waker = frame.is_pending().then(|| cx.waker().clone());
        let mut state = lock(&this.state);
        if state.expired || Instant::now() >= this.deadline {
            state.expired = true;
            drop(state);
            drop(frame);
            drop(lease);
            return this.timeout();
        }
        this.size = size;
        this.inner_end = inner_end;
        if matches!(frame, Poll::Ready(None)) {
            drop(state);
            this.finished = true;
            this.timer.abort();
            drop(lease);
        } else {
            state.lease = Some(lease);
            state.waker = waker;
        }
        frame
    }

    fn is_end_stream(&self) -> bool {
        self.finished || self.inner_end
    }

    fn size_hint(&self) -> SizeHint {
        self.size
    }
}

#[cfg(test)]
pub(super) async fn verify_stalled_response_releases_work() {
    use std::{
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        task::Wake,
        time::Duration,
    };
    use tokio::{
        sync::{Notify, Semaphore},
        time::timeout,
    };

    struct Probe {
        polls: Arc<AtomicUsize>,
        slots: Arc<Semaphore>,
        dropped_with_admission: Arc<AtomicBool>,
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            self.dropped_with_admission
                .store(self.slots.available_permits() == 0, Ordering::Release);
        }
    }
    impl HttpBody for Probe {
        type Data = Bytes;
        type Error = io::Error;

        fn poll_frame(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
            self.polls.fetch_add(1, Ordering::AcqRel);
            Poll::Pending
        }

        fn size_hint(&self) -> SizeHint {
            SizeHint::with_exact(12)
        }
    }

    struct NotifyWake(Notify);
    impl Wake for NotifyWake {
        fn wake(self: Arc<Self>) {
            self.0.notify_one();
        }
    }

    for polled in [false, true] {
        let slots = Arc::new(Semaphore::new(1));
        let active = Arc::new(AtomicUsize::new(1));
        let polls = Arc::new(AtomicUsize::new(0));
        let dropped_with_admission = Arc::new(AtomicBool::new(false));
        let work = Work {
            active: active.clone(),
            public: None,
            public_mcp: None,
            _permit: slots.clone().try_acquire_owned().unwrap(),
        };
        let body = Body::new(Probe {
            polls: polls.clone(),
            slots: slots.clone(),
            dropped_with_admission: dropped_with_admission.clone(),
        });
        let mut response = ActiveBody::new(
            body,
            Instant::now() + Duration::from_millis(250),
            Arc::new(work),
        );
        assert_eq!(response.size_hint().exact(), Some(12));
        let wake = Arc::new(NotifyWake(Notify::new()));
        let waker = Waker::from(wake.clone());
        if polled {
            assert!(
                Pin::new(&mut response)
                    .poll_frame(&mut Context::from_waker(&waker))
                    .is_pending()
            );
            timeout(Duration::from_secs(5), wake.0.notified())
                .await
                .expect("the deadline must wake a pending response poll");
        }

        let _slot = timeout(Duration::from_secs(5), slots.acquire())
            .await
            .expect("the deadline must release admission without another response poll")
            .unwrap();
        assert_eq!(active.load(Ordering::Acquire), 0);
        assert!(dropped_with_admission.load(Ordering::Acquire));
        assert_eq!(polls.load(Ordering::Acquire), usize::from(polled));
        assert_eq!(response.size_hint().exact(), Some(12));
        assert!(!response.is_end_stream());
        let context = &mut Context::from_waker(&waker);
        let Poll::Ready(Some(Err(error))) = Pin::new(&mut response).poll_frame(context) else {
            panic!("the expired stream must report a single deadline error");
        };
        assert_eq!(error.to_string(), "Response stream deadline exceeded");
        assert!(response.is_end_stream());
        assert!(matches!(
            Pin::new(&mut response).poll_frame(context),
            Poll::Ready(None)
        ));
    }
}
