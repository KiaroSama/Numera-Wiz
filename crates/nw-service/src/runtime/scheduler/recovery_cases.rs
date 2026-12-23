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
    #[cfg(target_os = "linux")]
    inaccessible_legacy_proof::exercise(publishing).await;
}

#[cfg(any(target_os = "linux", windows))]
mod reviewed_replacement {
    use super::*;
    #[cfg(target_os = "linux")]
    mod rollback_fixture;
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
        let id = Uuid::new_v4().to_string();
        let output = root.join(format!("output-{id}.mkv"));
        fs::write(&output, ORIGINAL).unwrap();
        let parent = files::DirectoryStamp::capture_resolved(root).unwrap();
        let (original, original_object) = inspect_replacement_target(&parent, &output, &cancel)
            .unwrap()
            .unwrap();
        let parent_object = parent.object_identity().unwrap();
        let parent_object_copy = parent_object.clone();

        let (directory, retained, proof, publication, job) = seed_common(
            service,
            template,
            root,
            &id,
            &output,
            &format!(".numera-proof-{}", Uuid::new_v4()),
            REPLACEMENT,
            "Reviewed replacement recovery fixture",
            parent_object,
            Some(ReviewedReplacement {
                identity: original.clone(),
                object: original_object.clone(),
                parent: parent_object_copy,
            }),
            &cancel,
        );
        let predecessor = directory.join(REVIEWED_PREDECESSOR_NAME);
        assert_eq!(
            service
                .store
                .publication_fence(&publication)
                .unwrap_err()
                .code,
            "PUBLICATION_UNCONFIRMED"
        );
        assert_eq!(
            service.store.inspect_job(&id).unwrap().state,
            JobState::Verifying
        );
        let _: nw_store::ReviewedReplacementFence = service
            .store
            .reviewed_replacement_fence(
                &publication,
                &job.plan.hash,
                job.plan.reviewed_output_replacement().unwrap(),
            )
            .unwrap();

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
            write_new(&output, REPLACEMENT);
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

    #[allow(clippy::too_many_arguments)]
    pub(super) fn seed_common(
        service: &Service,
        template: &Job,
        root: &Path,
        id: &str,
        output: &Path,
        proof_name: &str,
        bytes: &[u8],
        verified: &str,
        parent_object: NativeObjectIdentity,
        replacement: Option<ReviewedReplacement>,
        cancel: &CancellationToken,
    ) -> (PathBuf, RetainedStaging, PathBuf, Publication, Job) {
        let dir = nw_platform::security::private_directory(&root.join(format!(".numera-job-{id}")))
            .unwrap();
        let mut staged = tempfile::Builder::new()
            .prefix("payload")
            .rand_bytes(0)
            .suffix(".mkv")
            .tempfile_in(&dir)
            .unwrap();
        staged.write_all(bytes).unwrap();
        staged.as_file().sync_all().unwrap();
        let retained = RetainedStaging::new(staged).unwrap();
        let proof = retained.create_proof(OsStr::new(proof_name)).unwrap();
        let output_path = files::path_text(output).unwrap();
        let mut identity = files::identity(&proof, cancel).unwrap();
        identity.path.clone_from(&output_path);
        let publication = Publication {
            read_purpose_version: 1,
            job_id: id.into(),
            output: output_path.clone(),
            proof: files::path_text(&proof).unwrap(),
            identity,
            verified: verified.into(),
            published: false,
        };
        let owner = service.owner();
        let mut job = template.clone();
        job.id = id.into();
        job.creator.clone_from(&owner.principal);
        job.plan.creator.clone_from(&owner.principal);
        job.plan
            .creation_audit
            .as_mut()
            .unwrap()
            .principal
            .clone_from(&owner.principal);
        job.plan.output.clone_from(&output_path);
        let rights = job.plan.required_rights.as_mut().unwrap();
        rights.data_root = service.store.root_id().into();
        rights.output_create.path = output_path;
        rights.output_create.parent_object = Some(parent_object);
        rights.output_create.collision_policy = if replacement.is_some() {
            CollisionPolicy::ReplaceReviewed
        } else {
            CollisionPolicy::NoReplace
        };
        rights.output_create.reviewed_replacement = replacement;
        job.plan.hash = nw_engine::plan_digest(&job.plan).unwrap();
        job.state = JobState::Verifying;
        job.error = None;
        job.artifact = None;
        job.verification = None;
        job.owned_staging = Some(StagingIntent {
            job_id: id.into(),
            directory: files::path_text(&dir).unwrap(),
            payload: files::path_text(retained.path()).unwrap(),
        });
        service.store.put(&format!("job/{id}"), &job).unwrap();
        let auth = ExecutionAuthorization {
            principal: owner.principal,
            profile: None,
            revision: 0,
        };
        service.store.put(&format!("job-auth/{id}"), &auth).unwrap();
        (dir, retained, proof, publication, job)
    }

    pub(super) fn write_new(path: &Path, bytes: &[u8]) {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }

    pub(super) fn fmt_jobs(service: &Service, jobs: &[(&str, &str)]) -> String {
        jobs.iter()
            .map(|(k, id)| {
                let j = service.store.inspect_job(id).unwrap();
                let err = j.error.map(|e| format!("{}:{}", e.code, e.message));
                format!("{k}={:?}/{err:?}", j.state)
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(super) async fn cold_open(
        data: &Path,
        stage: &str,
        recovered: impl Fn(&Service) -> bool,
        describe: impl Fn(&Service) -> String,
    ) -> Arc<Service> {
        let (mut busy, mut opened) = (0u32, None);
        let res = tokio::time::timeout(Duration::from_secs(15), async {
            let service = loop {
                match Service::open(data.to_owned(), None).await {
                    Ok(service) => break service,
                    Err(e) if e.code == "OWNER_BUSY" => {
                        busy += 1;
                        tokio::time::sleep(RETRY_DELAY).await;
                    }
                    Err(e) => panic!("Reopen failed ({stage}): {e}"),
                }
            };
            opened = Some(service.clone());
            while !recovered(&service) {
                tokio::time::sleep(RETRY_DELAY).await;
            }
            service
        })
        .await;
        res.unwrap_or_else(|_| {
            let s = opened
                .as_deref()
                .map_or_else(|| "Service::open did not succeed".into(), describe);
            panic!("Cold-open timed out ({stage}; owner_busy_attempts={busy}): {s}")
        })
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
        service.dispatch_faults.fetch_or(
            crate::runtime::job_records::FAIL_REVIEWED_REPLACEMENT_VERIFICATION,
            Ordering::AcqRel,
        );
        let failed = service.reconcile(&completed.job(&service)).unwrap_err();
        assert_eq!(failed.code, "STORAGE_ERROR");
        assert_eq!(failed.message, "Injected dispatcher storage failure");
        let pending = completed.job(&service);
        assert_eq!(pending.state, JobState::Publishing);
        assert!(pending.artifact.is_none() && pending.error.is_none());
        assert_eq!(service.dispatch_faults.load(Ordering::Acquire), 0);
        #[cfg(target_os = "linux")]
        let rollbacks = [false, true].map(|restored| {
            rollback_fixture::seed_recorded_rollback(&service, template, &root, restored)
        });
        #[cfg(target_os = "linux")]
        let unproven = {
            let unproven = seed(&service, template, &root, false);
            assert!(!files::same_object(&unproven.output, &unproven.proof).unwrap());
            fs::remove_file(&unproven.output).unwrap();
            fs::rename(&unproven.predecessor, &unproven.output).unwrap();
            fs::write(&unproven.output, b"original edited in place").unwrap();
            assert_eq!(
                files::source_object(&unproven.output).unwrap(),
                unproven.original_object
            );
            unproven
        };
        let blocker = files::source_object(&blocked.output).unwrap();
        assert!(!files::same_object(&blocked.output, &blocked.proof).unwrap());
        assert!(files::same_object(&completed.output, &completed.proof).unwrap());
        let parent = files::DirectoryStamp::capture_resolved(&root).unwrap();
        let destination =
            Destination::reviewed(&completed.output, &parent.object_identity().unwrap()).unwrap();
        let completed_claim =
            DestinationClaims::acquire(vec![destination], CancellationToken::new())
                .await
                .unwrap();
        service.pending.fetch_add(1, Ordering::AcqRel);
        let completed_id = &completed.publication.job_id;
        assert!(
            !service
                .finish_joined_legacy(
                    completed_id.clone(),
                    false,
                    Err(DomainError::new(
                        "STORAGE_ERROR",
                        "Fixture completion write failed"
                    )),
                    false,
                    Pending(service.pending.clone()),
                    None,
                )
                .await
        );
        assert!(service.has_joined_media_settlement(completed_id).unwrap());
        drop(service);
        tokio::task::yield_now().await;

        let expecting_recovery = |job: Job| {
            job.state == JobState::Publishing
                && job
                    .error
                    .is_some_and(|error| error.code == "REPLACEMENT_RECOVERY_REQUIRED")
        };
        let jobs = [
            ("blocked", blocked.publication.job_id.as_str()),
            ("completed", completed_id.as_str()),
            #[cfg(target_os = "linux")]
            ("unproven", unproven.publication.job_id.as_str()),
            #[cfg(target_os = "linux")]
            ("rb0", rollbacks[0].publication.job_id.as_str()),
            #[cfg(target_os = "linux")]
            ("rb1", rollbacks[1].publication.job_id.as_str()),
        ];
        let first = cold_open(
            &data,
            "reviewed_replacement.first",
            |service| {
                #[cfg(target_os = "linux")]
                if !expecting_recovery(unproven.job(service))
                    || !rollbacks.iter().all(|rb| {
                        let r = rb.job(service);
                        r.state == JobState::Interrupted
                            && r.error
                                .is_some_and(|e| e.code == "REVIEWED_REPLACEMENT_ROLLED_BACK")
                    })
                {
                    return false;
                }
                expecting_recovery(blocked.job(service))
                    && expecting_recovery(completed.job(service))
                    && service.has_joined_media_settlement(completed_id).unwrap()
            },
            |s| {
                let settled = s.has_joined_media_settlement(completed_id).unwrap_or(false);
                format!("{} completed_settled={settled}", fmt_jobs(s, &jobs))
            },
        )
        .await;
        let check_pending = |case: &Case| {
            let job = case.job(&first);
            assert_eq!(job.state, JobState::Publishing);
            assert_eq!(job.error.unwrap().code, "REPLACEMENT_RECOVERY_REQUIRED");
            assert!(job.artifact.is_none());
            case.check_journal(&first, false);
        };
        check_pending(&blocked);
        blocked.check_original(&blocked.predecessor);
        assert_eq!(files::source_object(&blocked.output).unwrap(), blocker);
        assert_eq!(fs::read(&blocked.output).unwrap(), REPLACEMENT);
        check_pending(&completed);
        completed.check_original(&completed.predecessor);
        assert!(files::same_object(&completed.output, &completed.proof).unwrap());
        #[cfg(target_os = "linux")]
        {
            for rolled_back in &rollbacks {
                let recovered = rolled_back.job(&first);
                assert!(recovered.artifact.is_none() && recovered.verification.is_none());
                assert_eq!(
                    files::source_object(&rolled_back.output).unwrap(),
                    rolled_back.original_object
                );
                assert_eq!(
                    fs::read(&rolled_back.output).unwrap(),
                    b"retained original edited before rollback"
                );
                assert!(!rolled_back.predecessor.exists());
                rolled_back.check_journal(&first, false);
            }
            check_pending(&unproven);
            assert!(!unproven.predecessor.exists());
            assert_eq!(
                fs::read(&unproven.output).unwrap(),
                b"original edited in place"
            );
        }
        drop(first);
        tokio::task::yield_now().await;
        drop(completed_claim);

        // Remove only the exact blocker created by this fixture.
        assert_eq!(files::source_object(&blocked.output).unwrap(), blocker);
        assert_eq!(fs::read(&blocked.output).unwrap(), REPLACEMENT);
        fs::remove_file(&blocked.output).unwrap();

        let second = cold_open(
            &data,
            "reviewed_replacement.second",
            |service| {
                let restored = blocked.job(service);
                restored.state == JobState::Interrupted
                    && restored
                        .error
                        .is_some_and(|e| e.code == "PUBLICATION_UNCONFIRMED")
                    && completed.job(service).state == JobState::Succeeded
            },
            |s| fmt_jobs(s, &jobs),
        )
        .await;
        let restored = blocked.job(&second);
        assert_eq!(restored.state, JobState::Interrupted);
        assert_eq!(restored.error.unwrap().code, "PUBLICATION_UNCONFIRMED");
        assert!(restored.artifact.is_none());
        blocked.check_original(&blocked.output);
        assert!(!blocked.predecessor.exists());
        blocked.check_journal(&second, false);

        let settled = completed.job(&second);
        assert_eq!(settled.state, JobState::Succeeded);
        assert!(settled.error.is_none());
        assert_eq!(
            settled.artifact.as_ref(),
            Some(&completed.publication.identity)
        );
        completed.check_journal(&second, true);
        completed.check_original(&completed.predecessor);
        assert!(files::same_object(&completed.output, &completed.proof).unwrap());

        let unrelated = second
            .dispatch(
                second.owner(),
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
    }
}

#[cfg(target_os = "linux")]
mod inaccessible_legacy_proof {
    use super::{
        reviewed_replacement::{cold_open, fmt_jobs, seed_common, write_new},
        *,
    };
    use std::{fs, os::unix::fs::symlink};

    struct PublishedCase {
        publication: Publication,
        output: PathBuf,
        staging: PathBuf,
        proof: PathBuf,
    }

    impl PublishedCase {
        fn job(&self, service: &Service) -> Job {
            service.store.inspect_job(&self.publication.job_id).unwrap()
        }

        fn journal(&self, service: &Service) -> Publication {
            service
                .store
                .get(&format!("publication/{}", self.publication.job_id))
                .unwrap()
                .unwrap()
        }

        fn assert_succeeded(&self, service: &Service) {
            let job = self.job(service);
            assert_eq!(job.state, JobState::Succeeded);
            assert_eq!(job.artifact.as_ref(), Some(&self.publication.identity));
            assert_eq!(
                job.verification.as_deref(),
                Some(self.publication.verified.as_str())
            );
            let mut expected = self.publication.clone();
            expected.published = true;
            assert_eq!(
                value(&self.journal(service)).unwrap(),
                value(&expected).unwrap()
            );
            assert!(files::same_object(&self.output, &self.proof).unwrap());
        }
    }

    fn seed(
        service: &Service,
        template: &Job,
        root: &Path,
        id: &str,
        bytes: &[u8],
    ) -> PublishedCase {
        let output = root.join(format!("output-{id}.mkv"));
        let parent = files::DirectoryStamp::capture_resolved(root).unwrap();
        let (staging, retained, proof, publication, _) = seed_common(
            service,
            template,
            root,
            id,
            &output,
            &format!(".numera-proof-{id}"),
            bytes,
            "Observed no-replace filesystem proof",
            parent.object_identity().unwrap(),
            None,
            &CancellationToken::new(),
        );
        service.store.publication_fence(&publication).unwrap();
        retained.publish_no_replace(&parent, &output).unwrap();
        assert!(files::same_object(&output, &proof).unwrap());
        PublishedCase {
            publication,
            output,
            staging,
            proof,
        }
    }

    pub(super) async fn exercise(template: &Job) {
        let temporary = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temporary.path()).unwrap();
        let data = root.join("data");
        let first_id = "10000000-0000-4000-8000-000000000001";
        let second_id = "10000000-0000-4000-8000-000000000002";
        let first_bytes = b"Published output with an inaccessible private proof";
        let second_bytes = b"Later published output with its exact private proof";
        let service = Service::open(data.clone(), None).await.unwrap();
        let isolated = seed(&service, template, &root, first_id, first_bytes);
        let later = seed(&service, template, &root, second_id, second_bytes);
        let retained_job = value(&isolated.job(&service)).unwrap();
        let retained_journal = value(&isolated.journal(&service)).unwrap();
        drop(service);
        tokio::task::yield_now().await;

        let held = root.join("held-private-proof");
        fs::rename(&isolated.staging, &held).unwrap();
        // A loop in the original directory pathname produces a real lookup error regardless of UID.
        symlink(&isolated.staging, &isolated.staging).unwrap();
        assert!(isolated.proof.try_exists().is_err());
        let held_proof = held.join(isolated.proof.file_name().unwrap());
        assert!(files::same_object(&isolated.output, &held_proof).unwrap());

        let jobs = [("isolated", first_id), ("later", second_id)];
        let first = cold_open(
            &data,
            "inaccessible_legacy_proof.first",
            |service| {
                isolated.job(service).state == JobState::Publishing
                    && service.has_joined_media_settlement(first_id).unwrap()
                    && later.job(service).state == JobState::Succeeded
            },
            |s| fmt_jobs(s, &jobs),
        )
        .await;
        let pending = isolated.job(&first);
        assert_eq!(pending.state, JobState::Publishing);
        assert_eq!(value(&pending).unwrap(), retained_job);
        assert_eq!(value(&isolated.journal(&first)).unwrap(), retained_journal);
        assert_eq!(fs::read(&isolated.output).unwrap(), first_bytes);
        assert_eq!(fs::read(&later.output).unwrap(), second_bytes);
        later.assert_succeeded(&first);
        assert!(!first.execution_quarantined.load(Ordering::Acquire));

        fs::remove_file(&isolated.staging).unwrap();
        fs::rename(&held, &isolated.staging).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while isolated.job(&first).state != JobState::Succeeded {
                tokio::time::sleep(RETRY_DELAY).await;
            }
        })
        .await
        .expect("The same owner did not retry its retained ordinary publication");
        isolated.assert_succeeded(&first);
        drop(first);
        tokio::task::yield_now().await;
        let second = cold_open(
            &data,
            "inaccessible_legacy_proof.second",
            |service| {
                isolated.job(service).state == JobState::Succeeded
                    && later.job(service).state == JobState::Succeeded
            },
            |s| fmt_jobs(s, &jobs),
        )
        .await;
        isolated.assert_succeeded(&second);
        later.assert_succeeded(&second);
        exercise_rebound_names(&second, template, &root);
        exercise_missing_required_file_times(&second, template, &root);
    }

    fn exercise_missing_required_file_times(service: &Service, template: &Job, root: &Path) {
        use nw_domain::file_times::{FileTimePlan, FileTimesSnapshot};

        let mut required = template.clone();
        required.plan.file_times = Some(FileTimePlan::RequireReviewed {
            times: FileTimesSnapshot {
                accessed_ns: "86400000000000".into(),
                modified_ns: "172800000000000".into(),
            },
        });
        required.file_times = None;
        let bytes = b"Exact linked output with an unrecorded timestamp observation";
        let case = seed(
            service,
            &required,
            root,
            "10000000-0000-4000-8000-000000000006",
            bytes,
        );
        let publishing = case.job(service);
        assert_eq!(publishing.state, JobState::Publishing);
        assert!(publishing.file_times.is_none());
        service.reconcile(&publishing).unwrap();
        let interrupted = case.job(service);
        assert_eq!(interrupted.state, JobState::Interrupted);
        assert_eq!(interrupted.error.unwrap().code, "FILE_TIMES_UNCONFIRMED");
        assert!(interrupted.file_times.is_none());
        assert!(interrupted.artifact.is_none());
        assert!(!case.journal(service).published);
        assert!(files::same_object(&case.output, &case.proof).unwrap());
        assert_eq!(fs::read(case.output).unwrap(), bytes);
    }

    fn exercise_rebound_names(service: &Service, template: &Job, root: &Path) {
        let bytes = b"byte-identical replacements are not exact publication evidence";
        for (id, replace_proof) in [
            ("10000000-0000-4000-8000-000000000003", false),
            ("10000000-0000-4000-8000-000000000004", true),
        ] {
            let case = seed(service, template, root, id, bytes);
            let job = case.job(service);
            let previous_job = value(&job).unwrap();
            let previous_journal = value(&case.journal(service)).unwrap();
            let name = if replace_proof {
                &case.proof
            } else {
                &case.output
            };
            let held = name.with_extension("held-original");
            let original = files::source_object(name).unwrap();
            let substitute = move |name: &Path, held: &Path| {
                fs::rename(name, held).unwrap();
                write_new(name, bytes);
            };
            let replace = name.to_path_buf();
            let displaced = held.clone();
            *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
                substitute(&replace, &displaced);
            }));
            let result = service.reconcile(&job);
            *service.preflight_hook.lock().unwrap() = None;
            let error = result.unwrap_err();
            assert!(matches!(
                error.code.as_str(),
                "SOURCE_CHANGED" | "TARGET_CHANGED"
            ));

            assert_ne!(files::source_object(name).unwrap(), original);
            assert_eq!(fs::read(name).unwrap(), bytes);
            assert_eq!(value(&case.job(service)).unwrap(), previous_job);
            assert_eq!(value(&case.journal(service)).unwrap(), previous_journal);
            assert_eq!(files::source_object(&held).unwrap(), original);
            fs::remove_file(name).unwrap();
            fs::rename(held, name).unwrap();
            service.reconcile(&case.job(service)).unwrap();
            case.assert_succeeded(service);
        }

        let unrelated = seed(
            service,
            template,
            root,
            "10000000-0000-4000-8000-000000000005",
            bytes,
        );
        let other = root.join("already-unrelated.mkv");
        fs::write(&other, bytes).unwrap();
        fs::rename(&unrelated.output, root.join("exact-previous-link.mkv")).unwrap();
        fs::rename(other, &unrelated.output).unwrap();
        let foreign = files::source_object(&unrelated.output).unwrap();
        assert!(!files::same_object(&unrelated.output, &unrelated.proof).unwrap());
        service.reconcile(&unrelated.job(service)).unwrap();
        let job = unrelated.job(service);
        assert_eq!(job.state, JobState::Interrupted);
        assert_eq!(job.error.unwrap().code, "PUBLICATION_UNCONFIRMED");
        assert!(job.artifact.is_none());
        assert!(!unrelated.journal(service).published);
        assert_eq!(files::source_object(&unrelated.output).unwrap(), foreign);
        assert_eq!(fs::read(unrelated.output).unwrap(), bytes);
    }
}
