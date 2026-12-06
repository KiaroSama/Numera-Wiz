//! Exercise retained accepted maintenance and deferred component identity.
use super::*;

pub(super) async fn verify_configured_engine_recovery() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("owner");
    let service = Service::open(root.clone(), None).await.unwrap();
    let owner = service.owner();
    let scope = service
        .dispatch(
            owner.clone(),
            Request::query("access.replay_scope.create", json!({})),
        )
        .await;
    let scope = scope.result.unwrap()["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    let review = service
        .dispatch(owner.clone(), Request::query("maintenance.plan", json!({})))
        .await;
    assert!(review.ok, "{:?}", review.error);
    let plan: nw_domain::maintenance::MigrationPlan =
        serde_json::from_value(review.result.unwrap()).unwrap();
    let operation = nw_platform::security::private_directory(
        &service
            .root_lease
            .state()
            .join("generation-workspaces")
            .join(&plan.id),
    )
    .unwrap();
    // The genuine accepted migration retains its receipt when the target name
    // is occupied. The fixture owns the unrelated file that blocks recovery.
    let obstruction = operation.join("target");
    nw_platform::security::write_private(&obstruction, b"occupied test target", false).unwrap();
    let migration_id = plan.id.clone();
    let mut migrate = Request::query("maintenance.migrate", json!({"plan":plan}));
    migrate.replay_scope = Some(scope);
    migrate.idempotency_key = Some("deferred-engine-migration".into());
    let accepted = service.dispatch(owner, migrate.clone()).await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    assert!(service.store.pending_migration().unwrap().is_some());
    drop(service);

    let components =
        nw_platform::security::private_directory(&temporary.path().join("test-components"))
            .unwrap();
    let ffmpeg = components.join("test-encoder");
    let ffprobe = components.join("test-probe");
    // Engine initialization authenticates file identity; this journey launches no media process.
    nw_platform::security::write_private(&ffmpeg, b"test encoder identity", false).unwrap();
    let service = Service::open(root, Some((ffmpeg.clone(), ffprobe.clone())))
        .await
        .unwrap();
    let epoch = service.epoch.clone();
    let owner = service.owner();
    assert!(service.store.pending_migration().unwrap().is_some());
    assert!(service.engine_recovery_pending());
    assert!(service.engine().is_err());
    let discovery = service
        .dispatch(owner.clone(), Request::query("commands.list", json!({})))
        .await;
    assert!(discovery.ok, "{:?}", discovery.error);
    let agent = service.profile_context("browser").unwrap();
    let denied = service
        .dispatch(
            agent,
            Request::query("maintenance.inspect", json!({"id":migration_id})),
        )
        .await;
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");

    std::fs::remove_file(&obstruction).unwrap();
    nw_platform::security::write_private(&ffprobe, b"test probe identity", false).unwrap();
    let recovered = service.dispatch(owner, migrate).await;
    assert!(recovered.ok, "{:?}", recovered.error);
    assert_eq!(recovered.receipt_id, accepted.receipt_id);
    assert_eq!(recovered.result, accepted.result);
    assert!(service.store.pending_migration().unwrap().is_none());
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while service.engine_recovery_pending()
            || !service.cold_custody_recovered.load(Ordering::Acquire)
        {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("The same owner must authenticate configured components before resuming");
    assert_eq!(service.epoch, epoch);
    let engine = service.engine().unwrap();
    let cancel = CancellationToken::new();
    assert_eq!(engine.ffmpeg, files::identity(&ffmpeg, &cancel).unwrap());
    assert_eq!(engine.ffprobe, files::identity(&ffprobe, &cancel).unwrap());
    assert_eq!(
        service
            .check_media_namespace(&components.join("new-output.mkv"), true)
            .unwrap_err()
            .code,
        "PATH_DENIED"
    );
    assert!(service.ordinary_admission().is_ok());
}
