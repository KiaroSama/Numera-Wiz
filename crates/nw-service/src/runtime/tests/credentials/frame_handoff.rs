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
