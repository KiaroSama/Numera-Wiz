//! Unit tests for `restoration_legacy::{validate, removable, validate_removed, validate_transition}`.
use super::{
    RECORDS,
    restoration_legacy::{removable, validate, validate_removed, validate_transition},
};
use nw_domain::{
    access::{AccessProfile, ExecutionAuthorization, ProfileMode, Publication},
    batches::{Batch, BatchMember, BatchPlan, FailurePolicy, PlannedItem, UnresolvedPolicy},
    ingest::{CompanionIntakePolicy, FolderIntakeLimits, FolderSnapshot, RegisterFolderInput},
    projects::{
        EntityEnvelope, EntityId, ProjectHeader, ProjectId, Revision,
        asset_presets::{Change, Options, Preset, State as PresetState},
    },
    records::{FileIdentity, Job, JobState, NativeObjectIdentity, NativeObjectKind},
};
use redb::{Database, ReadableDatabase, ReadableTable};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const PID: &str = "11111111-1111-4111-8111-111111111111";
const BIN_ID: &str = "22222222-2222-4222-8222-222222222222";
const EID: &str = "33333333-3333-4333-8333-333333333333";
const EPOCH: &str = "44444444-4444-4444-8444-444444444444";
const RECEIPT_ID: &str = "55555555-5555-4555-8555-555555555555";
const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn enc(v: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(v).unwrap()
}

fn open_db(dir: &std::path::Path, name: &str) -> Database {
    let db = Database::create(dir.join(name)).unwrap();
    let tx = db.begin_write().unwrap();
    let _ = tx.open_table(RECORDS).unwrap();
    tx.commit().unwrap();
    db
}

fn put(db: &Database, key: &str, bytes: &[u8]) {
    let tx = db.begin_write().unwrap();
    tx.open_table(RECORDS).unwrap().insert(key, bytes).unwrap();
    tx.commit().unwrap();
}

fn fid(path: &str, bytes: &str, sha256: &str) -> FileIdentity {
    FileIdentity {
        path: path.into(),
        bytes: bytes.into(),
        sha256: sha256.into(),
    }
}

fn cred(last_active: u64, revoked: bool) -> Value {
    json!({
        "context": {"principal": "alice", "profile": "prof-1"},
        "epoch": EPOCH, "expires": 1000, "last_active": last_active,
        "origin": "https://localhost", "audience": 1, "revoked": revoked,
    })
}

fn upload(id: &str, phase: &str, sealed: Option<FileIdentity>) -> Value {
    json!({
        "id": id, "principal": "alice", "profile": "prof-1",
        "display_name": "video.mkv", "expected": 128, "expected_hash": SHA_A,
        "expires": 2000, "phase": phase, "staging": format!("/tmp/{id}.part"), "sealed": sealed,
    })
}

fn folder(id: &str) -> FolderSnapshot {
    let mut s = FolderSnapshot {
        schema_version: 1,
        id: id.into(),
        creator: "alice".into(),
        data_root: "/root".into(),
        hash: String::new(),
        created_at: "100".into(),
        root: "/media".into(),
        root_object: NativeObjectIdentity {
            schema_version: 1,
            kind: NativeObjectKind::WindowsFileId128,
            volume: "vol-1".into(),
            object: "obj-1".into(),
            created_ns: None,
        },
        input: RegisterFolderInput {
            path: "/media".into(),
            recursive: false,
            exclude_relative: vec![],
            companion_policy: CompanionIntakePolicy::Inventory,
            probe_timeout: None,
        },
        limits: FolderIntakeLimits::default(),
        complete: true,
        visited_entries: 0,
        visited_directories: 1,
        scan_error: None,
        entries: vec![],
    };
    s.hash = s.digest().unwrap();
    s
}

fn batch_plan(id: &str, with_job: bool) -> (BatchPlan, Option<Job>) {
    let job = with_job.then(crate::test_cases::job);
    let plan_ref = job.as_ref().map(|j| nw_domain::batches::PlanReference {
        id: j.plan.id.clone(),
        hash: j.plan.hash.clone(),
    });
    let mut bp = BatchPlan {
        schema_version: 1,
        id: id.into(),
        creator: "alice".into(),
        data_root: "root-1".into(),
        hash: String::new(),
        created_at: "100".into(),
        expires_at: "1000".into(),
        failure_policy: FailurePolicy::RejectAll,
        unresolved_policy: UnresolvedPolicy::Reject,
        unresolved: vec![],
        items: vec![PlannedItem {
            companion: None,
            index: 0,
            asset_id: "asset-0".into(),
            source_sha256: SHA_A.into(),
            source_bytes: "1".into(),
            output_name: "out.mkv".into(),
            requested_output: "unit-output".into(),
            plan: plan_ref,
            action: with_job.then_some(nw_domain::mux::CleanAction::CopyUnchanged),
            error: (!with_job).then(|| nw_domain::DomainError::new("SKIPPED", "no-op")),
            extraction: None,
            packet_cut: None,
        }],
        folder_intake: None,
    };
    bp.hash = bp.digest().unwrap();
    (bp, job)
}

fn header(rev: u64, env_ver: u32) -> ProjectHeader {
    ProjectHeader {
        envelope_version: env_ver,
        schema_major: 1,
        id: ProjectId::parse(PID).unwrap(),
        creator: "alice".into(),
        name: "Demo".into(),
        revision: Revision(rev),
        root_bin_id: EntityId::parse(BIN_ID).unwrap(),
        entity_count: 1,
        sequence_count: 0,
        history_root: SHA_A.into(),
        materialized_revision: Revision(rev),
        change_digest: SHA_B.into(),
        compatibility: "v1".into(),
        extensions: BTreeMap::new(),
    }
}

fn entity(kind: &str, label: &str) -> EntityEnvelope {
    let payload_json = "{}".to_owned();
    EntityEnvelope {
        envelope_version: 1,
        id: EntityId::parse(EID).unwrap(),
        project_id: ProjectId::parse(PID).unwrap(),
        kind: kind.into(),
        kind_version: 1,
        owner_id: None,
        enabled: true,
        references: vec![],
        semantic_scope: "project".into(),
        label: label.into(),
        payload_sha256: nw_domain::projects::hash(payload_json.as_bytes()),
        payload_json,
        extensions: BTreeMap::new(),
    }
}

fn profile(revision: u64, principal: &str) -> AccessProfile {
    AccessProfile {
        schema_version: 1,
        id: "prof-1".into(),
        name: "Op".into(),
        principal: principal.into(),
        revision,
        enabled: true,
        client_sessions: false,
        mode: ProfileMode::Operate,
        owned_object_access: false,
        allowed_command_ids: BTreeSet::new(),
        object_grants: vec![],
        read_roots: vec![],
        write_roots: vec![],
    }
}

fn refused_val(t: &impl ReadableTable<&'static str, &'static [u8]>, key: &str, raw: &[u8]) {
    assert_eq!(
        validate(t, key, raw).unwrap_err().code,
        "RESTORATION_REFUSED",
        "key={key}"
    );
}

fn refused_tr(
    b: &impl ReadableTable<&'static str, &'static [u8]>,
    c: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    old: &[u8],
    new: &[u8],
) {
    assert_eq!(
        validate_transition(b, c, key, old, new).unwrap_err().code,
        "RESTORATION_REFUSED",
        "key={key}"
    );
}

#[test]
fn removable_classifies_every_known_namespace() {
    for k in [
        "credential/a",
        "upload/a",
        "project-entity/p/e",
        "project-bin/p/b",
        "project-track/p/t",
        "project-clip/p/c",
        "project-marker/p/m",
        "project-dependency/p/d",
        "project-reference/p/r",
        "project-patch/p/p",
        "project-op/p/o",
    ] {
        assert!(removable(k), "{k}");
    }
    for k in [
        "plan/a",
        "asset/a",
        "folder/a",
        "batch/a",
        "batch-plan/a",
        "job/a",
        "job-auth/a",
        "profile/a",
        "cancel/a",
        "publication/a",
        "project/p",
        "meta/root",
        "receipt/a",
        "unknown/a",
    ] {
        assert!(!removable(k), "{k}");
    }
}

#[test]
fn validate_checks_credentials_uploads_presets_and_folders() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path(), "validate.redb");
    let tx = db.begin_read().unwrap();
    let t = tx.open_table(RECORDS).unwrap();

    let long_key = format!("upload/{}", "a".repeat(129));
    for k in [
        "noslash",
        "credential/",
        long_key.as_str(),
        "upload/bad.id",
        "other/valid",
    ] {
        refused_val(&t, k, b"{}");
    }

    validate(
        &t,
        "asset-view-presets/alice",
        &enc(&PresetState::default()),
    )
    .unwrap();
    assert!(validate(&t, "asset-view-presets/alice", b"{}").is_err());

    let ckey = format!("credential/{SHA_A}");
    validate(&t, &ckey, &enc(&cred(50, false))).unwrap();
    validate(&t, &ckey, &enc(&cred(1000, true))).unwrap();
    assert!(validate(&t, "credential/not-hash", &enc(&cred(1, false))).is_err());
    for bad in [
        json!({"context":{"principal":"","profile":null},"epoch":EPOCH,"expires":10,"last_active":0}),
        json!({"context":{"principal":"a","profile":"bad id"},"epoch":EPOCH,"expires":10,"last_active":0}),
        json!({"context":{"principal":"a","profile":null},"epoch":"no-uuid","expires":10,"last_active":0}),
        json!({"context":{"principal":"a","profile":null},"epoch":EPOCH,"expires":0,"last_active":0}),
        json!({"context":{"principal":"a","profile":null},"epoch":EPOCH,"expires":10,"last_active":11}),
        json!({"context":{"principal":"a","profile":null},"epoch":EPOCH,"expires":10,"last_active":0,"origin":"x".repeat(4097)}),
    ] {
        refused_val(&t, &ckey, &enc(&bad));
    }

    let ok_seal = fid("/sealed/video.mkv", "128", SHA_A);
    for ph in ["reserved", "receiving", "interrupted"] {
        validate(&t, "upload/up-1", &enc(&upload("up-1", ph, None))).unwrap();
    }
    validate(
        &t,
        "upload/up-1",
        &enc(&upload("up-1", "ready", Some(ok_seal))),
    )
    .unwrap();
    refused_val(&t, "upload/up-1", &enc(&upload("up-1", "ready", None)));
    refused_val(&t, "upload/up-2", &enc(&upload("up-1", "reserved", None)));
    let mut bad_stage = upload("up-1", "reserved", None);
    bad_stage["staging"] = json!("/tmp/wrong.tmp");
    refused_val(&t, "upload/up-1", &enc(&bad_stage));
    refused_val(&t, "upload/up-1", &enc(&upload("up-1", "done", None)));
    for s in [
        fid("/s.mkv", "64", SHA_A),
        fid("/s.mkv", "128", SHA_B),
        fid("", "128", SHA_A),
    ] {
        refused_val(&t, "upload/up-1", &enc(&upload("up-1", "ready", Some(s))));
    }

    let fld = folder("fld-1");
    validate(&t, "folder/fld-1", &enc(&fld)).unwrap();
    refused_val(&t, "folder/fld-2", &enc(&fld));
    let mut bad_fld = fld;
    bad_fld.hash = SHA_B.into();
    assert!(validate(&t, "folder/fld-1", &enc(&bad_fld)).is_err());
}

#[test]
fn validate_checks_batch_plans_and_linked_batches() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path(), "batches.redb");
    let (bp0, _) = batch_plan("bp-0", false);
    put(&db, "batch-plan/bp-0", &enc(&bp0));
    let b0 = Batch {
        schema_version: 1,
        id: "b-0".into(),
        creator: "alice".into(),
        plan_id: bp0.id.clone(),
        plan_hash: bp0.hash.clone(),
        members: vec![BatchMember {
            index: 0,
            job_id: None,
        }],
        accepted_at: "150".into(),
    };

    let (bp1, j) = batch_plan("bp-1", true);
    let j = j.unwrap();
    let auth = ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    };
    put(&db, "batch-plan/bp-1", &enc(&bp1));
    put(&db, &format!("job/{}", j.id), &enc(&j));
    put(&db, &format!("job-auth/{}", j.id), &enc(&auth));
    let b1 = Batch {
        schema_version: 1,
        id: "b-1".into(),
        creator: "alice".into(),
        plan_id: bp1.id.clone(),
        plan_hash: bp1.hash.clone(),
        members: vec![BatchMember {
            index: 0,
            job_id: Some(j.id.clone()),
        }],
        accepted_at: "150".into(),
    };

    let tx = db.begin_read().unwrap();
    let t = tx.open_table(RECORDS).unwrap();
    validate(&t, "batch-plan/bp-0", &enc(&bp0)).unwrap();
    refused_val(&t, "batch-plan/wrong", &enc(&bp0));
    validate(&t, "batch/b-0", &enc(&b0)).unwrap();
    validate(&t, "batch/b-1", &enc(&b1)).unwrap();

    let mut bad_ver = b1.clone();
    bad_ver.schema_version = 2;
    let mut empty = b1.clone();
    empty.members.clear();
    refused_val(&t, "batch/b-1", &enc(&bad_ver));
    refused_val(&t, "batch/b-1", &enc(&empty));
    refused_val(&t, "batch/b-other", &enc(&b1));
    drop((t, tx));

    let bad_auth = ExecutionAuthorization {
        principal: "bob".into(),
        profile: None,
        revision: 0,
    };
    put(&db, &format!("job-auth/{}", j.id), &enc(&bad_auth));
    let tx = db.begin_read().unwrap();
    let t = tx.open_table(RECORDS).unwrap();
    refused_val(&t, "batch/b-1", &enc(&b1));
}

#[test]
fn validate_removed_handles_credentials_entities_cancellations_and_publications() {
    let dir = tempfile::tempdir().unwrap();
    let before_db = open_db(dir.path(), "before.redb");
    let current_db = open_db(dir.path(), "current.redb");

    let j = crate::test_cases::job();
    let mut retired = j.clone();
    retired.state = JobState::Failed;
    let auth = ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    };
    let resv = json!({
        "legacy_publication_reservation": 1, "root_id": "root-1",
        "job_id": j.id, "plan_hash": j.plan.hash, "output": j.plan.output,
    });
    let rkey = format!("receipt/{SHA_A}");
    let receipt = json!({
        "digest": SHA_B, "expires_at": 5000,
        "response": {
            "api_version": 1, "request_id": "r1", "ok": true, "receipt_id": RECEIPT_ID,
            "result": {"job_id": j.id, "cancel_requested": true, "state": "cancelled"}, "error": null,
        },
    });
    let c_resv = json!({"legacy_cancel_version": 1, "binding": resv, "receipt": null});
    let c_act = json!({
        "legacy_cancel_version": 1, "binding": resv,
        "receipt": {"key": rkey, "digest": SHA_B, "batch_id": null},
    });

    for (db, jb, extra_cancel, rev) in [
        (&before_db, &j, &c_resv, 1),
        (&current_db, &retired, &c_act, 2),
    ] {
        put(db, "meta/root", b"root-1");
        put(db, &format!("job/{}", j.id), &enc(jb));
        put(db, &format!("job-auth/{}", j.id), &enc(&auth));
        put(db, &format!("cancel/{}", j.id), &enc(extra_cancel));
        put(db, &format!("project/{PID}"), &enc(&header(rev, 1)));
    }
    put(&before_db, &format!("publication/{}", j.id), &enc(&resv));
    put(&current_db, &rkey, &enc(&receipt));

    let btx = before_db.begin_read().unwrap();
    let before = btx.open_table(RECORDS).unwrap();
    let ctx = current_db.begin_read().unwrap();
    let current = ctx.open_table(RECORDS).unwrap();

    validate_removed(
        &before,
        &current,
        &format!("credential/{SHA_A}"),
        &enc(&cred(10, false)),
    )
    .unwrap();
    validate_removed(
        &before,
        &current,
        "upload/up-1",
        &enc(&upload("up-1", "reserved", None)),
    )
    .unwrap();
    assert!(validate_removed(&before, &current, "plan/p1", b"{}").is_err());

    let ekey = format!("project-entity/{PID}/{EID}");
    let known = enc(&entity("bin", "Root"));
    validate_removed(&before, &current, &ekey, &known).unwrap();
    assert!(validate_removed(&before, &current, &ekey, &enc(&entity("future_kind", "X"))).is_err());
    assert!(validate_removed(&before, &before, &ekey, &known).is_err());

    validate_removed(
        &before,
        &current,
        &format!("cancel/{}", j.id),
        &enc(&c_resv),
    )
    .unwrap();
    validate_removed(
        &before,
        &current,
        &format!("publication/{}", j.id),
        &enc(&resv),
    )
    .unwrap();
    let fenced = Publication {
        read_purpose_version: 1,
        job_id: j.id.clone(),
        proof: SHA_A.into(),
        output: j.plan.output.clone(),
        identity: fid(&j.plan.output, "1", SHA_A),
        verified: "ok".into(),
        published: false,
    };
    assert!(
        validate_removed(
            &before,
            &current,
            &format!("publication/{}", j.id),
            &enc(&fenced)
        )
        .is_err()
    );
}

#[test]
fn validate_transition_enforces_immutability_and_monotonic_updates() {
    let dir = tempfile::tempdir().unwrap();
    let before_db = open_db(dir.path(), "t_before.redb");
    let current_db = open_db(dir.path(), "t_current.redb");
    let btx = before_db.begin_read().unwrap();
    let before = btx.open_table(RECORDS).unwrap();
    let ctx = current_db.begin_read().unwrap();
    let current = ctx.open_table(RECORDS).unwrap();

    for k in [
        "plan/p",
        "asset/a",
        "folder/f",
        "batch-plan/bp",
        "batch/b",
        "job-auth/j",
        "unknown/u",
    ] {
        refused_tr(&before, &current, k, b"{}", b"{}");
    }

    let old_ps = PresetState::default();
    let (new_ps, _) = old_ps
        .clone()
        .change(
            Revision(0),
            Change::Save {
                preset: Preset {
                    id: EntityId::parse(EID).unwrap(),
                    name: "Default".into(),
                    options: Options {
                        filter: None,
                        sort: Default::default(),
                    },
                },
            },
        )
        .unwrap();
    let (op, np) = (enc(&old_ps), enc(&new_ps));
    validate_transition(&before, &current, "asset-view-presets/alice", &op, &np).unwrap();
    refused_tr(&before, &current, "asset-view-presets/alice", &np, &op);

    let (p1, p2, pb) = (
        enc(&profile(1, "alice")),
        enc(&profile(2, "alice")),
        enc(&profile(2, "bob")),
    );
    validate_transition(&before, &current, "profile/prof-1", &p1, &p2).unwrap();
    refused_tr(&before, &current, "profile/prof-1", &p2, &p1);
    refused_tr(&before, &current, "profile/prof-1", &p1, &pb);

    let j1 = crate::test_cases::job();
    let mut j2 = j1.clone();
    j2.state = JobState::Failed;
    let mut jb = j1.clone();
    jb.creator = "bob".into();
    validate_transition(&before, &current, "job/test-job", &enc(&j1), &enc(&j2)).unwrap();
    refused_tr(&before, &current, "job/test-job", &enc(&j2), &enc(&j1));
    refused_tr(&before, &current, "job/test-job", &enc(&j1), &enc(&jb));

    let pub0 = Publication {
        read_purpose_version: 1,
        job_id: j1.id.clone(),
        proof: SHA_A.into(),
        output: j1.plan.output.clone(),
        identity: fid(&j1.plan.output, "1", SHA_A),
        verified: "ok".into(),
        published: false,
    };
    let mut pub1 = pub0.clone();
    pub1.published = true;
    let mut rb = serde_json::to_value(&pub0).unwrap();
    rb["reviewed_rollback_intent"] = json!({"version": 1});
    validate_transition(
        &before,
        &current,
        "publication/test-job",
        &enc(&pub0),
        &enc(&pub1),
    )
    .unwrap();
    refused_tr(
        &before,
        &current,
        "publication/test-job",
        &enc(&pub1),
        &enc(&pub1),
    );
    refused_tr(
        &before,
        &current,
        "publication/test-job",
        &enc(&rb),
        &enc(&pub1),
    );

    let (h1, h2, hro) = (enc(&header(1, 1)), enc(&header(2, 1)), enc(&header(1, 2)));
    validate_transition(&before, &current, &format!("project/{PID}"), &h1, &h2).unwrap();
    refused_tr(&before, &current, &format!("project/{PID}"), &h2, &h1);
    assert!(validate_transition(&before, &current, &format!("project/{PID}"), &hro, &h2).is_err());

    let (e1, e2, eu) = (
        enc(&entity("bin", "Old")),
        enc(&entity("bin", "New")),
        enc(&entity("future", "Old")),
    );
    let ek = format!("project-entity/{PID}/{EID}");
    validate_transition(&before, &current, &ek, &e1, &e2).unwrap();
    refused_tr(&before, &current, &ek, &eu, &e2);

    let (c1, c2, cb) = (
        enc(&cred(10, false)),
        enc(&cred(20, true)),
        enc(&cred(5, false)),
    );
    let ck = format!("credential/{SHA_A}");
    validate_transition(&before, &current, &ck, &c1, &c2).unwrap();
    refused_tr(&before, &current, &ck, &c2, &c1);
    refused_tr(&before, &current, &ck, &c1, &cb);

    let u1 = enc(&upload("up-1", "receiving", None));
    let u2 = enc(&upload(
        "up-1",
        "ready",
        Some(fid("/sealed/video.mkv", "128", SHA_A)),
    ));
    let u3 = enc(&upload(
        "up-1",
        "ready",
        Some(fid("/sealed/video.mkv", "128", SHA_B)),
    ));
    validate_transition(&before, &current, "upload/up-1", &u1, &u2).unwrap();
    refused_tr(&before, &current, "upload/up-1", &u2, &u3);

    validate_transition(
        &before,
        &current,
        &format!("project-bin/{PID}/b1"),
        b"{}",
        b"{}",
    )
    .unwrap();
}
