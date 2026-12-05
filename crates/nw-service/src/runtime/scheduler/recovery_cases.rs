//! Verify a retained cold publication can settle without releasing quarantine.
use super::*;
use nw_platform::claims::{Destination, DestinationClaims};

pub(super) async fn exercise_quarantined_cold_retry(publishing: &Job, queued: &Job) {
    let root = tempfile::tempdir().unwrap();
    let service = Service::open_runtime(root.path().to_owned(), None, false, true)
        .await
        .unwrap();
    let key = |job: &Job| format!("job/{}", job.id);
    service.store.put(&key(publishing), publishing).unwrap();
    service.store.put(&key(queued), queued).unwrap();
    let parent = nw_engine::output_parent_stamp(&publishing.plan)
        .unwrap()
        .object_identity()
        .unwrap();
    let destination = Destination::reviewed(Path::new(&publishing.plan.output), &parent).unwrap();
    let claim = DestinationClaims::acquire(vec![destination], CancellationToken::new())
        .await
        .unwrap();
    service.quarantine_execution_async().await;
    service.dispatcher_ready.store(true, Ordering::Release);
    let starting = service.clone();
    let blocked = tokio::task::spawn_blocking(move || starting.resume_dispatcher())
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(blocked.code, "PUBLICATION_BUSY");
    assert!(recovery_retryable(&blocked));
    assert!(
        !service
            .dispatcher_receiver
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .records_recovered
    );
    assert_eq!(
        service.store.inspect_job(&publishing.id).unwrap().state,
        JobState::Publishing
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
    let repaired = service.store.inspect_job(&publishing.id).unwrap();
    assert_eq!(repaired.state, JobState::Interrupted);
    assert_eq!(repaired.error.unwrap().code, "PUBLICATION_UNCONFIRMED");
    assert_eq!(
        service.store.inspect_job(&queued.id).unwrap().state,
        JobState::Queued
    );
    assert!(
        service
            .dispatcher_receiver
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .records_recovered
    );
    assert!(service.execution_quarantined.load(Ordering::Acquire));
    assert!(service.heavy.is_closed());
    assert_eq!(service.pending.load(Ordering::Acquire), 1);
    assert!(service.cancellations.lock().unwrap().is_empty());

    #[cfg(any(target_os = "linux", windows))]
    reviewed_replacement::exercise(publishing).await;
}

#[cfg(any(target_os = "linux", windows))]
mod reviewed_replacement {
    use super::*;
    use nw_domain::{
        plans::{CollisionPolicy, ReviewedReplacement},
        records::{NativeObjectIdentity, StagingIntent},
    };
    use nw_platform::publication::{
        REVIEWED_PREDECESSOR_NAME, RetainedStaging, inspect_replacement_target,
    };
    use std::{ffi::OsStr, fs, io::Write};

    const ORIGINAL: &[u8] = b"retained reviewed original";
    const REPLACEMENT: &[u8] = b"verified new output";

    struct Case {
        publication: Publication,
        output: PathBuf,
        predecessor: PathBuf,
        proof: PathBuf,
        original_object: NativeObjectIdentity,
    }

    impl Case {
        fn job(&self, service: &Service) -> Job {
            service.store.inspect_job(&self.publication.job_id).unwrap()
        }

        fn check_journal(&self, service: &Service, published: bool) {
            let mut expected = self.publication.clone();
            expected.published = published;
            let journal: Publication = service
                .store
                .get(&format!("publication/{}", expected.job_id))
                .unwrap()
                .unwrap();
            assert_eq!(value(&journal).unwrap(), value(&expected).unwrap());
            assert_eq!(fs::read(&self.proof).unwrap(), REPLACEMENT);
        }

        fn check_original(&self, path: &Path) {
            assert_eq!(fs::read(path).unwrap(), ORIGINAL);
            assert_eq!(files::source_object(path).unwrap(), self.original_object);
        }
    }

    fn seed(service: &Service, template: &Job, root: &Path, completed: bool) -> Case {
        let cancel = CancellationToken::new();
        let owner = service.owner();
        let id = Uuid::new_v4().to_string();
        let output = root.join(format!("output-{id}.mkv"));
        fs::write(&output, ORIGINAL).unwrap();
        let parent = files::DirectoryStamp::capture_resolved(root).unwrap();
        let (original, original_object) = inspect_replacement_target(&parent, &output, &cancel)
            .unwrap()
            .unwrap();
        let parent_object = parent.object_identity().unwrap();

        let directory =
            nw_platform::security::private_directory(&root.join(format!(".numera-job-{id}")))
                .unwrap();
        let predecessor = directory.join(REVIEWED_PREDECESSOR_NAME);
        let mut staged = tempfile::Builder::new()
            .prefix("payload")
            .rand_bytes(0)
            .suffix(".mkv")
            .tempfile_in(&directory)
            .unwrap();
        staged.write_all(REPLACEMENT).unwrap();
        let retained = RetainedStaging::new(staged).unwrap();
        let proof_name = format!(".numera-proof-{}", Uuid::new_v4());
        let proof = retained.create_proof(OsStr::new(&proof_name)).unwrap();
        let path = files::path_text(&output).unwrap();
        let mut identity = files::identity(&proof, &cancel).unwrap();
        identity.path.clone_from(&path);
        let publication = Publication {
            read_purpose_version: 1,
            job_id: id.clone(),
            output: path.clone(),
            proof: files::path_text(&proof).unwrap(),
            identity,
            verified: "Reviewed replacement recovery fixture".into(),
            published: false,
        };

        let mut job = template.clone();
        job.id.clone_from(&id);
        job.creator.clone_from(&owner.principal);
        job.state = JobState::Verifying;
        job.error = None;
        job.artifact = None;
        job.verification = None;
        job.plan.output.clone_from(&path);
        job.plan.creator.clone_from(&owner.principal);
        job.plan
            .creation_audit
            .as_mut()
            .unwrap()
            .principal
            .clone_from(&owner.principal);
        let rights = job.plan.required_rights.as_mut().unwrap();
        rights.data_root = service.store.root_id().into();
        rights.output_create.path = path;
        rights.output_create.parent_object = Some(parent_object.clone());
        rights.output_create.collision_policy = CollisionPolicy::ReplaceReviewed;
        rights.output_create.reviewed_replacement = Some(ReviewedReplacement {
            identity: original.clone(),
            object: original_object.clone(),
            parent: parent_object,
        });
        job.plan.hash = nw_engine::plan_digest(&job.plan).unwrap();
        job.owned_staging = Some(StagingIntent {
            job_id: id.clone(),
            directory: files::path_text(&directory).unwrap(),
            payload: files::path_text(retained.path()).unwrap(),
        });
        service.store.put(&format!("job/{id}"), &job).unwrap();
        service
            .store
            .put(
                &format!("job-auth/{id}"),
                &ExecutionAuthorization {
                    principal: owner.principal,
                    profile: None,
                    revision: 0,
                },
            )
            .unwrap();
        service.store.publication_fence(&publication).unwrap();

        if completed {
            retained
                .publish_reviewed_replacement(
                    &parent,
                    &output,
                    &original,
                    &original_object,
                    &cancel,
                )
                .unwrap();
        } else {
            // Simulate interruption after custody of the old file, before linking the new one.
            fs::rename(&output, &predecessor).unwrap();
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)
                .unwrap()
                .write_all(REPLACEMENT)
                .unwrap();
        }
        let case = Case {
            publication,
            output,
            predecessor,
            proof,
            original_object,
        };
        assert_eq!(case.job(service).state, JobState::Publishing);
        case.check_original(&case.predecessor);
        case.check_journal(service, false);
        case
    }

    async fn cold_open(data: &Path) -> Arc<Service> {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match Service::open(data.to_owned(), None).await {
                    Ok(service) => return service,
                    Err(error) if error.code == "OWNER_BUSY" => {
                        tokio::time::sleep(RETRY_DELAY).await
                    }
                    Err(error) => panic!("Failed to reopen the retained fixture: {error}"),
                }
            }
        })
        .await
        .expect("The previous fixture owner did not release its root")
    }

    pub(super) async fn exercise(template: &Job) {
        #[cfg(windows)]
        let temporary = tempfile::tempdir_in(PathBuf::from(
            std::env::var_os("USERPROFILE").expect("Hosted Windows user profile"),
        ))
        .unwrap();
        #[cfg(target_os = "linux")]
        let temporary = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temporary.path()).unwrap();
        let data = root.join("data");
        let service = Service::open(data.clone(), None).await.unwrap();
        let blocked = seed(&service, template, &root, false);
        let completed = seed(&service, template, &root, true);
        let blocker = files::source_object(&blocked.output).unwrap();
        assert!(!files::same_object(&blocked.output, &blocked.proof).unwrap());
        assert!(files::same_object(&completed.output, &completed.proof).unwrap());
        drop(service);

        let first = cold_open(&data).await;
        let pending = blocked.job(&first);
        assert_eq!(pending.state, JobState::Publishing);
        assert_eq!(pending.error.unwrap().code, "REPLACEMENT_RECOVERY_REQUIRED");
        assert!(pending.artifact.is_none());
        blocked.check_journal(&first, false);
        blocked.check_original(&blocked.predecessor);
        assert_eq!(files::source_object(&blocked.output).unwrap(), blocker);
        assert_eq!(fs::read(&blocked.output).unwrap(), REPLACEMENT);

        let settled = completed.job(&first);
        assert_eq!(settled.state, JobState::Succeeded);
        assert!(settled.error.is_none());
        assert_eq!(
            settled.artifact.as_ref(),
            Some(&completed.publication.identity)
        );
        completed.check_journal(&first, true);
        completed.check_original(&completed.predecessor);
        assert!(files::same_object(&completed.output, &completed.proof).unwrap());

        let unrelated = first
            .dispatch(
                first.owner(),
                Request::query(
                    "artifacts.manifest",
                    json!({"artifact_id":format!("job-{}", completed.publication.job_id)}),
                ),
            )
            .await;
        assert!(unrelated.ok, "{:?}", unrelated.error);
        let manifest = unrelated.result.unwrap();
        assert_eq!(manifest["sha256"], completed.publication.identity.sha256);
        assert_eq!(manifest["availability"], "retained_published_object");
        drop(first);

        // Remove only the exact blocker created by this fixture.
        assert_eq!(files::source_object(&blocked.output).unwrap(), blocker);
        assert_eq!(fs::read(&blocked.output).unwrap(), REPLACEMENT);
        fs::remove_file(&blocked.output).unwrap();

        let second = cold_open(&data).await;
        let restored = blocked.job(&second);
        assert_eq!(restored.state, JobState::Interrupted);
        assert_eq!(restored.error.unwrap().code, "PUBLICATION_UNCONFIRMED");
        assert!(restored.artifact.is_none());
        blocked.check_original(&blocked.output);
        assert!(!blocked.predecessor.exists());
        blocked.check_journal(&second, false);
        completed.check_original(&completed.predecessor);
        assert_eq!(completed.job(&second).state, JobState::Succeeded);
        completed.check_journal(&second, true);
    }
}
