//! Exercise setup custody against the actual private owner route.
use super::*;

pub(super) async fn exercise(owner: &Owner, client: &reqwest::Client, listener_id: uuid::Uuid) {
    let url = format!("http://127.0.0.1:{}/internal/lease", owner.record.port);
    let request = |value: Value| {
        client
            .post(&url)
            .bearer_auth(&owner.record.bearer)
            .json(&value)
    };
    let lease = uuid::Uuid::new_v4().to_string();
    let phase = |listener: uuid::Uuid, phase: LauncherPhase| {
        request(json!({"id":lease,"public":true,"listener_id":listener,"launcher_phase":phase}))
    };
    assert_eq!(
        request(json!({"id":lease,"public":true}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let started = phase(listener_id, LauncherPhase::Starting)
        .send()
        .await
        .unwrap();
    assert_eq!(started.status(), StatusCode::OK);
    assert_eq!(
        started.json::<Value>().await.unwrap()["expires_in_seconds"],
        PUBLIC_LAUNCHER_STARTUP.as_secs()
    );
    let expires = {
        let leases = owner.leases.lock().await;
        let recorded = &leases[&lease];
        assert_eq!(recorded.listener_id, Some(listener_id));
        assert_eq!(recorded.launcher_phase, Some(LauncherPhase::Starting));
        assert!(recorded.expires > Instant::now() + PUBLIC_LEASE_DURATION);
        recorded.expires
    };
    assert_eq!(
        phase(listener_id, LauncherPhase::Starting)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(owner.leases.lock().await[&lease].expires, expires);

    let held_public = owner.public.lock().await;
    let active = held_public.as_ref().unwrap();
    let stop = active.stop.clone();
    *active.last_used.lock().unwrap() = Instant::now() - Duration::from_secs(16);
    let busy = phase(listener_id, LauncherPhase::Ready)
        .send()
        .await
        .unwrap();
    assert_eq!(busy.status(), StatusCode::CONFLICT);
    assert_eq!(
        busy.json::<Value>().await.unwrap()["error"]["code"],
        PUBLIC_LISTENER_BUSY
    );
    assert_eq!(owner.leases.lock().await[&lease].expires, expires);
    drop(held_public);

    {
        let leases = owner.leases.lock().await;
        owner.reap_public(&leases).await.unwrap();
        assert!(!stop.is_cancelled());
    }
    let stale = phase(uuid::Uuid::new_v4(), LauncherPhase::Ready)
        .send()
        .await
        .unwrap();
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert_eq!(
        stale.json::<Value>().await.unwrap()["error"]["code"],
        "PUBLIC_LISTENER_EXPIRED"
    );
    assert_eq!(owner.leases.lock().await[&lease].expires, expires);
    let ready = phase(listener_id, LauncherPhase::Ready)
        .send()
        .await
        .unwrap();
    assert_eq!(ready.status(), StatusCode::OK);
    assert_eq!(
        ready.json::<Value>().await.unwrap()["expires_in_seconds"],
        PUBLIC_LEASE_DURATION.as_secs()
    );
    assert_eq!(
        owner.leases.lock().await[&lease].launcher_phase,
        Some(LauncherPhase::Ready)
    );
    assert!(owner.leases.lock().await[&lease].expires < expires);

    let survivor = uuid::Uuid::new_v4();
    prime(owner, client, survivor, listener_id).await;
    assert_eq!(
        request(json!({"id":lease,"release":true}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let after_release = phase(listener_id, LauncherPhase::Ready)
        .send()
        .await
        .unwrap();
    assert_eq!(after_release.status(), StatusCode::CONFLICT);
    assert!(!owner.leases.lock().await.contains_key(&lease));

    let heartbeat = |id| request(json!({"id":id,"public":true,"listener_id":listener_id}));
    let late = heartbeat(uuid::Uuid::parse_str(&lease).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(late.status(), StatusCode::CONFLICT);
    assert_eq!(
        late.json::<Value>().await.unwrap()["error"]["code"],
        "PUBLIC_LISTENER_EXPIRED"
    );
    assert_eq!(
        heartbeat(survivor).send().await.unwrap().status(),
        StatusCode::OK
    );
    let leases = owner.leases.lock().await;
    assert!(!leases.contains_key(&lease));
    let survivor_id = survivor.to_string();
    assert_eq!(leases[&survivor_id].listener_id, Some(listener_id));
    assert_eq!(
        leases[&survivor_id].launcher_phase,
        Some(LauncherPhase::Ready)
    );
    drop(leases);
    assert_eq!(
        request(json!({"id":survivor,"release":true}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK,
    );
}

pub(super) async fn prime(
    owner: &Owner,
    client: &reqwest::Client,
    id: uuid::Uuid,
    listener: uuid::Uuid,
) {
    let url = format!("http://127.0.0.1:{}/internal/lease", owner.record.port);
    for body in [
        json!({"id":id,"public":true}),
        json!({"id":id,"public":true,"listener_id":listener,"launcher_phase":"starting"}),
        json!({"id":id,"public":true,"listener_id":listener,"launcher_phase":"ready"}),
    ] {
        assert_eq!(
            client
                .post(&url)
                .bearer_auth(&owner.record.bearer)
                .json(&body)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK,
        );
    }
}
