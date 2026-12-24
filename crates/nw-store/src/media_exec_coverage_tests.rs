//! Deterministic unit tests covering `media_execution` and `media_execution_v2` store paths.
use super::{
    RECORDS, Store, encode,
    media_execution::{
        MediaFloor, pending_media_cancellations, publication_fence, require_media_floor,
        reserve_queue_room, valid_publication_proof_path, validate_queue_identity,
    },
    media_execution_v2::MixedAcceptance,
};
use nw_domain::{
    DomainError,
    access::{AccessProfile, ExecutionAuthorization, Publication},
    commands::Request,
    maintenance::{media_v2::MEDIA_V2_CAPABILITIES, promotion::MEDIA_V1_CAPABILITIES},
    media::{
        self, AudioCodec, AudioIntent, AudioLayout, Capture, ComponentIdentity, Container,
        Destination, MediaPlanV2, MediaSettings, MediaTools, MixedCapture, MixedReview, MixedTools,
        OutputIntent, RawFact, RenderContractV2, VideoCodec,
    },
    media_execution::{
        self as domain, AcceptedMediaPayload, MEDIA_OUTPUT_ARTIFACT, MediaArtifactState,
        MediaJobState, MediaJobV1, MediaResourceReservation,
    },
    media_v2_execution::{
        AcceptedMixedPayload, MediaJobV2, MixedExecutionAuthority, MixedOriginalBindings,
    },
    projects::{EntityId, ProjectId, Revision, hash},
    records::StagingIntent,
    time::{Rational, TimeRange},
};
use nw_platform::files;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const ENTITY: &[u8] = b"media-cov-entity";

struct V2Bundle {
    job: MediaJobV2,
    payload: AcceptedMixedPayload,
    originals: MixedOriginalBindings,
    authority: MixedExecutionAuthority,
    project: ProjectId,
}

impl V2Bundle {
    fn acc(&self) -> MixedAcceptance<'_> {
        MixedAcceptance {
            job: &self.job,
            payload: &self.payload,
            originals: &self.originals,
            authority: &self.authority,
        }
    }
}

fn write_kv(store: &Store, key: &str, bytes: &[u8]) {
    let tx = store.db.begin_control_write().unwrap();
    tx.open_table(RECORDS).unwrap().insert(key, bytes).unwrap();
    tx.commit().unwrap();
}

fn set_floor(store: &Store, caps: &[&str]) {
    write_kv(store, "meta/schema", b"3");
    write_kv(store, "meta/required-capabilities", &encode(&caps).unwrap());
}

fn seed_project(store: &Store, creator: &str) -> (ProjectId, EntityId, Vec<u8>) {
    let pid = ProjectId::parse(Uuid::new_v4().to_string()).unwrap();
    let seq = EntityId::parse(Uuid::new_v4().to_string()).unwrap();
    let hdr = serde_json::to_vec(&json!({
        "envelope_version": 1, "schema_major": 1, "id": pid, "creator": creator,
        "name": "Coverage", "revision": "1", "root_bin_id": Uuid::new_v4().to_string(),
        "entity_count": 1, "sequence_count": 1, "history_root": "aa".repeat(32),
        "materialized_revision": "1", "change_digest": "bb".repeat(32),
        "compatibility": "v1", "extensions": {}
    }))
    .unwrap();
    write_kv(store, &format!("project/{pid}"), &hdr);
    write_kv(store, &format!("project-entity/{pid}/{seq}"), ENTITY);
    (pid, seq, hdr)
}

fn err_code<T>(r: nw_domain::Result<T>) -> String {
    r.err().unwrap().code
}

fn req(scope: &str, cmd: &str, params: Value, key: &str) -> Request {
    let mut r = Request::query(cmd, params);
    r.replay_scope = Some(scope.into());
    r.idempotency_key = Some(key.into());
    r
}

fn pub_rec(job_id: &str, ws: &Path, output: &Path, bytes: &str, sha: &str, v: &str) -> Publication {
    let out_s = files::path_text(output).unwrap();
    let proof = files::path_text(&ws.join(format!(".numera-proof-{}", Uuid::new_v4()))).unwrap();
    serde_json::from_value(json!({
        "read_purpose_version": 1, "job_id": job_id, "proof": proof, "output": out_s,
        "identity": { "path": out_s, "bytes": bytes, "sha256": sha },
        "verified": v, "published": false
    }))
    .unwrap()
}

fn parent_obj(output: &Path) -> nw_domain::records::NativeObjectIdentity {
    files::DirectoryStamp::capture_resolved(output.parent().unwrap())
        .unwrap()
        .object_identity()
        .unwrap()
}

fn base_settings() -> MediaSettings {
    MediaSettings {
        width: 16,
        height: 16,
        frame_rate: Rational::new(25, 1).unwrap(),
        sample_rate: 48000,
        audio_layout: AudioLayout::Mono,
    }
}

fn comp() -> ComponentIdentity {
    ComponentIdentity {
        sha256: "ab".repeat(32),
        bytes: "1".into(),
    }
}

fn v1_fixture(store: &Store, output: &Path, creator: &str) -> (MediaJobV1, AcceptedMediaPayload) {
    let (project, seq, hdr) = seed_project(store, creator);
    let c = comp();
    let tools = MediaTools {
        ffmpeg: c.clone(),
        ffprobe: c,
        filters: media::FILTERS.iter().map(|v| (*v).into()).collect(),
        encoders: media::ENCODERS.iter().map(|v| (*v).into()).collect(),
        muxers: media::MUXERS.iter().map(|v| (*v).into()).collect(),
    };
    let capture = Capture {
        project_id: project,
        project_revision: Revision(1),
        sequence_id: seq.clone(),
        range: TimeRange {
            start: Rational::ZERO,
            end: Rational::new(1, 1).unwrap(),
        },
        settings: base_settings(),
        header_sha256: hash(&hdr),
        header_bytes: hdr.len(),
        facts: vec![RawFact {
            id: seq,
            sha256: hash(ENTITY),
            bytes: ENTITY.len(),
        }],
        clips: Vec::new(),
        output: OutputIntent {
            container: Container::Matroska,
            video_codec: VideoCodec::Ffv1,
            audio_codec: AudioCodec::PcmS16le,
            audio: AudioIntent::Silence,
            destination: Destination::Download,
        },
    };
    let plan = media::compile(
        capture,
        tools,
        store.root_id(),
        creator,
        &"ee".repeat(32),
        &Uuid::new_v4().to_string(),
        100,
    )
    .unwrap();
    let payload = AcceptedMediaPayload::from_json(serde_json::to_string(&plan).unwrap()).unwrap();
    let id = Uuid::new_v4().to_string();
    let res = MediaResourceReservation::estimate(&payload).unwrap();
    let out_s = files::path_text(output).unwrap();
    let job: MediaJobV1 = serde_json::from_value(json!({
        "envelope_version": 1, "payload_kind": "media_job_v1", "id": id, "creator": creator,
        "plan_id": plan.id, "plan_hash": plan.hash, "payload_sha256": payload.raw_sha256,
        "revision": "0", "accepted_at": "100", "queue_ticket": format!("{:020}/{id}", 100u64),
        "state": "queued",
        "output": { "artifact_id": MEDIA_OUTPUT_ARTIFACT, "job_id": id, "principal": creator, "output": out_s, "parent": parent_obj(output) },
        "resources": res,
        "stages": [
            { "id": "render", "state": "queued", "invocations": [] },
            { "id": "verify", "state": "queued", "invocations": [] },
            { "id": "publish", "state": "queued", "invocations": [] }
        ],
        "artifact": { "id": MEDIA_OUTPUT_ARTIFACT, "state": "planned", "identity": null, "verification": null },
        "owned_staging": null, "progress": null, "error": null
    })).unwrap();
    (job, payload)
}

fn v2_fixture(store: &Store, output: &Path, creator: &str, profile: Option<String>) -> V2Bundle {
    let (project, seq, hdr) = seed_project(store, creator);
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1, 1).unwrap(),
    };
    let request: RenderContractV2 = serde_json::from_value(json!({
        "contract_kind": "media_v2", "sequence_id": seq, "revision": Revision(1), "range": range,
        "output": { "container": "matroska", "video_codec": "ffv1", "audio_codec": "pcm_s16le", "destination": { "kind": "download" } }
    })).unwrap();
    let c = comp();
    let plan = MediaPlanV2::compile(
        &request,
        MixedCapture {
            project_id: project.clone(),
            project_revision: Revision(1),
            sequence_id: seq.clone(),
            range,
            settings: base_settings(),
            header_sha256: hash(&hdr),
            header_bytes: hdr.len(),
            facts: vec![RawFact {
                id: seq,
                sha256: hash(ENTITY),
                bytes: ENTITY.len(),
            }],
            tracks: Vec::new(),
            composition: None,
        },
        Vec::new(),
        MixedTools {
            ffmpeg: c.clone(),
            ffprobe: c,
            profile_sha256: "cd".repeat(32),
        },
        MixedReview {
            root_id: store.root_id(),
            application_build: &"ef".repeat(32),
            principal: creator,
            id: &Uuid::new_v4().to_string(),
            now: 100,
        },
    )
    .unwrap();
    let id = Uuid::new_v4().to_string();
    let raw_plan = serde_json::to_string(&plan).unwrap();
    let raw_sha = hash(raw_plan.as_bytes());
    let originals = MixedOriginalBindings {
        schema_version: 2,
        job_id: id.clone(),
        root_id: store.root_id().into(),
        principal: creator.into(),
        raw_plan_sha256: raw_sha.clone(),
        plan_hash: plan.hash.clone(),
        sources: Vec::new(),
    };
    let bind_sha = originals.digest().unwrap();
    let out_s = files::path_text(output).unwrap();
    let payload: AcceptedMixedPayload = serde_json::from_value(json!({
        "schema_version": 2, "job_id": id, "root_id": store.root_id(), "principal": creator,
        "raw_plan": raw_plan, "raw_plan_sha256": raw_sha, "plan_hash": plan.hash,
        "original_bindings_sha256": bind_sha
    }))
    .unwrap();
    let authority: MixedExecutionAuthority = serde_json::from_value(json!({
        "schema_version": 2, "job_id": id, "root_id": store.root_id(), "principal": creator,
        "profile": profile, "plan_hash": plan.hash, "raw_plan_sha256": raw_sha,
        "original_bindings_sha256": bind_sha, "output": out_s, "output_parent": parent_obj(output)
    }))
    .unwrap();
    let job: MediaJobV2 = serde_json::from_value(json!({
        "envelope_version": 2, "payload_kind": "media_job_v2", "id": id, "creator": creator,
        "plan_id": plan.id, "state": "queued", "accepted_at": "100",
        "queue_ticket": format!("{:020}/{id}", 100u64), "revision": "0", "output": out_s,
        "raw_plan_sha256": raw_sha, "plan_hash": plan.hash, "original_bindings_sha256": bind_sha,
        "reservation": {
            "schema_version": 2, "decoded_output_bytes": plan.payload.resources.decoded_output_bytes,
            "retained_buffer_bytes": "1024", "source_count": 0
        },
        "owned_staging": null, "artifact": null, "error": null
    })).unwrap();
    V2Bundle {
        job,
        payload,
        originals,
        authority,
        project,
    }
}

fn v2_to_verifying(store: &Store, id: &str, output: &Path, check_bad_ws: bool) -> PathBuf {
    let parent = output.parent().unwrap();
    store
        .advance_mixed_job(id, MediaJobState::Preparing, None)
        .unwrap();
    if check_bad_ws {
        assert_eq!(
            store
                .journal_mixed_workspace(id, &parent.join("wrong-name"))
                .unwrap_err()
                .code,
            "PERMISSION_DENIED"
        );
        let nested = parent.join("nested").join(format!(".numera-job-{id}"));
        assert_eq!(
            store.journal_mixed_workspace(id, &nested).unwrap_err().code,
            "PERMISSION_DENIED"
        );
    }
    let ws = parent.join(format!(".numera-job-{id}"));
    store.journal_mixed_workspace(id, &ws).unwrap();
    store
        .advance_mixed_job(id, MediaJobState::Running, None)
        .unwrap();
    store
        .advance_mixed_job(id, MediaJobState::Verifying, None)
        .unwrap();
    ws
}

#[test]
fn v1_floor_proof_paths_and_queue_helpers_cover_validation_edges() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.require_media_floor().unwrap_err().code,
        "STORE_VERSION_UNSUPPORTED"
    );
    assert_eq!(
        store.require_mixed_media_floor().unwrap_err().code,
        "STORE_VERSION_UNSUPPORTED"
    );
    assert!(store.require_media_space(dir.path(), 1).is_ok());
    assert_eq!(
        store
            .require_media_space(dir.path(), u64::MAX)
            .unwrap_err()
            .code,
        "SCRATCH_EXHAUSTED"
    );

    set_floor(&store, MEDIA_V1_CAPABILITIES);
    assert!(store.require_media_floor().is_ok());
    assert_eq!(
        store.require_mixed_media_floor().unwrap_err().code,
        "STORE_VERSION_UNSUPPORTED"
    );
    write_kv(&store, "meta/pending-promotion", b"1");
    assert_eq!(store.require_media_floor().unwrap_err().code, "OWNER_BUSY");
    let tx = store.db.begin_control_write().unwrap();
    tx.open_table(RECORDS)
        .unwrap()
        .remove("meta/pending-promotion")
        .unwrap();
    tx.commit().unwrap();

    let staging = dir.path().join(".numera-job-stage");
    let proof_ok = staging.join(format!(".numera-proof-{}", Uuid::new_v4()));
    assert!(valid_publication_proof_path(&proof_ok, &staging));
    assert!(!valid_publication_proof_path(
        &staging.join(".numera-proof-bad"),
        &staging
    ));
    assert!(!valid_publication_proof_path(
        &dir.path().join(proof_ok.file_name().unwrap()),
        &staging
    ));

    let read = store.db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    assert!(validate_queue_identity(&table, "missing", "t", true, 1).is_ok());
    assert_eq!(
        validate_queue_identity(&table, "missing", "t", false, 1)
            .unwrap_err()
            .code,
        "INVALID_RECORD"
    );
    assert!(require_media_floor(&table, MediaFloor::V1).is_ok());
    assert_eq!(
        reserve_queue_room(&table, domain::MAX_QUEUE + 1, 0)
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(
        reserve_queue_room(&table, 1, domain::MEDIA_RESERVATION_POOL_BYTES + 1)
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    let pending = pending_media_cancellations(&table).unwrap();
    assert_eq!((pending.receipts, pending.records), (0, 0));
}

#[test]
fn v1_media_lifecycle_covers_accept_inspect_update_cancel_fence_and_publish() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    set_floor(&store, MEDIA_V1_CAPABILITIES);
    let output = files::output_path(&dir.path().join("out-v1.mkv")).unwrap();
    let (job, payload) = v1_fixture(&store, &output, "alice");
    let scope = store.issue_scope("alice", 100).unwrap();
    let submit = req(
        &scope,
        "jobs.submit",
        json!({"media_plan_json": payload.media_plan_json}),
        "v1-submit",
    );
    let auth = ExecutionAuthorization {
        principal: "alice".into(),
        profile: None,
        revision: 0,
    };
    let (tok, cancelled) = (CancellationToken::new(), CancellationToken::new());
    cancelled.cancel();
    let acc_v1 = |r: &Request, t: &CancellationToken, now| {
        store.accept_media_with_clock(r, &job, &payload, &auth, t, || Ok(now))
    };
    assert_eq!(err_code(acc_v1(&submit, &cancelled, 101)), "CANCELLED");
    assert_eq!(
        acc_v1(&submit, &tok, 101).unwrap().result.as_ref().unwrap()["state"],
        "queued"
    );
    assert!(store.execution_is_queued(&job.id).unwrap());
    assert!(store.media_execution_allowed(&job.id).is_ok());
    assert_eq!(store.accepted_media_payload(&job.id).unwrap(), payload);
    assert!(store.execution_ids_after(None).unwrap().contains(&job.id));
    let mut visited = Vec::new();
    store
        .visit_executions(|item| {
            visited.push(item.id().to_owned());
            Ok(())
        })
        .unwrap();
    assert!(visited.contains(&job.id));
    assert_eq!(store.inspect_execution(&job.id).unwrap().id(), job.id);

    let dup = req(
        &scope,
        "jobs.submit",
        json!({"media_plan_json": payload.media_plan_json}),
        "v1-dup",
    );
    assert_eq!(err_code(acc_v1(&dup, &tok, 102)), "OBJECT_CONFLICT");
    assert_eq!(
        err_code(store.update_media_job(&job.id, |c| {
            c.creator = "mallory".into();
            Ok(())
        })),
        "INVALID_JOB_TRANSITION"
    );

    let staging = output
        .parent()
        .unwrap()
        .join(format!(".numera-job-{}", job.id));
    let updated = store
        .update_media_job(&job.id, |c| {
            c.state = MediaJobState::Verifying;
            c.stages[0].state = MediaJobState::Succeeded;
            c.stages[1].state = MediaJobState::Verifying;
            c.owned_staging = Some(StagingIntent {
                job_id: job.id.clone(),
                directory: files::path_text(&staging).unwrap(),
                payload: files::path_text(&staging.join("payload.mkv")).unwrap(),
            });
            Ok(())
        })
        .unwrap();
    assert_eq!(updated.state, MediaJobState::Verifying);
    assert!(!store.execution_is_queued(&job.id).unwrap());

    let p = pub_rec(
        &job.id,
        &staging,
        &output,
        "128",
        &"cc".repeat(32),
        "verified-ok",
    );
    let tx = store.db.begin_write().unwrap();
    {
        assert!(
            publication_fence(&mut tx.open_table(RECORDS).unwrap(), store.root_id(), &p).unwrap()
        );
    }
    tx.commit().unwrap();
    let late = req(&scope, "jobs.cancel", json!({"id": job.id}), "v1-late");
    assert_eq!(
        store
            .cancel_media_with_clock("alice", &late, &job.id, || Ok(103))
            .unwrap_err()
            .code,
        "CANCELLATION_TOO_LATE"
    );
    assert_eq!(
        store
            .media_published(&job.id, p.identity.clone(), "wrong".into())
            .unwrap_err()
            .code,
        "VERIFICATION_FAILED"
    );
    let done = store
        .media_published(&job.id, p.identity, "verified-ok".into())
        .unwrap();
    assert_eq!(
        (done.state, done.artifact.state),
        (MediaJobState::Succeeded, MediaArtifactState::Published)
    );
    assert_eq!(
        store
            .update_media_job(&job.id, |_| Ok(()))
            .unwrap_err()
            .code,
        "INVALID_JOB_TRANSITION"
    );

    let out2 = files::output_path(&dir.path().join("out-v1-b.mkv")).unwrap();
    let (j2, p2) = v1_fixture(&store, &out2, "alice");
    let s2 = req(
        &scope,
        "jobs.submit",
        json!({"media_plan_json": p2.media_plan_json}),
        "v1-s2",
    );
    store
        .accept_media_with_clock(&s2, &j2, &p2, &auth, &tok, || Ok(104))
        .unwrap();
    let c2 = req(&scope, "jobs.cancel", json!({"id": j2.id}), "v1-c2");
    assert_eq!(
        store
            .cancel_media_with_clock("alice", &c2, &j2.id, || Ok(105))
            .unwrap()
            .result
            .unwrap()["state"],
        "cancelled"
    );
    let expired_scope = store.issue_scope("alice", 9_999_990).unwrap();
    let expired_submit = req(
        &expired_scope,
        "jobs.submit",
        json!({"media_plan_json": payload.media_plan_json}),
        "v1-submit-expired",
    );
    assert_eq!(
        err_code(acc_v1(&expired_submit, &tok, 9_999_999)),
        "PLAN_EXPIRED"
    );
}

#[test]
fn v2_mixed_lifecycle_covers_profile_authority_workspace_advance_cancel_fence_and_publish() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    set_floor(&store, &MEDIA_V2_CAPABILITIES);
    let output = files::output_path(&dir.path().join("out-v2.mkv")).unwrap();
    let prof_name = "ops-prof".to_owned();
    let b = v2_fixture(&store, &output, "alice", Some(prof_name.clone()));
    let root = files::path_text(output.parent().unwrap()).unwrap();
    let mut prof: AccessProfile = serde_json::from_value(json!({
        "schema_version": 1, "id": Uuid::new_v4().to_string(), "name": prof_name,
        "principal": "alice", "revision": 1, "enabled": true, "client_sessions": false,
        "mode": "operate", "owned_object_access": true,
        "allowed_command_ids": ["jobs.submit"],
        "object_grants": [{ "kind": "project", "id": b.project, "actions": ["read"] }],
        "read_roots": [root], "write_roots": [root]
    }))
    .unwrap();
    write_kv(
        &store,
        &format!("profile/{prof_name}"),
        &encode(&prof).unwrap(),
    );

    let scope = store.issue_scope("alice", 100).unwrap();
    let submit = req(
        &scope,
        "jobs.submit",
        json!({"media_plan_json": b.payload.raw_plan}),
        "v2-submit",
    );
    let bad = req(
        &scope,
        "jobs.submit",
        json!({"media_plan_json": "{}"}),
        "v2-bad",
    );
    let acc_v2 = |r: &Request, now| store.accept_mixed_with_clock("alice", r, b.acc(), || Ok(now));
    assert_eq!(err_code(acc_v2(&bad, 101)), "PERMISSION_DENIED");
    assert_eq!(
        acc_v2(&submit, 101).unwrap().result.as_ref().unwrap()["state"],
        "queued"
    );
    assert!(store.require_mixed_media_floor().is_ok());
    assert_eq!(
        store.inspect_mixed_execution(&b.job.id).unwrap().job.id,
        b.job.id
    );
    assert_eq!(
        store.allow_mixed_execution(&b.job.id).unwrap().job.id,
        b.job.id
    );
    assert_eq!(
        store
            .advance_mixed_job(&b.job.id, MediaJobState::Verifying, None)
            .unwrap_err()
            .code,
        "STALE_JOB_STATE"
    );

    let ws = v2_to_verifying(&store, &b.job.id, &output, true);
    prof.enabled = false;
    write_kv(
        &store,
        &format!("profile/{prof_name}"),
        &encode(&prof).unwrap(),
    );
    assert_eq!(
        match store.allow_mixed_execution(&b.job.id) {
            Err(e) => e.code,
            Ok(_) => panic!("expected PERMISSION_DENIED"),
        },
        "PERMISSION_DENIED"
    );
    prof.enabled = true;
    write_kv(
        &store,
        &format!("profile/{prof_name}"),
        &encode(&prof).unwrap(),
    );

    let p = pub_rec(&b.job.id, &ws, &output, "256", &"dd".repeat(32), "v2-ok");
    store.fence_mixed_publication(&p).unwrap();
    let late = req(&scope, "jobs.cancel", json!({"id": b.job.id}), "v2-late");
    assert_eq!(
        store
            .cancel_mixed_with_clock("alice", &late, &b.job.id, || Ok(105))
            .unwrap_err()
            .code,
        "CANCELLATION_TOO_LATE"
    );
    assert!(store.fence_mixed_publication(&p).is_err());
    let marked = store
        .advance_mixed_job(
            &b.job.id,
            MediaJobState::Publishing,
            Some(DomainError::new("PROCESS_WAIT_FAILED", "join")),
        )
        .unwrap();
    assert_eq!(
        marked.error.as_ref().unwrap().code,
        "TREE_SETTLEMENT_UNCERTAIN"
    );
    assert_eq!(
        store
            .complete_mixed_publication(&b.job.id, p.identity, "v2-ok")
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );

    let out2 = files::output_path(&dir.path().join("out-v2-b.mkv")).unwrap();
    let b2 = v2_fixture(&store, &out2, "alice", None);
    let s2 = req(
        &scope,
        "jobs.submit",
        json!({"media_plan_json": b2.payload.raw_plan}),
        "v2-s2",
    );
    store
        .accept_mixed_with_clock("alice", &s2, b2.acc(), || Ok(106))
        .unwrap();
    let ws2 = v2_to_verifying(&store, &b2.job.id, &out2, false);
    let p2 = pub_rec(&b2.job.id, &ws2, &out2, "512", &"ee".repeat(32), "ok-2");
    store.fence_mixed_publication(&p2).unwrap();
    let done = store
        .complete_mixed_publication(&b2.job.id, p2.identity.clone(), "ok-2")
        .unwrap();
    assert_eq!(
        (done.state, done.artifact),
        (MediaJobState::Succeeded, Some(p2.identity))
    );

    let out3 = files::output_path(&dir.path().join("out-v2-c.mkv")).unwrap();
    let b3 = v2_fixture(&store, &out3, "alice", None);
    let s3 = req(
        &scope,
        "jobs.submit",
        json!({"media_plan_json": b3.payload.raw_plan}),
        "v2-s3",
    );
    store
        .accept_mixed_with_clock("alice", &s3, b3.acc(), || Ok(107))
        .unwrap();
    let c3 = req(&scope, "jobs.cancel", json!({"id": b3.job.id}), "v2-c3");
    assert_eq!(
        store
            .cancel_mixed_with_clock("alice", &c3, &b3.job.id, || Ok(108))
            .unwrap()
            .result
            .unwrap()["state"],
        "cancelled"
    );
    let expired_scope = store.issue_scope("alice", 9_999_990).unwrap();
    let expired_submit = req(
        &expired_scope,
        "jobs.submit",
        json!({"media_plan_json": b.payload.raw_plan}),
        "v2-submit-expired",
    );
    assert_eq!(err_code(acc_v2(&expired_submit, 9_999_999)), "PLAN_EXPIRED");
}
