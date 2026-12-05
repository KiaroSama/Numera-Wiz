//! Verify and recover the accepted generation restoration overlay.
use super::*;

pub(super) fn exercise_restoration_overlay() {
    let f = fixture();
    f.store
        .put(
            "unit/opaque-baseline",
            &serde_json::json!({"unknown":[1,2,3]}),
        )
        .unwrap();
    let source_path = f.store.generation_path().unwrap();
    let source_object = nw_platform::files::source_object(&source_path.join("store.redb")).unwrap();
    let original_guard = raw_rows(&f.store, "meta/rollback-guard");
    let original_receipts = raw_rows(&f.store, "receipt/");
    let plan = f
        .store
        .prepare_media_promotion(&f.lease, &"ab".repeat(32), || Ok(105))
        .unwrap();
    let mut accept = Request::query(
        "maintenance.promotion.accept",
        serde_json::json!({"plan":plan}),
    );
    accept.replay_scope = Some(f.scope.clone());
    accept.idempotency_key = Some("real-promotion-for-overlay".into());
    let promoted = f
        .store
        .accept_media_promotion(
            &f.lease,
            &f.principal,
            &accept,
            &"ab".repeat(32),
            || Ok(106),
            &tokio_util::sync::CancellationToken::new(),
        )
        .unwrap();
    assert!(promoted.ok);
    assert!(!f.store.pending_media_maintenance().unwrap());
    let restoration = f
        .store
        .prepare_media_restoration(&f.lease, &plan.id, false, &"ab".repeat(32), || Ok(107))
        .unwrap();
    let mut restore = Request::query(
        "maintenance.promotion.restore.accept",
        serde_json::json!({"plan":restoration}),
    );
    restore.replay_scope = Some(f.scope.clone());
    restore.idempotency_key = Some("real-restoration-with-abort".into());
    // First install validates the independent overlay copy; abort the second,
    // real-S transaction after receipt/capability updates but before B.
    crate::restoration_control::ABORT_INSTALL.with(|count| count.set(2));
    let accepted = f
        .store
        .accept_media_restoration(
            &f.lease,
            &f.principal,
            &restore,
            false,
            &"ab".repeat(32),
            || Ok(108),
        )
        .unwrap();
    assert!(accepted.ok);
    assert!(accepted.receipt_id.is_some());
    assert!(f.store.pending_media_maintenance().unwrap());
    assert_eq!(f.lease.selection().unwrap().generation, 5);
    let source = redb::Database::builder()
        .open_read_only(source_path.join("store.redb"))
        .unwrap();
    let read = source.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    assert!(
        table
            .get(format!("restoration-control/{}", restoration.id).as_str())
            .unwrap()
            .is_none()
    );
    assert_eq!(
        table.get("meta/rollback-guard").unwrap().unwrap().value(),
        original_guard[0].1
    );
    assert_eq!(
        crate::decode::<Vec<String>>(
            table
                .get("meta/required-capabilities")
                .unwrap()
                .unwrap()
                .value()
        )
        .unwrap()
        .len(),
        9
    );
    let receipt_key = f.store.replay_key(&f.principal, &restore, 108).unwrap().0;
    assert!(
        table.get(receipt_key.as_str()).unwrap().is_none(),
        "Aborted receipt union and B must disappear together"
    );
    drop(table);
    drop(read);
    drop(source);
    crate::restoration_control::UNCERTAIN_INSTALL.with(|count| count.set(1));
    f.store.recover_media_restoration(&f.lease).unwrap();
    assert_eq!(f.lease.selection().unwrap().generation, 3);
    assert_eq!(
        nw_platform::files::source_object(&source_path.join("store.redb")).unwrap(),
        source_object
    );
    assert_eq!(raw_rows(&f.store, "meta/rollback-guard"), original_guard);
    for (key, raw) in original_receipts {
        assert_eq!(raw_rows(&f.store, &key), vec![(key, raw)]);
    }
    let barrier = raw_rows(&f.store, "restoration-control/");
    assert_eq!(barrier.len(), 1);
    let replay = f
        .store
        .replay_with_clock(&f.principal, &restore, || Ok(10000))
        .unwrap()
        .unwrap();
    assert_eq!(
        replay.receipt_id, accepted.receipt_id,
        "Expired review still replays the genuine raw receipt"
    );
    let observation_path = f
        .lease
        .state()
        .join("generation-workspaces")
        .join(&restoration.id)
        .join("restoration-installed.json");
    let captured = std::fs::read(&observation_path).unwrap();
    let observation: serde_json::Value = decode(&captured).unwrap();
    assert_eq!(
        observation["source_object"],
        serde_json::to_value(&source_object).unwrap()
    );
    assert!(
        observation["file_sha256"]
            .as_str()
            .is_some_and(|hash| hash.len() == 64)
    );
    // Exercise a real accepted Legacy reservation in the exposed source before
    // the existing independent repair/reopen validates its adopted business rows.
    let mut job = crate::test_cases::job();
    job.id = "restored-legacy-publication-capacity".into();
    job.creator = f.principal.clone();
    let scope = f.store.issue_scope(&f.principal, 109).unwrap();
    let mut submit = Request::query(
        "jobs.submit",
        serde_json::json!({"plan_id":job.plan.id,"plan_hash":job.plan.hash}),
    );
    submit.replay_scope = Some(scope);
    submit.idempotency_key = Some("restored-Legacy-journal-capacity".into());
    let submitted = f
        .store
        .accept_legacy_job_with_clock(
            &submit,
            &job,
            &nw_domain::access::ExecutionAuthorization {
                principal: f.principal.clone(),
                profile: None,
                revision: 0,
            },
            &tokio_util::sync::CancellationToken::new(),
            || Ok(110),
        )
        .unwrap();
    let slot = format!("publication/{}", job.id);
    let retained_slot = raw_rows(&f.store, &slot);
    assert_eq!(retained_slot.len(), 1);
    drop(f.store);
    crate::restorations::repair_owned_suffix(&f.lease).unwrap();
    let reopened = Store::open_selected(&f.lease).unwrap();
    assert_eq!(raw_rows(&reopened, "restoration-control/"), barrier);
    assert_eq!(raw_rows(&reopened, &slot), retained_slot);
    assert_eq!(
        reopened
            .replay(&f.principal, &submit, 110)
            .unwrap()
            .unwrap()
            .receipt_id,
        submitted.receipt_id
    );
    let mut stop = Request::query("jobs.cancel", serde_json::json!({"id":job.id}));
    stop.replay_scope = submit.replay_scope.clone();
    stop.idempotency_key = Some("restored-first-Legacy-cancel".into());
    let cancelled = reopened
        .cancel_legacy_job_with_clock(&f.principal, &stop, &job.id, || Ok(111))
        .unwrap();
    assert!(raw_rows(&reopened, &slot).is_empty());
    let cancel_key = format!("cancel/{}", job.id);
    let marker = raw_rows(&reopened, &cancel_key);
    assert_eq!(marker.len(), 1);
    drop(reopened);
    crate::restorations::repair_owned_suffix(&f.lease).unwrap();
    let reopened = Store::open_selected(&f.lease).unwrap();
    assert_eq!(raw_rows(&reopened, &cancel_key), marker);
    assert_eq!(
        reopened
            .replay(&f.principal, &stop, 111)
            .unwrap()
            .unwrap()
            .receipt_id,
        cancelled.receipt_id
    );
    assert_eq!(
        std::fs::read(&observation_path).unwrap(),
        captured,
        "Post-exposure observations are immutable, never rewritten against later physical bytes"
    );
    assert_eq!(
        reopened
            .get::<serde_json::Value>("unit/opaque-baseline")
            .unwrap()
            .unwrap(),
        serde_json::json!({"unknown":[1,2,3]})
    );
    reopened.close_generation(&f.lease).unwrap();
    let source_file = source_path.join("store.redb");
    let authority: crate::restorations::Authority = decode(
        &std::fs::read(
            observation_path
                .parent()
                .unwrap()
                .join("restoration-authority.json"),
        )
        .unwrap(),
    )
    .unwrap();
    // Retain the actual open-writer recovery header, then restore those same
    // fault bytes through the existing file handle after clean close. Capture
    // through the actual backend so Windows does not independently reopen a
    // file whose byte ranges are still exclusively locked by our writer.
    let dirty = f._directory.path().join("dirty-source-capture.redb");
    assert!(std::fs::metadata(&source_file).unwrap().len() <= 32 * 1024 * 1024);
    reopened.capture_dirty_restoration_source(
        &f.lease,
        &source_path,
        &authority,
        &dirty,
        |database| {
            let write = database.begin_write().unwrap();
            write
                .open_table(RECORDS)
                .unwrap()
                .insert(
                    "unit/opaque-baseline",
                    br#"{"contradiction":true}"#.as_slice(),
                )
                .unwrap();
            write.commit().unwrap();
        },
    );
    let mut original_file = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&source_file)
        .unwrap();
    let mut dirty_file = std::fs::File::open(&dirty).unwrap();
    std::io::copy(&mut dirty_file, &mut original_file).unwrap();
    original_file.sync_all().unwrap();
    drop(original_file);
    assert_eq!(
        crate::versions::inspect_closed(&source_path)
            .unwrap_err()
            .code,
        "STORE_RECOVERY_REQUIRED"
    );
    let before =
        nw_platform::files::identity(&source_file, &tokio_util::sync::CancellationToken::new())
            .unwrap();
    assert!(
        reopened
            .open_restoration_control(&f.lease, &source_path, &source_object, &authority)
            .is_err()
    );
    let after =
        nw_platform::files::identity(&source_file, &tokio_util::sync::CancellationToken::new())
            .unwrap();
    assert_eq!(
        (after.bytes, after.sha256),
        (before.bytes.clone(), before.sha256.clone()),
        "Contradictory dirty S must not be repaired before full continuity validation"
    );
    drop(reopened);
    assert!(crate::restorations::repair_owned_suffix(&f.lease).is_err());
    let after =
        nw_platform::files::identity(&source_file, &tokio_util::sync::CancellationToken::new())
            .unwrap();
    assert_eq!((after.bytes, after.sha256), (before.bytes, before.sha256));
    assert_eq!(
        nw_platform::files::source_object(&source_file).unwrap(),
        source_object
    );
}
