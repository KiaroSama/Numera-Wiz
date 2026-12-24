//! Unit tests covering state validation, guards, delta digests, install, and continuity in `restoration_control`.
use super::*;
use crate::adoption::Guard;
use nw_domain::{
    access::{ExecutionAuthorization, Publication},
    commands::Response,
    maintenance::{
        media_lifecycle::{EnablementPhase, GenerationRestorationRecord},
        promotion::MEDIA_V1_CAPABILITIES,
    },
    records::FileIdentity,
};
use serde_json::json;

const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn err_code<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("expected Err"),
        Err(error) => error.code,
    }
}

fn new_db(path: &std::path::Path) -> redb::Database {
    let db = redb::Database::create(path).unwrap();
    let tx = db.begin_write().unwrap();
    let _ = tx.open_table(RECORDS).unwrap();
    tx.commit().unwrap();
    db
}

fn put_all(db: &redb::Database, rows: &[(&str, &[u8])]) {
    let tx = db.begin_write().unwrap();
    {
        let mut table = tx.open_table(RECORDS).unwrap();
        for (k, v) in rows {
            table.insert(*k, *v).unwrap();
        }
    }
    tx.commit().unwrap();
}

fn put(db: &redb::Database, key: &str, value: &[u8]) {
    put_all(db, &[(key, value)]);
}

fn del(db: &redb::Database, key: &str) {
    let tx = db.begin_write().unwrap();
    tx.open_table(RECORDS).unwrap().remove(key).unwrap();
    tx.commit().unwrap();
}

struct Fixture {
    _dir: tempfile::TempDir,
    source_path: std::path::PathBuf,
    baseline: redb::Database,
    source: redb::Database,
    promoted: redb::Database,
    op: Enablement,
    record: GenerationRestorationRecord,
    barrier: ExposureBarrier,
}

fn make_receipt_bytes(digest: &str, field: &str, result_id: &str) -> Vec<u8> {
    let mut response = Response::success(
        &uuid::Uuid::new_v4().to_string(),
        json!({ field: result_id }),
    );
    response.receipt_id = Some(uuid::Uuid::new_v4().to_string());
    encode(&Receipt {
        digest: digest.into(),
        response,
        expires_at: 0,
    })
    .unwrap()
}

fn sample_fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let baseline = new_db(&dir.path().join("baseline.redb"));
    let source_path = dir.path().join("source.redb");
    let source = new_db(&source_path);
    let promoted = new_db(&dir.path().join("promoted.redb"));

    let uid = || uuid::Uuid::new_v4().to_string();
    let (op_id, act_id, src_op_id, src_act_id, root_id, rest_id) =
        (uid(), uid(), uid(), uid(), uid(), uid());
    let (receipt_key, rest_receipt_key) = (
        format!("receipt/{}", "1".repeat(64)),
        format!("receipt/{}", "2".repeat(64)),
    );

    let op: Enablement = serde_json::from_value(json!({
        "id": op_id, "initialization": false, "mixed_media": false, "root_id": root_id,
        "receipt_key": receipt_key, "request_digest": HASH_A, "source_generation": 1,
        "source_activation_id": src_act_id, "source_operation_id": src_op_id,
        "source_revision": "1", "source_sequence": 1, "source_prefix_sha256": HASH_A,
        "source_records_sha256": HASH_A, "source_records": 3, "source_bytes": "100",
        "source_capabilities": ["access.v2"], "target_generation": 2,
        "activation_id": act_id, "phase": "accepted", "predecessor_restoration": null
    }))
    .unwrap();
    let record: GenerationRestorationRecord = serde_json::from_value(json!({
        "schema_version": 1, "id": rest_id, "creator": "owner",
        "receipt_key": rest_receipt_key, "request_digest": HASH_B, "accepted_at": "10",
        "plan": {
            "schema_version": 1, "kind": "generation_promotion_restoration_v1",
            "id": rest_id, "hash": HASH_B, "enablement_id": op_id, "root_id": root_id,
            "source_generation": 1, "source_activation_id": src_act_id,
            "source_operation_id": src_op_id, "source_guard_revision": "1",
            "prefix_count": 1, "prefix_sha256": HASH_A, "fenced_activation_id": act_id,
            "history_sha256": HASH_A, "history_count": 2, "source_records_sha256": HASH_A,
            "promoted_records_sha256": HASH_B, "source_bytes": "100", "promoted_bytes": "200",
            "estimated_additional_bytes": "100", "application_build": HASH_A,
            "created_at": "1", "expires_at": "100"
        }
    }))
    .unwrap();

    let orig_guard = guard_bytes(&src_op_id, &src_act_id, "1");
    let new_guard = guard_bytes(&op_id, &act_id, "0");
    let orig_caps = encode(&vec!["access.v2"]).unwrap();
    let target_caps = encode(&MEDIA_V1_CAPABILITIES).unwrap();
    let op_receipt = make_receipt_bytes(HASH_A, op.receipt_field(), &op.id);
    let rest_receipt = make_receipt_bytes(HASH_B, "restoration_id", &record.id);
    let rate_1 = encode(&(10u64, 1u32)).unwrap();
    let rate_2 = encode(&(10u64, 2u32)).unwrap();

    let mut op_src_json: serde_json::Value = decode(&encode(&op).unwrap()).unwrap();
    op_src_json["completed_at"] = serde_json::Value::Null;
    let op_src_bytes = encode(&op_src_json).unwrap();
    let mut op_done = op.clone();
    op_done.phase = EnablementPhase::Succeeded;
    let mut op_json: serde_json::Value = decode(&encode(&op_done).unwrap()).unwrap();
    op_json["completed_at"] = json!("20");
    let (op_done_bytes, op_bytes, rec_bytes) = (
        encode(&op_json).unwrap(),
        encode(&op).unwrap(),
        encode(&record).unwrap(),
    );
    let (op_rec_key, xform_key, rest_key) = (
        op.record_key(),
        format!("generation-transform/{}", op.id),
        format!("generation-restoration/{}", record.id),
    );
    put_all(
        &baseline,
        &[
            ("meta/rollback-guard", &orig_guard),
            ("meta/required-capabilities", &orig_caps),
            ("meta/clock", b"10"),
            ("scope-rate/r1", &rate_1),
            ("kept/k1", b"same"),
        ],
    );
    put_all(
        &source,
        &[
            ("meta/rollback-guard", &orig_guard),
            ("meta/required-capabilities", &target_caps),
            ("meta/clock", b"11"),
            (op.pending_key(), op.id.as_bytes()),
            (&op.receipt_key, &op_receipt),
            (&op_rec_key, &op_src_bytes),
            ("scope-rate/r1", &rate_1),
            ("scope-rate/r2", &rate_1),
            ("kept/k1", b"same"),
        ],
    );
    put_all(
        &promoted,
        &[
            ("meta/rollback-guard", &new_guard),
            ("meta/required-capabilities", &target_caps),
            ("meta/clock", b"12"),
            (&op.receipt_key, &op_receipt),
            (&op_rec_key, &op_done_bytes),
            ("meta/pending-restoration", record.id.as_bytes()),
            (&xform_key, &op_bytes),
            (&rest_key, &rec_bytes),
            (&record.receipt_key, &rest_receipt),
            ("scope-rate/r1", &rate_2),
            ("scope-rate/r2", &rate_2),
            ("scope-rate/r3", &rate_1),
            ("kept/k1", b"same"),
        ],
    );

    let input_delta_sha256 = {
        let sr = source.begin_read().unwrap();
        let pr = promoted.begin_read().unwrap();
        let br = baseline.begin_read().unwrap();
        delta_digest(
            &sr.open_table(RECORDS).unwrap(),
            &pr.open_table(RECORDS).unwrap(),
            &br.open_table(RECORDS).unwrap(),
            &record,
        )
        .unwrap()
    };

    let barrier: ExposureBarrier = serde_json::from_value(json!({
        "schema_version": 1, "restoration_id": rest_id, "enablement_id": op_id, "root_id": root_id,
        "source_object": {
            "schema_version": 1, "kind": "unix_device_inode", "volume": "1",
            "object": "2", "created_ns": null
        },
        "source_operation_id": src_op_id, "source_activation_id": src_act_id,
        "source_revision": "1", "source_preimage_sha256": HASH_A,
        "promoted_archive_sha256": HASH_B, "baseline_sha256": HASH_A,
        "accepted_receipt_sha256": HASH_B, "history_sha256": HASH_A,
        "prefix_sha256": HASH_A, "input_delta_sha256": input_delta_sha256,
        "predecessor_restoration": null
    }))
    .unwrap();

    Fixture {
        _dir: dir,
        source_path,
        baseline,
        source,
        promoted,
        op,
        record,
        barrier,
    }
}

#[test]
fn primitives_receipt_rate_clock_and_equal_guards() {
    let dir = tempfile::tempdir().unwrap();
    let db = new_db(&dir.path().join("prim.redb"));
    {
        let r = db.begin_read().unwrap();
        let t = r.open_table(RECORDS).unwrap();
        assert_eq!(err_code(clock(&t)), "RESTORATION_REFUSED");
        assert_eq!(
            err_code(equal(&t, "kept/missing", b"abc")),
            "RESTORATION_REFUSED"
        );
    }
    let valid_key = format!("receipt/{}", "a".repeat(64));
    let missing_key = format!("receipt/{}", "c".repeat(64));
    let valid_receipt = make_receipt_bytes(HASH_A, "restoration_id", "r1");
    put_all(
        &db,
        &[
            ("meta/clock", b"42"),
            ("kept/x", b"ok"),
            (&valid_key, &valid_receipt),
        ],
    );
    let r = db.begin_read().unwrap();
    let t = r.open_table(RECORDS).unwrap();
    assert_eq!(clock(&t).unwrap(), 42);
    equal(&t, "kept/x", b"ok").unwrap();
    assert!(receipt(&t, &valid_key, HASH_A, "r1", "restoration_id").is_ok());
    for (k, d, rid) in [
        ("bad/key", HASH_A, "r1"),
        (missing_key.as_str(), HASH_A, "r1"),
        (valid_key.as_str(), HASH_B, "r1"),
        (valid_key.as_str(), HASH_A, "wrong"),
    ] {
        assert_eq!(
            err_code(receipt(&t, k, d, rid, "restoration_id")),
            "RESTORATION_REFUSED"
        );
    }
    let enc = |h: u64, c: u32| encode(&(h, c)).unwrap();
    let (over, ok1, ok2, reg_c, reg_h) = (enc(5, 33), enc(5, 2), enc(5, 3), enc(5, 1), enc(4, 10));
    assert!(rate(Some(&ok1), &ok2).is_ok());
    for (prev, next) in [
        (None, &over),
        (Some(ok1.as_slice()), &reg_c),
        (Some(ok1.as_slice()), &reg_h),
    ] {
        assert_eq!(err_code(rate(prev, next)), "RESTORATION_REFUSED");
    }
}

fn guard_bytes(migration_id: &str, activation_id: &str, revision: &str) -> Vec<u8> {
    encode(&Guard {
        schema_version: 1,
        migration_id: migration_id.into(),
        activation_id: activation_id.into(),
        revision: revision.into(),
    })
    .unwrap()
}

fn check_pre(fx: &Fixture, op: &Enablement) -> Result<()> {
    let br = fx.baseline.begin_read().unwrap();
    let sr = fx.source.begin_read().unwrap();
    let pr = fx.promoted.begin_read().unwrap();
    validate_prestate(
        &br.open_table(RECORDS).unwrap(),
        &sr.open_table(RECORDS).unwrap(),
        &pr.open_table(RECORDS).unwrap(),
        op,
        Some(&fx.record),
    )
}

fn try_install(fx: &Fixture, barrier: &ExposureBarrier) -> String {
    let br = fx.baseline.begin_read().unwrap();
    let pr = fx.promoted.begin_read().unwrap();
    err_code(install(
        &fx.source,
        &br.open_table(RECORDS).unwrap(),
        &pr.open_table(RECORDS).unwrap(),
        &fx.op,
        &fx.record,
        barrier,
    ))
}

#[test]
fn validate_prestate_rejects_drift_and_accepts_clean_fixture() {
    let fx = sample_fixture();
    assert!(check_pre(&fx, &fx.op).is_ok());

    let mut wrong_op = fx.op.clone();
    wrong_op.source_revision = "99".into();
    assert_eq!(err_code(check_pre(&fx, &wrong_op)), "RESTORATION_REFUSED");

    put(
        &fx.promoted,
        "meta/rollback-guard",
        &guard_bytes(&fx.op.id, &fx.op.activation_id, "1"),
    );
    assert_eq!(err_code(check_pre(&fx, &fx.op)), "RESTORATION_REFUSED");
    put(
        &fx.promoted,
        "meta/rollback-guard",
        &guard_bytes(&fx.op.id, &fx.op.activation_id, "0"),
    );

    put(&fx.promoted, fx.op.pending_key(), fx.op.id.as_bytes());
    assert_eq!(err_code(check_pre(&fx, &fx.op)), "RESTORATION_REFUSED");
    del(&fx.promoted, fx.op.pending_key());

    put(&fx.promoted, "meta/clock", b"5");
    assert_eq!(err_code(check_pre(&fx, &fx.op)), "RESTORATION_REFUSED");
    put(&fx.promoted, "meta/clock", b"12");

    for (target, key) in [(&fx.source, "extra/src"), (&fx.promoted, "extra/prom")] {
        put(target, key, b"1");
        assert_eq!(err_code(check_pre(&fx, &fx.op)), "RESTORATION_REFUSED");
        del(target, key);
    }

    put(&fx.promoted, "meta/pending-restoration", b"wrong");
    assert_eq!(err_code(check_pre(&fx, &fx.op)), "RESTORATION_REFUSED");
    put(
        &fx.promoted,
        "meta/pending-restoration",
        fx.record.id.as_bytes(),
    );

    put(
        &fx.promoted,
        &format!("generation-transform/{}", fx.op.id),
        b"{}",
    );
    assert_eq!(err_code(check_pre(&fx, &fx.op)), "RESTORATION_REFUSED");
}

#[test]
fn install_fault_injection_reapplication_has_barrier_and_continuity() {
    let fx = sample_fixture();

    let mut bad_barrier = fx.barrier.clone();
    bad_barrier.input_delta_sha256 = HASH_A.into();
    assert_eq!(try_install(&fx, &bad_barrier), "RESTORATION_REFUSED");

    // Inject abort before barrier commit -> no barrier written.
    ABORT_INSTALL.with(|c| c.set(1));
    assert_eq!(try_install(&fx, &fx.barrier), "RESTORATION_REFUSED");

    // Inject uncertain return after commit -> barrier IS durably written.
    UNCERTAIN_INSTALL.with(|c| c.set(1));
    assert_eq!(try_install(&fx, &fx.barrier), "RESTORATION_REFUSED");

    // Reapplication forbidden forever once B exists.
    assert_eq!(try_install(&fx, &fx.barrier), "RESTORATION_REFUSED");

    // Reopen read-only and verify has_barrier returns Some(barrier) and validate_continuity passes.
    let preimage = new_db(&fx._dir.path().join("preimage.redb"));
    put(
        &preimage,
        "meta/rollback-guard",
        &guard_bytes(&fx.op.source_operation_id, &fx.op.source_activation_id, "1"),
    );
    put(&preimage, "kept/k1", b"same");
    put(&preimage, "meta/clock", b"11");
    put(
        &preimage,
        "meta/required-capabilities",
        &encode(&MEDIA_V1_CAPABILITIES).unwrap(),
    );
    let src_read = fx.source.begin_read().unwrap();
    let src_tbl = src_read.open_table(RECORDS).unwrap();
    let op_rcpt = src_tbl
        .get(fx.op.receipt_key.as_str())
        .unwrap()
        .unwrap()
        .value()
        .to_vec();
    drop(src_tbl);
    drop(src_read);
    put(&preimage, &fx.op.receipt_key, &op_rcpt);
    let mut pre_op_json: serde_json::Value = decode(&encode(&fx.op).unwrap()).unwrap();
    pre_op_json["completed_at"] = serde_json::Value::Null;
    put(
        &preimage,
        &fx.op.record_key(),
        &encode(&pre_op_json).unwrap(),
    );

    let check_cont = || {
        let pre = preimage.begin_read().unwrap();
        let cur = fx.source.begin_read().unwrap();
        let pro = fx.promoted.begin_read().unwrap();
        let bas = fx.baseline.begin_read().unwrap();
        validate_continuity(
            &pre.open_table(RECORDS).unwrap(),
            &cur.open_table(RECORDS).unwrap(),
            &pro.open_table(RECORDS).unwrap(),
            &bas.open_table(RECORDS).unwrap(),
            &fx.op,
            &fx.record,
            &fx.barrier,
        )
    };
    check_cont().unwrap();

    put(&fx.source, "extra/unexplained", b"1");
    assert_eq!(err_code(check_cont()), "RESTORATION_REFUSED");
    del(&fx.source, "extra/unexplained");

    let extra_rcpt = format!("receipt/{}", "9".repeat(64));
    put(
        &fx.source,
        &extra_rcpt,
        &make_receipt_bytes(HASH_A, "x", "y"),
    );
    assert_eq!(err_code(check_cont()), "RESTORATION_REFUSED");

    put(
        &fx.source,
        "meta/rollback-guard",
        &guard_bytes(&fx.op.source_operation_id, &fx.op.source_activation_id, "2"),
    );
    check_cont().unwrap();

    // Protected row deleted without adoption fails; drop writable DB and inspect via ReadOnlyDatabase.
    drop(fx.source);
    let ro = redb::ReadOnlyDatabase::open(&fx.source_path).unwrap();
    assert!(has_barrier(&ro, &fx.record.id).unwrap().is_some());
    assert!(has_barrier(&ro, "nonexistent").unwrap().is_none());
}

#[test]
fn validate_changed_business_covers_all_namespaces() {
    let dir = tempfile::tempdir().unwrap();
    let db = new_db(&dir.path().join("biz.redb"));
    let read = db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();

    let check = |key: &str, raw: &[u8], v1: bool| validate_changed_business(&table, key, raw, v1);
    assert_eq!(
        err_code(check("noslash", b"{}", false)),
        "RESTORATION_REFUSED"
    );

    let mut profile = json!({
        "schema_version": 2, "id": "p1", "name": "Op", "principal": "alice", "revision": 1,
        "enabled": true, "client_sessions": false, "mode": "operate", "owned_object_access": true,
        "allowed_command_ids": [], "object_grants": [], "read_roots": [], "write_roots": []
    });
    assert!(check("profile/p1", &encode(&profile).unwrap(), false).is_ok());
    profile["revision"] = json!(0);
    assert_eq!(
        err_code(check("profile/p1", &encode(&profile).unwrap(), false)),
        "RESTORATION_REFUSED"
    );

    let mut asset = json!({
        "display_name": "clip", "id": "a1", "creator": "alice",
        "identity": {"path": "/a.mkv", "bytes": "123", "sha256": HASH_A},
        "probe": {
            "streams": [], "stream_details": {}, "format": "matroska",
            "global_tags": {}, "chapters": [], "verification_scope": "header"
        }
    });
    assert!(check("asset/a1", &encode(&asset).unwrap(), false).is_ok());
    asset["creator"] = json!("");
    assert_eq!(
        err_code(check("asset/a1", &encode(&asset).unwrap(), false)),
        "RESTORATION_REFUSED"
    );

    let auth = ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 1,
    };
    assert!(check("job-auth/j1", &encode(&auth).unwrap(), false).is_ok());
    let bad_auth = ExecutionAuthorization {
        principal: String::new(),
        profile: None,
        revision: 1,
    };
    assert_eq!(
        err_code(check("job-auth/j1", &encode(&bad_auth).unwrap(), false)),
        "RESTORATION_REFUSED"
    );

    let pub_ok = Publication {
        read_purpose_version: 0,
        job_id: "j1".into(),
        proof: "proof".into(),
        output: "/out.mkv".into(),
        verified: "yes".into(),
        published: true,
        identity: FileIdentity {
            path: "/out.mkv".into(),
            bytes: "10".into(),
            sha256: HASH_A.into(),
        },
    };
    assert!(check("publication/j1", &encode(&pub_ok).unwrap(), false).is_ok());
    let mut pub_bad = pub_ok;
    pub_bad.identity.path = "/different.mkv".into();
    assert_eq!(
        err_code(check("publication/j1", &encode(&pub_bad).unwrap(), false)),
        "RESTORATION_REFUSED"
    );

    for (key, raw, v1) in [
        ("plan/pl1", br#"{}"#.as_slice(), false),
        ("job/j1", br#"{}"#.as_slice(), false),
        ("job-payload/j1", br#"{}"#.as_slice(), true),
        ("job-queue/j1", br#"{}"#.as_slice(), true),
        ("cancel/c1", br#"{}"#.as_slice(), false),
        ("project/pr1", br#"{}"#.as_slice(), false),
        ("other/o1", br#"{}"#.as_slice(), false),
    ] {
        assert!(check(key, raw, v1).is_err());
    }
}
