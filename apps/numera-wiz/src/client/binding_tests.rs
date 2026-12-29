//! Native owner binding, private startup frames, and credential lifecycle checks.
use super::{
    owner_connection::{OWNER_ATTACH_TIMEOUT, launch_owner_before, owner_launch_deadline},
    *,
};
use std::time::Instant;
pub(super) fn reconnect_keeps_root_and_principal_anchors_after_cache_eviction() {
    let mut binding = SessionBinding::default();
    binding.bind_root("root-original").unwrap();
    binding.bind_principal("principal-original").unwrap();
    binding.bind_root("root-original").unwrap();
    binding.bind_principal("principal-original").unwrap();
    assert!(binding.bind_root("root-replacement").is_err());
    assert!(binding.bind_principal("principal-replacement").is_err());
    assert_eq!(binding.root_id.as_deref(), Some("root-original"));
    assert_eq!(binding.principal.as_deref(), Some("principal-original"));
    credential_lifecycle_bookkeeping();
    super::preview_delivery::tests::verify_preview_contracts();
    #[cfg(feature = "desktop")]
    super::native_audio::exercise_device_clock();

    // The private startup channel accepts only finite canonical frames, even
    // when an error's code, context or message contains arbitrary content.
    let known_codes = [
        ("OWNER_BUSY", OwnerStartupCode::OwnerBusy),
        ("LOG_FILE_UNOWNED", OwnerStartupCode::LogFileUnowned),
        (
            "OWNER_IDENTITY_CONFLICT",
            OwnerStartupCode::OwnerIdentityConflict,
        ),
        ("FILESYSTEM_ERROR", OwnerStartupCode::FilesystemError),
        ("COMPONENT_CHANGED", OwnerStartupCode::ComponentChanged),
        ("LOG_STORAGE_ERROR", OwnerStartupCode::LogStorageError),
        ("INSECURE_DATA_ROOT", OwnerStartupCode::InsecureDataRoot),
        (
            "RESTORATION_UNAVAILABLE",
            OwnerStartupCode::RestorationUnavailable,
        ),
    ];
    for (code, expected) in known_codes {
        let error = anyhow::Error::from(nw_domain::DomainError::new(
            code,
            "private error message must never enter the frame",
        ))
        .context("private error context must never enter the frame");
        assert_eq!(OwnerStartupCode::from_error(&error), expected);
        assert_eq!(expected.as_str(), code);
    }
    for code in ["UNLISTED_PRIVATE_CODE", "ADAPTER_ERROR", "OTHER_DOMAIN", ""] {
        let error = anyhow::Error::from(nw_domain::DomainError::new(code, "private message"));
        assert_eq!(
            OwnerStartupCode::from_error(&error),
            OwnerStartupCode::OtherDomain
        );
    }
    assert_eq!(
        OwnerStartupCode::from_error(&anyhow::anyhow!("private adapter message")),
        OwnerStartupCode::AdapterError
    );
    for stage in [
        OwnerStartupStage::OwnerLogActivation,
        OwnerStartupStage::PostLogActivation,
    ] {
        for code in [
            OwnerStartupCode::OwnerBusy,
            OwnerStartupCode::LogFileUnowned,
            OwnerStartupCode::OwnerIdentityConflict,
            OwnerStartupCode::FilesystemError,
            OwnerStartupCode::ComponentChanged,
            OwnerStartupCode::LogStorageError,
            OwnerStartupCode::InsecureDataRoot,
            OwnerStartupCode::RestorationUnavailable,
            OwnerStartupCode::OtherDomain,
            OwnerStartupCode::AdapterError,
        ] {
            let record = OwnerStartupDiagnostic {
                schema_version: 1,
                stage,
                code,
            };
            let bytes = record.frame().unwrap();
            assert_eq!(
                bytes,
                format!(
                    "{{\"schema_version\":1,\"stage\":\"{}\",\"code\":\"{}\"}}\n",
                    stage.as_str(),
                    code.as_str()
                )
                .into_bytes()
            );
            assert!(bytes.len() <= OWNER_STARTUP_FRAME_LIMIT);
            assert_eq!(
                OwnerStartupObservation::from_frame(&bytes).record(),
                Some(&record)
            );
        }
    }
    let canonical =
        b"{\"schema_version\":1,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\"}\n";
    for invalid in [
        "{\"schema_version\":0,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":2,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":256,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":1,\"stage\":\"unknown\",\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":1,\"stage\":\"owner_log_activation\",\"code\":\"UNLISTED_PRIVATE_CODE\"}\n",
        "{\"schema_version\":1,\"schema_version\":1,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":1,\"stage\":\"owner_log_activation\",\"stage\":\"post_log_activation\",\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":1,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\",\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":1,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\",\"message\":\"private\"}\n",
        "{\"schema_version\":1,\"stage\":\"owner_log_activation\"}\n",
        "{\"schema_version\":1,\"stage\":null,\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":1,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\"}\n{}\n",
        "{\"code\":\"OWNER_BUSY\",\"stage\":\"owner_log_activation\",\"schema_version\":1}\n",
        "{ \"schema_version\":1,\"stage\":\"owner_log_activation\",\"code\":\"OWNER_BUSY\"}\n",
        "{\"schema_version\":1,\"stage\":\"owner_log_activation\",\"code\":\"OWNER\\u005fBUSY\"}\n",
        "[]\n",
        "not JSON\n",
    ] {
        assert!(matches!(
            OwnerStartupObservation::from_frame(invalid.as_bytes()),
            OwnerStartupObservation::Malformed
        ));
    }
    assert!(matches!(
        OwnerStartupObservation::from_frame(&[0xff, b'\n']),
        OwnerStartupObservation::Malformed
    ));
    assert!(matches!(
        OwnerStartupObservation::from_frame(&canonical[..canonical.len() - 1]),
        OwnerStartupObservation::Malformed
    ));
    for suffix in [b"\n".as_slice(), b" ".as_slice(), b"{}\n".as_slice()] {
        let mut noncanonical = canonical.to_vec();
        noncanonical.extend_from_slice(suffix);
        assert!(matches!(
            OwnerStartupObservation::from_frame(&noncanonical),
            OwnerStartupObservation::Malformed
        ));
    }
    let mut at_limit = canonical.to_vec();
    at_limit.resize(OWNER_STARTUP_FRAME_LIMIT, b' ');
    assert!(matches!(
        OwnerStartupObservation::from_frame(&at_limit),
        OwnerStartupObservation::Malformed
    ));
    at_limit.push(b' ');
    assert_eq!(at_limit.len(), 513);
    assert!(matches!(
        OwnerStartupObservation::from_frame(&at_limit),
        OwnerStartupObservation::Overflow
    ));
    assert!(matches!(
        OwnerStartupObservation::from_frame(&[]),
        OwnerStartupObservation::Missing
    ));

    // MOCK in-process I/O coverage of the production reader; this does not
    // prove actual child reaping or platform standard-handle inheritance.
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let expected = OwnerStartupDiagnostic {
                    schema_version: 1,
                    stage: OwnerStartupStage::OwnerLogActivation,
                    code: OwnerStartupCode::OwnerBusy,
                };
                let ordinary_deadline = || Instant::now() + OWNER_ATTACH_TIMEOUT;
                let closed_valid = mock_owner_startup_io(canonical, true, ordinary_deadline()).await;
                assert_eq!(closed_valid.record(), Some(&expected));

                let (send_failure, startup_failure) = tokio::sync::watch::channel(None);
                assert!(startup_failure.borrow().is_none());
                for (code, message) in [
                    (
                        OwnerStartupCode::FilesystemError,
                        Some("A filesystem operation failed while starting the selected data root. Check free space and write access."),
                    ),
                    (
                        OwnerStartupCode::ComponentChanged,
                        Some("The installed portable media does not match this executable."),
                    ),
                    (
                        OwnerStartupCode::RestorationUnavailable,
                        Some("The selected data root cannot provide the required durable storage operations. Select a supported local volume with --data-dir."),
                    ),
                    (OwnerStartupCode::OwnerBusy, None),
                    (OwnerStartupCode::OtherDomain, None),
                    (OwnerStartupCode::AdapterError, None),
                ] {
                    let record = OwnerStartupDiagnostic {
                        schema_version: 1,
                        stage: OwnerStartupStage::PostLogActivation,
                        code,
                    };
                    let frame = record.frame().unwrap();
                    let observation =
                        mock_owner_startup_io(&frame, true, ordinary_deadline()).await;
                    send_failure.send(observation.record().map(|record| record.code)).unwrap();
                    let failure = (*startup_failure.borrow()).and_then(OwnerStartupCode::attachment_error);
                    assert_eq!(
                        failure.as_ref().map(|error| (error.code.as_str(), error.message.as_str())),
                        message.map(|text| (code.as_str(), text)),
                    );
                }

                // A valid prefix cannot make a 513-byte stream a record,
                // even when its writer is still open when the limit is hit.
                assert!(matches!(
                    mock_owner_startup_io(&at_limit, false, ordinary_deadline()).await,
                    OwnerStartupObservation::Overflow
                ));
                // The writer remains alive across collection. Only the
                // production 50-ms read deadline can complete this case.
                assert!(matches!(
                    mock_owner_startup_io(canonical, false, ordinary_deadline()).await,
                    OwnerStartupObservation::Missing
                ));
                assert!(matches!(
                    mock_owner_startup_io(&[], true, ordinary_deadline()).await,
                    OwnerStartupObservation::Missing
                ));
                assert!(matches!(
                    mock_owner_startup_io(b"not JSON\n", true, ordinary_deadline()).await,
                    OwnerStartupObservation::Malformed
                ));
                let started = Instant::now()
                    .checked_sub(Duration::from_secs(21))
                    .expect("mock attachment must precede the ordinary deadline");
                let ordinary = started + OWNER_ATTACH_TIMEOUT;
                for (pristine, prior_owner, launch_seconds, expected_seconds) in [
                    (true, false, 0, 35),
                    (false, false, 0, 20),
                    (true, true, 0, 20),
                    (true, false, 20, 20),
                ] {
                    let launch = started + Duration::from_secs(launch_seconds);
                    let deadline = owner_launch_deadline(ordinary, launch, pristine, prior_owner);
                    assert_eq!(deadline, started + Duration::from_secs(expected_seconds));
                }
                assert!(matches!(
                    mock_owner_startup_io(canonical, true, ordinary).await,
                    OwnerStartupObservation::Missing
                ));
                let mut launched = false;
                let expired = launch_owner_before(ordinary, || {
                    launched = true;
                    Ok(())
                })
                .unwrap();
                assert!(expired.is_none());
                assert!(!launched);
                let admitted = launch_owner_before(ordinary_deadline(), || Ok("timely")).unwrap();
                assert_eq!(admitted, Some("timely"));
                let cold = owner_launch_deadline(ordinary, started, true, false);
                let late = mock_owner_startup_io(canonical, true, cold).await;
                assert_eq!(late.record(), Some(&expected));
                super::owner_connection::verify_fresh_attachment_deadline().await;
                assert!(matches!(
                    collect_owner_startup_failure(None, ordinary_deadline()).await,
                    OwnerStartupObservation::Missing
                ));
                let client = NativeClient::from_identity(
                    PathBuf::from("unused-lifecycle-lock-fixture"),
                    None,
                    Some("agent".into()),
                    "fixture-build".into(),
                    ClientLifetime::OneShot,
                )
                .unwrap();
                let held = client.credential.state.lock().await;
                let cleanup = client.finish().await;
                assert_eq!(cleanup.code, "deadline");
                assert_eq!(cleanup.attempted, 0);
                assert_eq!(cleanup.remaining, None);
                assert!(client.credential.ensure_open().is_err());
                drop(held);
                assert_eq!(client.finish().await.attempted, 0);
                assert!(client.attach().await.is_err());
            })
            .await
            .expect("MOCK bounded startup reader exceeded its outer watchdog");

            tokio::time::timeout(Duration::from_secs(10), delayed_scoped_rejections())
                .await
                .expect("Loopback credential rejection fixture exceeded its watchdog");
        });
}

fn credential_lifecycle_bookkeeping() {
    let issuer = CredentialIssuer {
        root_id: "root-original".into(),
        port: 1578,
        epoch: "epoch-original".into(),
    };
    let candidate = |ordinal| ScopedCredential {
        issuer: issuer.clone(),
        profile: "agent".into(),
        principal: "principal-original".into(),
        token: format!("local-bookkeeping-{ordinal}"),
    };
    let mut state = CredentialState::default();
    for ordinal in 0..32 {
        state
            .prepare_issuance(&issuer, "agent", Some("principal-original"))
            .unwrap();
        state.record_issued(candidate(ordinal), ClientLifetime::OneShot);
    }
    assert_eq!(state.owned.len(), 32);
    state.record_issued(candidate(31), ClientLifetime::OneShot);
    assert_eq!(state.owned.len(), 32);
    assert!(
        state
            .prepare_issuance(&issuer, "agent", Some("principal-original"))
            .is_err()
    );
    let current = candidate(31);
    let other_issuer = CredentialIssuer {
        epoch: "different-epoch".into(),
        ..issuer.clone()
    };
    state.evict_rejected(&other_issuer, &current.token);
    state.evict_rejected(&issuer, &candidate(0).token);
    assert!(state.cached.as_ref() == Some(&current));
    state.evict_rejected(&issuer, &current.token);
    assert!(state.cached.is_none());
    assert_eq!(state.owned.len(), 32);
    let mut next = issuer.clone();
    next.epoch = "epoch-next".into();
    next.root_id = "root-replacement".into();
    assert!(
        state
            .prepare_issuance(&next, "agent", Some("principal-original"))
            .is_err()
    );
    assert_eq!(state.owned.len(), 32);
    next.root_id = issuer.root_id.clone();
    assert!(
        state
            .prepare_issuance(&next, "agent", Some("principal-replacement"))
            .is_err()
    );
    assert!(
        state
            .prepare_issuance(&next, "another-profile", Some("principal-original"))
            .is_err()
    );
    assert_eq!(state.owned.len(), 32);
    state
        .prepare_issuance(&next, "agent", Some("principal-original"))
        .unwrap();
    assert_eq!(state.owned.len(), 32);
    let next_candidate = |ordinal| ScopedCredential {
        issuer: next.clone(),
        ..candidate(ordinal)
    };
    for ordinal in 0..3 {
        state.record_issued(next_candidate(ordinal), ClientLifetime::OneShot);
    }
    state.record_issued(next_candidate(0), ClientLifetime::OneShot);
    let drained = state.take_owned_current_first();
    assert_eq!(drained.len(), 3);
    assert!(drained[0] == next_candidate(0));
    assert!(state.owned.is_empty() && state.cached.is_none());
    assert!(state.take_owned_current_first().is_empty());
    state.record_issued(candidate(0), ClientLifetime::LongLived);
    assert!(state.owned.is_empty());
    assert!(state.cached.is_some());
    let session = CredentialSession::new(ClientLifetime::OneShot);
    assert!(session.ensure_open().is_ok());
    assert!(session.close());
    assert!(!session.close());
    assert!(session.ensure_open().is_err());
    let retained = CredentialSession::new(ClientLifetime::LongLived);
    assert!(!retained.close());
    assert!(retained.ensure_open().is_ok());
}

async fn mock_owner_startup_io(
    bytes: &[u8],
    close_writer: bool,
    attachment_deadline: Instant,
) -> OwnerStartupObservation {
    use tokio::io::AsyncWriteExt;

    let (mut writer, reader) = tokio::io::duplex(OWNER_STARTUP_FRAME_LIMIT + 1);
    writer.write_all(bytes).await.unwrap();
    let held_writer = if close_writer {
        drop(writer);
        None
    } else {
        Some(writer)
    };
    let observation = read_owner_startup_failure(Some(reader), attachment_deadline).await;
    // Keep a live writer explicitly owned until after the collector returns.
    drop(held_writer);
    observation
}

async fn delayed_scoped_rejections() {
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode, header::AUTHORIZATION},
        routing::{get, post},
    };
    use serde_json::{Value, json};
    use std::sync::atomic::AtomicUsize;
    use tokio::{net::TcpListener, sync::Notify};

    for final_attempt in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(directory.path()).unwrap();
        let runtime = nw_platform::security::private_directory(&root.join("runtime")).unwrap();
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let record = OwnerRecord {
            canonical_root: nw_platform::files::path_text(&root).unwrap(),
            root_id: "fixture-root".into(),
            epoch: "fixture-epoch".into(),
            build: "fixture-build".into(),
            release_id: None,
            registry: registry_fingerprint(),
            port: listener.local_addr().unwrap().port(),
            bearer: "fixture-bootstrap".into(),
        };
        nw_platform::security::write_private(
            &runtime.join("owner.json"),
            &serde_json::to_vec(&record).unwrap(),
            false,
        )
        .unwrap();
        let identity = json!({
            "root_id": &record.root_id,
            "epoch": &record.epoch,
            "build": &record.build,
            "registry": &record.registry,
        });
        let issued = Arc::new(AtomicUsize::new(0));
        let issue = {
            let issued = issued.clone();
            move |headers: HeaderMap, Json(request): Json<Value>| {
                let issued = issued.clone();
                async move {
                    assert_eq!(headers[AUTHORIZATION], "Bearer fixture-bootstrap");
                    assert_eq!(request["profile"], "agent");
                    let number = issued.fetch_add(1, Ordering::AcqRel) + 1;
                    if number > 1 {
                        assert_eq!(request["expected_principal"], "fixture-agent");
                    }
                    Json(json!({
                        "bearer": format!("fixture-scoped-{number}"),
                        "profile": "agent",
                        "principal": "fixture-agent",
                    }))
                }
            }
        };
        let delayed = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let held_token = if final_attempt {
            "Bearer fixture-scoped-2"
        } else {
            "Bearer fixture-scoped-1"
        };
        let commands = {
            let delayed = delayed.clone();
            let release = release.clone();
            move |headers: HeaderMap, Json(request): Json<Value>| {
                let delayed = delayed.clone();
                let release = release.clone();
                async move {
                    let token = headers[AUTHORIZATION].to_str().unwrap();
                    let case = request["case"].as_str().unwrap();
                    if case == "delayed" && token == held_token {
                        delayed.notify_one();
                        release.notified().await;
                    }
                    if ((case == "delayed" || case == "refresh") && token == held_token)
                        || (case == "delayed"
                            && final_attempt
                            && token == "Bearer fixture-scoped-1")
                    {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({"error": {"code": "AUTHENTICATION_REQUIRED"}})),
                        );
                    }
                    (StatusCode::OK, Json(json!({"used": token})))
                }
            }
        };
        let router = Router::new()
            .route(
                "/health",
                get(move || {
                    let identity = identity.clone();
                    async move { Json(identity) }
                }),
            )
            .route("/internal/credential", post(issue))
            .route("/api/v1/commands", post(commands));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = NativeClient::for_test_owner(record, Some("agent".into()), false).unwrap();
        let route = "api/v1/commands";
        client
            .scoped_post(route, &json!({"case": "prime"}))
            .await
            .unwrap();
        let slow = {
            let client = client.clone();
            tokio::spawn(
                async move { client.scoped_post(route, &json!({"case": "delayed"})).await },
            )
        };
        delayed.notified().await;
        let expected_count = if final_attempt { 3 } else { 2 };
        let expected = format!("Bearer fixture-scoped-{expected_count}");
        let refreshed = client
            .scoped_post(route, &json!({"case": "refresh"}))
            .await
            .unwrap();
        assert_eq!(refreshed["used"], expected);
        assert_eq!(issued.load(Ordering::Acquire), expected_count);
        release.notify_one();
        let result = slow.await.unwrap();
        if final_attempt {
            let error = result.unwrap_err();
            assert_eq!(
                error.downcast_ref::<DomainError>().unwrap().code,
                "AUTHENTICATION_REQUIRED"
            );
        } else {
            assert_eq!(result.unwrap()["used"], expected);
        }
        let next = client
            .scoped_post(route, &json!({"case": "next"}))
            .await
            .unwrap();
        assert_eq!(next["used"], expected);
        assert_eq!(issued.load(Ordering::Acquire), expected_count);
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
    }
}

#[test]
fn shared_build_id_is_deterministic_sha256_hex() {
    let a = super::shared_build_id();
    let b = super::shared_build_id();
    assert_eq!(a, b);
    assert_eq!(a.len(), 64);
    assert!(a.bytes().all(|byte| byte.is_ascii_hexdigit()));
}
