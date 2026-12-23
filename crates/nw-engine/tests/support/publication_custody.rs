//! Source identity, destination claims, and verified file times.
use super::{fixture, rules};
use nw_domain::{mux::*, records::Plan};
use nw_engine::Engine;
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::{Event, Metadata, Subscriber, instrument::WithSubscriber, span};

struct ClaimContention(Arc<Notify>);
impl Subscriber for ClaimContention {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event()
            && metadata.target() == "nw_platform::claims"
            && metadata.name() == "destination_claim_contended"
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        unreachable!("The claim contention witness accepts events only")
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &Event<'_>) {
        if self.enabled(event.metadata()) {
            self.0.notify_one();
        }
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

pub(super) async fn check_reviewed_sources_and_destinations(
    engine: &Engine,
    media: &fixture::Media,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    plan: Plan,
    clean: CleanIntent,
) {
    let source = media.source.clone();
    let directory = &media.directory;
    let persisted_source = directory.path().join("registered-source.mkv");
    std::fs::copy(&source, &persisted_source).unwrap();
    let registered = engine
        .register(
            persisted_source.clone(),
            "fixture-owner".into(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let persisted_output = directory.path().join("registered-copy.mkv");
    let reviewed = engine
        .clean_plan(
            registered.clone(),
            &persisted_output,
            &rules(),
            "fixture-owner",
        )
        .unwrap();
    let retained = directory.path().join("registered-original.mkv");
    std::fs::rename(&persisted_source, &retained).unwrap();
    std::fs::copy(&retained, &persisted_source).unwrap();
    assert_eq!(
        std::fs::read(&retained).unwrap(),
        std::fs::read(&persisted_source).unwrap()
    );
    assert_eq!(
        engine
            .clean_plan(registered, &persisted_output, &rules(), "fixture-owner")
            .unwrap_err()
            .code,
        "SOURCE_CHANGED"
    );
    let restarted_engine = Engine::new(ffmpeg.clone(), ffprobe.clone()).await.unwrap();
    assert_eq!(
        restarted_engine
            .execute(&reviewed, CancellationToken::new())
            .await
            .unwrap_err()
            .code,
        "SOURCE_CHANGED"
    );
    assert!(!persisted_output.exists());
    let fresh = restarted_engine
        .register(
            persisted_source.clone(),
            "fixture-owner".into(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(fresh.identity, reviewed.source.identity);
    assert_ne!(fresh.source_object, reviewed.source.source_object);
    let fresh_plan = restarted_engine
        .clean_plan(fresh, &persisted_output, &rules(), "fixture-owner")
        .unwrap();
    assert_ne!(fresh_plan.hash, reviewed.hash);
    restarted_engine
        .execute(&fresh_plan, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(&persisted_source).unwrap(),
        std::fs::read(&persisted_output).unwrap()
    );
    let reviewed_parent = directory.path().join("reviewed-exports");
    std::fs::create_dir(&reviewed_parent).unwrap();
    let parent_output = reviewed_parent.join("original-parent-copy.mkv");
    let parent_plan = engine
        .clean_plan(
            plan.source.clone(),
            &parent_output,
            &rules(),
            "fixture-owner",
        )
        .unwrap();
    let retained_parent = directory.path().join("original-reviewed-exports");
    std::fs::rename(&reviewed_parent, &retained_parent).unwrap();
    let missing_parent = engine
        .execute(&parent_plan, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(missing_parent.code, "TARGET_CHANGED");
    std::fs::create_dir(&reviewed_parent).unwrap();
    let changed_parent = engine
        .execute(&parent_plan, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(changed_parent.code, "TARGET_CHANGED");
    assert!(!parent_output.exists());
    assert!(
        std::fs::read_dir(&reviewed_parent)
            .unwrap()
            .next()
            .is_none()
    );
    assert!(
        std::fs::read_dir(&retained_parent)
            .unwrap()
            .next()
            .is_none()
    );
    let fresh_parent_plan = engine
        .clean_plan(
            plan.source.clone(),
            &parent_output,
            &rules(),
            "fixture-owner",
        )
        .unwrap();
    assert_ne!(fresh_parent_plan.hash, parent_plan.hash);
    engine
        .execute(&fresh_parent_plan, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(&source).unwrap(),
        std::fs::read(&parent_output).unwrap()
    );

    let original_output = reviewed_parent.join("standalone-replacement.mkv");
    std::fs::write(&original_output, b"existing reviewed output").unwrap();
    let canonical_parent = std::fs::canonicalize(&reviewed_parent).unwrap();
    let held_parent =
        nw_platform::files::DirectoryStamp::capture_resolved(&canonical_parent).unwrap();
    let canonical_output = canonical_parent.join("standalone-replacement.mkv");
    let cancel = CancellationToken::new();
    let observe_original = || {
        nw_platform::publication::inspect_replacement_target(
            &held_parent,
            &canonical_output,
            &cancel,
        )
        .unwrap()
        .unwrap()
    };
    let (original_identity, original_object) = observe_original();
    let replacement = nw_domain::plans::ReviewedReplacement {
        identity: original_identity.clone(),
        object: original_object.clone(),
        parent: held_parent.object_identity().unwrap(),
    };
    let reviewed_replacement = engine
        .clean_plan_replacing_at(
            plan.source.clone(),
            replacement,
            &rules(),
            Default::default(),
            "fixture-owner",
            nw_platform::epoch_seconds(),
        )
        .unwrap();
    let entries = || {
        std::fs::read_dir(&reviewed_parent)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let existing_entries = entries();
    let rejected = engine
        .execute(&reviewed_replacement, cancel.clone())
        .await
        .unwrap_err();
    assert_eq!(rejected.code, "INVALID_PLAN");
    let observer: nw_engine::Observer = std::sync::Arc::new(|_| Box::pin(async { Ok(()) }));
    let uncommitted = engine
        .execute_observed(
            &reviewed_replacement,
            cancel.clone(),
            "observer-without-fence",
            observer,
        )
        .await
        .unwrap_err();
    assert_eq!(uncommitted.code, "INVALID_PLAN");
    assert_eq!(observe_original(), (original_identity, original_object));
    assert_eq!(entries(), existing_entries);

    let claim_output = reviewed_parent.join("claim-race.mkv");
    let claim_plan = engine
        .clean_plan(
            plan.source.clone(),
            &claim_output,
            &rules(),
            "fixture-owner",
        )
        .unwrap();
    let fence_entered = std::sync::Arc::new(tokio::sync::Notify::new());
    let resume = std::sync::Arc::new(tokio::sync::Notify::new());
    let entered = fence_entered.clone();
    let resume_first = resume.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let entered = entered.clone();
        let resume = resume_first.clone();
        Box::pin(async move {
            if matches!(event, nw_engine::ExecutionEvent::Fence(_)) {
                entered.notify_one();
                resume.notified().await;
            }
            Ok(())
        })
    });
    let first_engine = engine.clone();
    let first_plan = claim_plan.clone();
    let first = tokio::spawn(async move {
        first_engine
            .execute_observed(
                &first_plan,
                CancellationToken::new(),
                "claim-owner-a",
                observer,
            )
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(10), fence_entered.notified())
        .await
        .expect("First publication fence deadline");
    let expected_parent = claim_plan
        .required_rights
        .as_ref()
        .unwrap()
        .output_create
        .parent_object
        .as_ref()
        .unwrap();
    let probe = nw_platform::claims::Destination::reviewed(&claim_output, expected_parent).unwrap();
    match nw_platform::claims::DestinationClaims::try_acquire(vec![probe]) {
        Err(error) => assert_eq!(error.code, "PUBLICATION_BUSY"),
        Ok(_) => panic!("The first publication fence must retain its cross-root destination claim"),
    }
    let claim_contended = Arc::new(Notify::new());
    let claim_witness = ClaimContention(claim_contended.clone());
    let fences = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let second_fences = fences.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let fences = second_fences.clone();
        Box::pin(async move {
            if matches!(event, nw_engine::ExecutionEvent::Fence(_)) {
                fences.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            }
            Ok(())
        })
    });
    let second_engine = engine.clone();
    let second_plan = claim_plan.clone();
    let cancellation = CancellationToken::new();
    let second_token = cancellation.clone();
    let second = tokio::spawn(async move {
        second_engine
            .execute_observed(&second_plan, second_token, "claim-owner-b", observer)
            .with_subscriber(claim_witness)
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        claim_contended.notified(),
    )
    .await
    .expect("Contending publication must encounter the held destination claim");
    cancellation.cancel();
    let cancelled = tokio::time::timeout(std::time::Duration::from_secs(5), second)
        .await
        .expect("Contending publication cancellation deadline")
        .unwrap()
        .unwrap_err();
    assert_eq!(cancelled.code, "CANCELLED");
    assert_eq!(
        cancelled.message,
        "Cancelled while waiting for destination publication"
    );
    assert_eq!(fences.load(std::sync::atomic::Ordering::Acquire), 0);
    assert!(!claim_output.exists());
    resume.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(10), first)
        .await
        .expect("Winning publication deadline")
        .unwrap()
        .unwrap();
    assert_eq!(
        std::fs::read(&source).unwrap(),
        std::fs::read(&claim_output).unwrap()
    );

    for (label, mut intent) in [("copy", rules()), ("remux", rules())] {
        let old_atime = std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400);
        std::fs::File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_accessed(old_atime))
            .unwrap();
        if label == "remux" {
            intent.stream_tag_patches = vec![StreamTagPatch {
                kind: StreamKind::Audio,
                source_indices: vec![2],
                original_languages: vec![],
                language: TagPatch::Keep,
                title: TagPatch::Set {
                    value: "Reviewed file times remux".into(),
                },
            }];
        }
        let output = reviewed_parent.join(format!("required-times-{label}.mkv"));
        let time_plan = engine
            .clean_plan_with_file_times_at(
                plan.source.clone(),
                &output,
                &intent,
                nw_domain::file_times::FileTimeRequest::RequireReviewed,
                "fixture-owner",
                nw_platform::epoch_seconds(),
            )
            .unwrap();
        let expected = match time_plan.file_times.as_ref().unwrap() {
            nw_domain::file_times::FileTimePlan::RequireReviewed { times } => times.clone(),
            _ => unreachable!(),
        };
        assert_eq!(expected.accessed_ns, "86400000000000");
        let observed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let observer: nw_engine::Observer = {
            let observed = observed.clone();
            std::sync::Arc::new(move |event| {
                let observed = observed.clone();
                Box::pin(async move {
                    let stage = match event {
                        nw_engine::ExecutionEvent::Prepared(args)
                            if args
                                .first()
                                .is_some_and(|arg| arg == "rust:preserve-file-times") =>
                        {
                            "prepare"
                        }
                        nw_engine::ExecutionEvent::Fence(_) => "fence",
                        nw_engine::ExecutionEvent::FileTimes { artifact, outcome } => {
                            assert!(std::path::Path::new(&artifact.path).exists());
                            assert_eq!(outcome.preserved, Some(true));
                            "file_times"
                        }
                        nw_engine::ExecutionEvent::Published(_, _) => "published",
                        _ => return Ok(()),
                    };
                    observed.lock().unwrap().push(stage);
                    Ok(())
                })
            })
        };
        engine
            .execute_observed(
                &time_plan,
                CancellationToken::new(),
                &format!("required-times-{label}"),
                observer,
            )
            .await
            .unwrap();
        assert_eq!(
            observed.lock().unwrap().as_slice(),
            ["prepare", "fence", "file_times", "published"],
        );
        assert_eq!(
            nw_platform::file_times::capture_metadata(&std::fs::metadata(&output).unwrap())
                .unwrap(),
            expected,
        );
        if label == "copy" {
            assert_eq!(
                std::fs::read(&source).unwrap(),
                std::fs::read(&output).unwrap()
            );
        }
    }
    let changed_output = reviewed_parent.join("changed-remux-stage.mkv");
    let changed_plan = engine
        .clean_plan(
            plan.source.clone(),
            &changed_output,
            &clean,
            "fixture-owner",
        )
        .unwrap();
    assert_eq!(changed_plan.resolution.action, CleanAction::Remux);
    let altered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let altered_stage = altered.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let altered = altered_stage.clone();
        Box::pin(async move {
            if let nw_engine::ExecutionEvent::Fence(fence) = event {
                use std::io::Write as _;
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(fence.proof)
                    .unwrap()
                    .write_all(b"changed after verification")
                    .unwrap();
                altered.store(true, std::sync::atomic::Ordering::Release);
            }
            Ok(())
        })
    });
    let changed = engine
        .execute_observed(
            &changed_plan,
            CancellationToken::new(),
            "changed-remux-stage",
            observer,
        )
        .await
        .unwrap_err();
    assert!(altered.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(changed.code, "VERIFICATION_FAILED");
    assert!(!changed_output.exists());

    let replaced_output = directory.path().join("physical-replacement.mkv");
    let replacement_plan = engine
        .clean_plan(
            plan.source.clone(),
            &replaced_output,
            &clean,
            "fixture-owner",
        )
        .unwrap();
    let original_source = source.clone();
    let retained_source = directory.path().join("retained-original.mkv");
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let source = original_source.clone();
        let retained = retained_source.clone();
        Box::pin(async move {
            if let nw_engine::ExecutionEvent::Prepared(_) = event {
                std::fs::rename(&source, &retained).unwrap();
                std::fs::copy(&retained, &source).unwrap();
                assert_eq!(
                    std::fs::read(&source).unwrap(),
                    std::fs::read(&retained).unwrap()
                );
            }
            Ok(())
        })
    });
    let rejected = engine
        .execute_observed(
            &replacement_plan,
            CancellationToken::new(),
            "source-replacement-fixture",
            observer,
        )
        .await
        .unwrap_err();
    assert_eq!(rejected.code, "SOURCE_CHANGED");
    assert!(!replaced_output.exists());
    assert_eq!(
        engine.media_process_capacity(),
        (2, 2, 0),
        "No process was spawned; changed-input admission must return capacity"
    );
}
