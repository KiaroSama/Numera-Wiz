//! Credential admission controls for a buffered HTTP artifact frame.
use super::*;

pub(super) async fn verify_final_frame(first: &Arc<Service>, context: &Context, token: &str) {
    let origin = Some("http://127.0.0.1:1578");
    let frame = b"final artifact block";
    let authorized = first
        .authenticate_artifact_frame(token, origin, context)
        .unwrap();
    {
        let _credential_change = first.credentials.lock().unwrap();
        assert_eq!(
            first
                .try_handoff_artifact_frame(&authorized, frame, |_| true)
                .unwrap(),
            Err(frame)
        );
    }
    assert_eq!(
        first
            .try_handoff_artifact_frame(&authorized, frame, |data| data.len())
            .unwrap(),
        Ok(frame.len())
    );
    let owner = first.owner();
    let scope = first
        .store
        .issue_scope(&owner.principal, nw_platform::epoch_seconds())
        .unwrap();
    let revoke_token = first
        .credential_for_origin("agent", origin.map(str::to_owned))
        .unwrap();
    let pending = first
        .authenticate_artifact_frame(&revoke_token, origin, context)
        .unwrap();
    assert!(
        mutate(
            first,
            &owner,
            &scope,
            "access.tokens.revoke",
            json!({"token_id":hex::encode(Sha256::digest(revoke_token.as_bytes()))}),
        )
        .await
        .ok
    );
    assert_eq!(
        first
            .try_handoff_artifact_frame(&pending, frame, |_| true)
            .unwrap(),
        Err(frame)
    );
    assert!(
        first
            .authenticate_artifact_frame(&revoke_token, origin, context)
            .is_err()
    );
    assert!(
        first
            .authenticate_artifact_frame(token, origin, context)
            .is_ok()
    );

    let changed_origin = "http://127.0.0.1:5578";
    let old_audience = first
        .credential_for_origin("agent", Some(changed_origin.to_owned()))
        .unwrap();
    let buffered = first
        .authenticate_artifact_frame(&old_audience, Some(changed_origin), context)
        .unwrap();
    let change = first.clone();
    let (locked, ready) = tokio::sync::oneshot::channel();
    let (release, released) = std::sync::mpsc::channel();
    let holder = tokio::task::spawn_blocking(move || {
        let _credential_change = change.credentials.lock().unwrap();
        locked.send(()).unwrap();
        released.recv().unwrap();
    });
    let bound = std::time::Duration::from_secs(2);
    tokio::time::timeout(bound, ready).await.unwrap().unwrap();
    let change = first.clone();
    let overdue = tokio::time::timeout(
        bound,
        tokio::task::spawn_blocking(move || {
            change.advance_origin_before(
                changed_origin,
                &CancellationToken::new(),
                std::time::Instant::now() + std::time::Duration::from_millis(30),
            )
        }),
    )
    .await;
    release.send(()).unwrap();
    holder.await.unwrap();
    assert_eq!(
        overdue.unwrap().unwrap().unwrap_err().code,
        "REQUEST_TIMEOUT"
    );
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(
        first
            .advance_origin_before(
                changed_origin,
                &cancelled,
                std::time::Instant::now() + bound
            )
            .unwrap_err()
            .code,
        "CANCELLED"
    );
    assert!(
        first
            .authenticate_artifact_frame(&old_audience, Some(changed_origin), context)
            .is_ok()
    );
    let change = first.clone();
    tokio::task::spawn_blocking(move || {
        change.advance_origin_before(
            changed_origin,
            &CancellationToken::new(),
            std::time::Instant::now() + bound,
        )
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        first
            .try_handoff_artifact_frame(&buffered, frame, |_| panic!("Retired audience emitted"))
            .unwrap(),
        Err::<(), _>(frame)
    );
    assert_eq!(
        first
            .authenticate_artifact_frame(&old_audience, Some(changed_origin), context)
            .err()
            .unwrap()
            .code,
        "AUTHENTICATION_REQUIRED"
    );
    let current = first
        .authenticate_artifact_frame(token, origin, context)
        .unwrap();
    assert_eq!(
        first
            .try_handoff_artifact_frame(&current, frame, |data| data.len())
            .unwrap(),
        Ok(frame.len())
    );

    let expiry = first.clock.now().unwrap() + 2;
    let mut expiring = Vec::new();
    for idle in [false, true] {
        let token = first
            .credential_for_origin("agent", origin.map(str::to_owned))
            .unwrap();
        let key = format!(
            "credential/{}",
            hex::encode(Sha256::digest(token.as_bytes()))
        );
        let mut row = first.store.get::<Credential>(&key).unwrap().unwrap();
        if idle {
            row.last_active = expiry - 7_200;
        } else {
            row.expires = expiry;
        }
        first.store.put(&key, &row).unwrap();
        let grant = first
            .authenticate_artifact_frame(&token, origin, context)
            .unwrap();
        expiring.push((token, grant));
    }
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while first.clock.now().unwrap() < expiry {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    for (token, grant) in expiring {
        assert_eq!(
            first
                .try_handoff_artifact_frame(&grant, frame, |_| panic!("Expired credential emitted"))
                .unwrap(),
            Err::<(), _>(frame)
        );
        assert!(
            first
                .authenticate_artifact_frame(&token, origin, context)
                .is_err()
        );
    }
}
