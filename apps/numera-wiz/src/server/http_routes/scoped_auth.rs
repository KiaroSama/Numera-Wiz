//! Bound the scoped HTTP authentication wait and retain its permit while the worker runs.
use super::{Context, OwnedSemaphorePermit, Response, StatusCode, failure};
use std::future::Future;
use tokio_util::task::AbortOnDropHandle;

pub(super) async fn authenticate(
    permit: OwnedSemaphorePermit,
    verify: impl FnOnce() -> nw_domain::Result<Context> + Send + 'static,
    deadline: impl Future<Output = ()>,
) -> Result<(Context, OwnedSemaphorePermit), Box<Response>> {
    // A running blocking worker cannot be aborted. Its closure, not the waiter,
    // owns the permit until verification ends and any result is transferred.
    let worker = AbortOnDropHandle::new(tokio::task::spawn_blocking(move || {
        verify().map(|context| (context, permit))
    }));
    let result = tokio::select! {
        biased;
        _ = deadline => {
            return Err(Box::new(failure(
                StatusCode::REQUEST_TIMEOUT,
                "REQUEST_TIMEOUT",
                "Owner authentication deadline exceeded",
            )));
        }
        joined = worker => joined,
    };
    match result {
        Ok(Ok(admitted)) => Ok(admitted),
        Ok(Err(error)) if error.code == "OWNER_BUSY" => Err(Box::new(failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "OWNER_BUSY",
            "Owner maintenance has paused request admission",
        ))),
        Ok(Err(error))
            if matches!(
                error.code.as_str(),
                "AUTHENTICATION_REQUIRED" | "PERMISSION_DENIED"
            ) =>
        {
            Err(Box::new(failure(
                StatusCode::UNAUTHORIZED,
                "AUTHENTICATION_REQUIRED",
                "A current scoped bearer is required",
            )))
        }
        _ => Err(Box::new(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "AUTHENTICATION_UNAVAILABLE",
            "Owner could not verify the scoped credential",
        ))),
    }
}

#[cfg(test)]
pub(super) async fn verify_permit_survives_unfinished_authentication() {
    use serde_json::{Value, json};
    use std::{sync::Arc, time::Duration};
    use tokio::sync::{Semaphore, oneshot};

    let bound = Duration::from_secs(5);
    let slots = Arc::new(Semaphore::new(1));
    for disconnect in [false, true] {
        let permit = slots.clone().try_acquire_owned().unwrap();
        let (enter, entered) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let (expire, expired) = oneshot::channel();
        let waiter = tokio::spawn(authenticate(
            permit,
            move || {
                let _ = enter.send(());
                let _ = released.blocking_recv();
                Ok(Context {
                    principal: "fixture-owner".into(),
                    profile: None,
                })
            },
            async move {
                let _ = expired.await;
            },
        ));
        tokio::time::timeout(bound, entered).await.unwrap().unwrap();
        assert_eq!(slots.available_permits(), 0);

        if disconnect {
            waiter.abort();
            assert!(
                tokio::time::timeout(bound, waiter)
                    .await
                    .unwrap()
                    .is_err_and(|error| error.is_cancelled())
            );
        } else {
            expire.send(()).unwrap();
            let result = tokio::time::timeout(bound, waiter).await.unwrap().unwrap();
            let timeout = result.err().unwrap();
            assert_eq!(timeout.status(), StatusCode::REQUEST_TIMEOUT);
            let payload = axum::body::to_bytes((*timeout).into_body(), 512)
                .await
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&payload).unwrap(),
                json!({"error":{
                    "code":"REQUEST_TIMEOUT",
                    "message":"Owner authentication deadline exceeded"
                }}),
            );
        }

        assert_eq!(slots.available_permits(), 0);
        release.send(()).unwrap();
        let recovered = tokio::time::timeout(bound, slots.clone().acquire_owned())
            .await
            .unwrap()
            .unwrap();
        drop(recovered);
    }

    let permit = slots.clone().try_acquire_owned().unwrap();
    let (context, handed_off) = authenticate(
        permit,
        || {
            Ok(Context {
                principal: "fixture-owner".into(),
                profile: None,
            })
        },
        tokio::time::sleep(bound),
    )
    .await
    .ok()
    .unwrap();
    assert_eq!(context.principal, "fixture-owner");
    assert_eq!(slots.available_permits(), 0);
    drop(handed_off);
    assert_eq!(slots.available_permits(), 1);
}
