//! Keep fresh native work blocked until the complete cold custody scan.
use super::*;
use nw_platform::claims::{Destination, DestinationClaims};

async fn run_fixture(
    service: &Service,
    executable: &Path,
) -> Result<nw_platform::process::RunOutput> {
    service
        .with_dispatch_launch_admission(nw_platform::process::run(
            executable,
            &["--list".into()],
            Duration::from_secs(10),
            64 * 1024,
            CancellationToken::new(),
        ))
        .await
}

pub(super) async fn exercise(publishing: &Job) {
    let executable = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    for with_uncertainty in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let service = Service::open_runtime(root.path().to_owned(), None, false, true)
            .await
            .unwrap();
        let publishing_key = format!("job/{}", publishing.id);
        service.store.put(&publishing_key, publishing).unwrap();
        if with_uncertainty {
            let mut uncertain = publishing.clone();
            uncertain.id = "zz-retained-process-uncertainty".into();
            uncertain.state = JobState::Failed;
            uncertain.error = Some(DomainError::new(
                "TREE_TERMINATION_UNCERTAIN",
                "Native lifetime remained unresolved before owner restart",
            ));
            assert!(publishing.id < uncertain.id);
            service
                .store
                .put(&format!("job/{}", uncertain.id), &uncertain)
                .unwrap();
        }

        let parent = nw_engine::output_parent_stamp(&publishing.plan)
            .unwrap()
            .object_identity()
            .unwrap();
        let destination =
            Destination::reviewed(Path::new(&publishing.plan.output), &parent).unwrap();
        let claim = DestinationClaims::try_acquire(vec![destination]).unwrap();
        service.dispatcher_ready.store(true, Ordering::Release);
        let starting = service.clone();
        let first = tokio::task::spawn_blocking(move || starting.resume_dispatcher())
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(first.code, "PUBLICATION_BUSY");
        assert!(first.retryable);
        assert!(!service.cold_custody_recovered.load(Ordering::Acquire));
        assert!(!service.execution_quarantined.load(Ordering::Acquire));
        assert!(!service.heavy.is_closed());

        let refresh = service
            .dispatch(
                service.owner(),
                Request::query(
                    "capabilities.refresh",
                    json!({"components":true,"devices":false,"force":true}),
                ),
            )
            .await;
        let pending = nw_platform::process::owner_process_recovery_pending();
        let error = refresh.error.unwrap();
        assert_eq!(error.code, pending.code);
        assert_eq!(error.message, pending.message);
        assert!(error.retryable);
        let refused = run_fixture(&service, &executable).await.unwrap_err();
        assert_eq!(refused.code, pending.code);
        assert_eq!(refused.message, pending.message);
        assert!(
            service
                .dispatch(service.owner(), Request::query("jobs.list", json!({})))
                .await
                .ok
        );

        drop(claim);
        service.request_dispatch_recovery();
        tokio::time::timeout(Duration::from_secs(5), async {
            while service.dispatch_recovery_active() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(service.cold_custody_recovered.load(Ordering::Acquire));
        assert_eq!(
            service.store.inspect_job(&publishing.id).unwrap().state,
            JobState::Interrupted,
        );
        if with_uncertainty {
            assert!(service.execution_quarantined.load(Ordering::Acquire));
            let refused = run_fixture(&service, &executable).await.unwrap_err();
            let quarantined = execution_quarantined_error();
            assert_eq!(refused.code, quarantined.code);
            assert_eq!(refused.message, quarantined.message);
        } else {
            assert!(!service.execution_quarantined.load(Ordering::Acquire));
            let observed = run_fixture(&service, &executable).await.unwrap();
            assert_eq!(observed.exit_code, Some(0));
            assert!(String::from_utf8_lossy(&observed.stdout).contains("test"));
        }
    }
}
