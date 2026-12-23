//! Validate accepted MediaV1 snapshots using real redb readers and writers.
use super::*;
use crate::{RECORDS, Store, encode, media_execution::Records};
use nw_domain::{
    commands::{Request, Response},
    media::{
        self, AudioCodec, AudioIntent, AudioLayout, Capture, ComponentIdentity, Container,
        Destination, MediaSettings, MediaTools, OutputIntent, RawFact, VideoCodec,
    },
    media_execution::{
        AcceptedMediaPayload, MEDIA_PUBLISH_STAGE, MEDIA_RENDER_STAGE, MEDIA_VERIFY_STAGE,
        MediaArtifact, MediaJobKind, MediaOutputClaim, MediaResourceReservation, MediaStage,
    },
    projects::{EntityId, ProjectId, Revision},
    records::{FileIdentity, StagingIntent},
    time::{Rational, TimeRange},
};
use nw_platform::files;
use redb::ReadableTableMetadata;
use serde_json::json;

mod media_v2;

const HEADER: &[u8] = b"media-header";
const ENTITY: &[u8] = b"media-sequence";

fn accepted_gap_fixture(
    store: &Store,
    output: &std::path::Path,
) -> (MediaJobV1, AcceptedMediaPayload) {
    let project = ProjectId::parse(uuid::Uuid::new_v4().to_string()).unwrap();
    let sequence = EntityId::parse(uuid::Uuid::new_v4().to_string()).unwrap();
    let component = ComponentIdentity {
        sha256: "ab".repeat(32),
        bytes: "1".into(),
    };
    let tools = MediaTools {
        ffmpeg: component.clone(),
        ffprobe: component,
        filters: media::FILTERS.iter().map(|value| (*value).into()).collect(),
        encoders: media::ENCODERS
            .iter()
            .map(|value| (*value).into())
            .collect(),
        muxers: media::MUXERS.iter().map(|value| (*value).into()).collect(),
    };
    let capture = Capture {
        project_id: project,
        project_revision: Revision(1),
        sequence_id: sequence.clone(),
        range: TimeRange {
            start: Rational::ZERO,
            end: Rational::new(1, 1).unwrap(),
        },
        settings: MediaSettings {
            width: 16,
            height: 16,
            frame_rate: Rational::new(25, 1).unwrap(),
            sample_rate: 48000,
            audio_layout: AudioLayout::Mono,
        },
        header_sha256: nw_domain::projects::hash(HEADER),
        header_bytes: HEADER.len(),
        facts: vec![RawFact {
            id: sequence,
            sha256: nw_domain::projects::hash(ENTITY),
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
    let creator = "continuity-owner";
    let now = 100u64;
    let plan = media::compile(
        capture,
        tools,
        store.root_id(),
        creator,
        &"ee".repeat(32),
        &uuid::Uuid::new_v4().to_string(),
        now,
    )
    .unwrap();
    let payload = AcceptedMediaPayload::from_json(serde_json::to_string(&plan).unwrap()).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let job = MediaJobV1 {
        envelope_version: 1,
        payload_kind: MediaJobKind::MediaJobV1,
        id: id.clone(),
        creator: creator.into(),
        plan_id: plan.id,
        plan_hash: plan.hash,
        payload_sha256: payload.raw_sha256.clone(),
        revision: "0".into(),
        accepted_at: now.to_string(),
        queue_ticket: format!("{now:020}/{id}"),
        state: MediaJobState::Queued,
        output: MediaOutputClaim {
            artifact_id: MEDIA_OUTPUT_ARTIFACT.into(),
            job_id: id,
            principal: creator.into(),
            output: files::path_text(output).unwrap(),
            parent: files::DirectoryStamp::capture_resolved(output.parent().unwrap())
                .unwrap()
                .object_identity()
                .unwrap(),
        },
        resources: MediaResourceReservation::estimate(&payload).unwrap(),
        stages: [MEDIA_RENDER_STAGE, MEDIA_VERIFY_STAGE, MEDIA_PUBLISH_STAGE]
            .map(|id| MediaStage {
                id: id.into(),
                state: MediaJobState::Queued,
                invocations: Vec::new(),
            })
            .to_vec(),
        artifact: MediaArtifact {
            id: MEDIA_OUTPUT_ARTIFACT.into(),
            state: MediaArtifactState::Planned,
            identity: None,
            verification: None,
        },
        owned_staging: None,
        progress: None,
        error: None,
    };
    job.validate_payload(&payload).unwrap();
    (job, payload)
}

fn seed_accepted_snapshot(store: &Store, job: &MediaJobV1, accepted: &AcceptedMediaPayload) {
    let auth = ExecutionAuthorization {
        principal: job.creator.clone(),
        profile: None,
        revision: 0,
    };
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for (key, bytes) in [
            (format!("job/{}", job.id), encode(job).unwrap()),
            (format!("job-payload/{}", job.id), encode(accepted).unwrap()),
            (format!("job-auth/{}", job.id), encode(&auth).unwrap()),
            (
                format!("plan/{}", job.plan_id),
                accepted.media_plan_json.as_bytes().to_vec(),
            ),
            (
                format!("job-queue/{}", job.id),
                encode(&json!({
                    "schema_version":1,"job_id":job.id,"ticket":job.queue_ticket,
                }))
                .unwrap(),
            ),
        ] {
            table.insert(key.as_str(), bytes.as_slice()).unwrap();
        }
    }
    write.commit().unwrap();
}

pub(crate) fn exercise_media_v1_continuity() {
    let data = tempfile::tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    let path = files::output_path(&data.path().join("output.mkv")).unwrap();
    let (job, accepted) = accepted_gap_fixture(&store, &path);
    seed_accepted_snapshot(&store, &job, &accepted);
    let id = job.id.as_str();
    let queue = format!("job-queue/{id}");
    let before_read = store.db.begin_read().unwrap();
    let before = before_read.open_table(RECORDS).unwrap();
    validate_job(&before, id).unwrap();

    let active = store
        .update_media_job(id, |job| {
            job.state = MediaJobState::Preparing;
            job.stages[0].state = MediaJobState::Preparing;
            Ok(())
        })
        .unwrap();
    let active_read = store.db.begin_read().unwrap();
    let active_table = active_read.open_table(RECORDS).unwrap();
    assert!(
        validate_job_transition(
            &before,
            &active_table,
            id,
            &encode(&job).unwrap(),
            &encode(&active).unwrap()
        )
        .unwrap()
    );
    assert_eq!(
        before.get(queue.as_str()).unwrap().unwrap().value(),
        active_table.get(queue.as_str()).unwrap().unwrap().value()
    );
    assert!(validate_queue_removal(&before, &active_table, id).is_err());
    drop(active_table);
    drop(active_read);

    let write = store.db.begin_control_write().unwrap();
    let queue_bytes = {
        let mut table = write.open_table(RECORDS).unwrap();
        let removed = table.remove(queue.as_str()).unwrap().unwrap();
        removed.value().to_vec()
    };
    write.commit().unwrap();
    let missing_read = store.db.begin_read().unwrap();
    let missing = missing_read.open_table(RECORDS).unwrap();
    assert!(validate_job(&missing, id).is_err());
    assert!(validate_queue_removal(&before, &missing, id).is_err());
    drop(missing);
    drop(missing_read);
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        table
            .insert(queue.as_str(), queue_bytes.as_slice())
            .unwrap();
    }
    write.commit().unwrap();
    let cancelled = store
        .update_media_job(id, |job| {
            job.state = MediaJobState::Cancelled;
            Ok(())
        })
        .unwrap();
    let terminal_read = store.db.begin_read().unwrap();
    let terminal = terminal_read.open_table(RECORDS).unwrap();
    assert!(terminal.get(queue.as_str()).unwrap().is_none());
    assert!(
        validate_job_transition(
            &before,
            &terminal,
            id,
            &encode(&job).unwrap(),
            &encode(&cancelled).unwrap()
        )
        .unwrap()
    );
    validate_queue_removal(&before, &terminal, id).unwrap();
    assert!(
        validate_job_transition(&before, &terminal, id, &encode(&job).unwrap(), br#"{}"#).is_err()
    );
    assert!(validate_queue_removal(&terminal, &terminal, id).is_err());
    drop(terminal);
    drop(terminal_read);

    reject_publication_regression();

    // Direct cancellation shares the same terminal queue invariant from a queued row.
    let (queued, accepted) = accepted_gap_fixture(&store, &path);
    seed_accepted_snapshot(&store, &queued, &accepted);
    let queued_read = store.db.begin_read().unwrap();
    let queued_before = queued_read.open_table(RECORDS).unwrap();
    let mut request = Request::query("jobs.cancel", json!({"id":queued.id}));
    request.replay_scope = Some(store.issue_scope(&queued.creator, 101).unwrap());
    request.idempotency_key = Some("v1-continuity-cancellation".into());
    let response = store
        .cancel_media_with_clock(&queued.creator, &request, &queued.id, || Ok(102))
        .unwrap();
    assert_eq!(response.result.unwrap()["state"], "cancelled");
    let ended_read = store.db.begin_read().unwrap();
    let ended = ended_read.open_table(RECORDS).unwrap();
    validate_queue_removal(&queued_before, &ended, &queued.id).unwrap();
    reject_cancel_regression(&store, &path);
    exercise_cancel_capacity();
    media_v2::exercise_cancel_capacity();
}

fn seed_media_project(table: &mut Records<'_>, plan: &media::MediaPlanV1) {
    let caps = encode(&nw_domain::maintenance::promotion::MEDIA_V1_CAPABILITIES).unwrap();
    table.insert("meta/schema", b"3".as_slice()).unwrap();
    table
        .insert("meta/required-capabilities", caps.as_slice())
        .unwrap();
    let project = &plan.payload.capture.project_id;
    let sequence = &plan.payload.capture.sequence_id;
    table
        .insert(format!("project/{project}").as_str(), HEADER)
        .unwrap();
    table
        .insert(
            format!("project-entity/{project}/{sequence}").as_str(),
            ENTITY,
        )
        .unwrap();
}

fn reject_publication_regression() {
    let data = tempfile::tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    let output = files::output_path(&data.path().join("publish.mkv")).unwrap();
    let (job, accepted) = accepted_gap_fixture(&store, &output);
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        seed_media_project(&mut table, &accepted.plan().unwrap());
    }
    write.commit().unwrap();
    let authorization = ExecutionAuthorization {
        principal: job.creator.clone(),
        profile: None,
        revision: 0,
    };
    let mut request = Request::query(
        "jobs.submit",
        json!({"media_plan_json": &accepted.media_plan_json}),
    );
    request.replay_scope = Some(store.issue_scope(&job.creator, 100).unwrap());
    request.idempotency_key = Some("restore-v1-publication".into());
    store
        .accept_media_with_clock(
            &request,
            &job,
            &accepted,
            &authorization,
            &tokio_util::sync::CancellationToken::new(),
            || Ok(101),
        )
        .unwrap();

    let id = job.id.as_str();
    let output_parent = output.parent().unwrap();
    let staging = output_parent.join(format!(".numera-job-{id}"));
    let verifying = store
        .update_media_job(id, |current| {
            current.state = MediaJobState::Verifying;
            current.artifact.state = MediaArtifactState::Staged;
            current.stages[0].state = MediaJobState::Succeeded;
            current.stages[1].state = MediaJobState::Verifying;
            current.owned_staging = Some(StagingIntent {
                job_id: id.into(),
                directory: files::path_text(&staging)?,
                payload: files::path_text(&staging.join("payload.mkv"))?,
            });
            Ok(())
        })
        .unwrap();
    let verification_read = store.db.begin_read().unwrap();
    let verification = verification_read.open_table(RECORDS).unwrap();
    validate_job(&verification, id).unwrap();

    let fence_key = publication_key(id);
    let publication = Publication {
        read_purpose_version: 1,
        job_id: id.into(),
        proof: files::path_text(&staging.join(format!(".numera-proof-{id}"))).unwrap(),
        output: job.output.output.clone(),
        identity: FileIdentity {
            path: job.output.output,
            bytes: "1".into(),
            sha256: "56".repeat(32),
        },
        verified: "fixture verification".into(),
        published: false,
    };
    store.publication_fence(&publication).unwrap();
    let fenced_read = store.db.begin_read().unwrap();
    let fenced = fenced_read.open_table(RECORDS).unwrap();
    let publishing = accepted_job(&fenced, id).unwrap();
    assert_eq!(publishing.state, MediaJobState::Publishing);
    assert!(
        validate_job_transition(
            &verification,
            &fenced,
            id,
            &encode(&verifying).unwrap(),
            &encode(&publishing).unwrap(),
        )
        .unwrap()
    );

    // Startup reconciliation retains the unpublished fence on an interrupted job.
    let interrupted = store
        .update_media_job(id, |current| {
            current.state = MediaJobState::Interrupted;
            Ok(())
        })
        .unwrap();
    let recovered_read = store.db.begin_read().unwrap();
    let recovered = recovered_read.open_table(RECORDS).unwrap();
    validate_job(&recovered, id).unwrap();
    validate_publication(&recovered, &fence_key, &publication).unwrap();
    assert!(validate_publication(&recovered, &format!("publication/{id}"), &publication).is_err());
    let mut bad_proof = publication.clone();
    bad_proof.proof = files::path_text(&staging.join("retained-proof")).unwrap();
    assert!(validate_publication(&recovered, &fence_key, &bad_proof).is_err());
    bad_proof.proof = files::path_text(&output_parent.join(format!(".numera-proof-{id}"))).unwrap();
    assert!(validate_publication(&recovered, &fence_key, &bad_proof).is_err());

    // Roll back to the actual earlier snapshot while keeping a newer revision.
    let mut regressed = verifying;
    regressed.revision = (domain::exact(&interrupted.revision).unwrap() + 1).to_string();
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        assert!(table.remove(fence_key.as_str()).unwrap().is_some());
        table
            .insert(
                job_key(id).unwrap().as_str(),
                encode(&regressed).unwrap().as_slice(),
            )
            .unwrap();
        let queue_key = format!("job-queue/{id}");
        let prior_queue = verification.get(queue_key.as_str()).unwrap().unwrap();
        table
            .insert(queue_key.as_str(), prior_queue.value())
            .unwrap();
    }
    write.commit().unwrap();
    let restored_read = store.db.begin_read().unwrap();
    let restored = restored_read.open_table(RECORDS).unwrap();
    validate_job(&restored, id).unwrap();
    let refused = validate_job_transition(
        &fenced,
        &restored,
        id,
        &encode(&publishing).unwrap(),
        &encode(&regressed).unwrap(),
    )
    .unwrap_err();
    assert_eq!(refused.code, "RESTORATION_REFUSED");
    assert_eq!(
        refused.message,
        "Restored MediaV1 job changed its acceptance or regressed"
    );
}

fn reject_cancel_regression(store: &Store, output: &std::path::Path) {
    let (queued, accepted) = accepted_gap_fixture(store, output);
    seed_accepted_snapshot(store, &queued, &accepted);
    store
        .update_media_job(&queued.id, |job| {
            job.state = MediaJobState::Preparing;
            Ok(())
        })
        .unwrap();
    let mut request = Request::query("jobs.cancel", json!({"id":queued.id}));
    request.replay_scope = Some(store.issue_scope(&queued.creator, 103).unwrap());
    request.idempotency_key = Some("restore-v1-cancelling".into());
    let response = store
        .cancel_media_with_clock(&queued.creator, &request, &queued.id, || Ok(104))
        .unwrap();
    assert_eq!(response.result.unwrap()["state"], "cancelling");
    let old_read = store.db.begin_read().unwrap();
    let old_table = old_read.open_table(RECORDS).unwrap();
    let old = accepted_job(&old_table, &queued.id).unwrap();
    let mut regressed = queued.clone();
    regressed.revision = (domain::exact(&old.revision).unwrap() + 1).to_string();
    seed_accepted_snapshot(store, &regressed, &accepted);
    let read = store.db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    let marker = format!("cancel/{}", old.id);
    let before_marker = old_table.get(marker.as_str()).unwrap().unwrap();
    let after_marker = table.get(marker.as_str()).unwrap().unwrap();
    assert_eq!(before_marker.value(), after_marker.value());
    assert_eq!(
        validate_job_transition(
            &old_table,
            &table,
            &old.id,
            &encode(&old).unwrap(),
            &encode(&regressed).unwrap()
        )
        .unwrap_err()
        .code,
        "RESTORATION_REFUSED"
    );
}

fn exercise_cancel_capacity() {
    let data = tempfile::tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    let output = files::output_path(&data.path().join("quota.mkv")).unwrap();
    let (job, accepted) = accepted_gap_fixture(&store, &output);
    let plan = accepted.plan().unwrap();
    let authorization = ExecutionAuthorization {
        principal: job.creator.clone(),
        profile: None,
        revision: 0,
    };
    let scope = store.issue_scope(&job.creator, 100).unwrap();
    let command = |id: &str, input: serde_json::Value, key: &str| {
        let mut request = Request::query(id, input);
        request.replay_scope = Some(scope.clone());
        request.idempotency_key = Some(key.into());
        request
    };
    let submit = command(
        "jobs.submit",
        json!({"media_plan_json": &accepted.media_plan_json}),
        "quota-submit",
    );
    let cancel = command("jobs.cancel", json!({"id":job.id}), "quota-cancel");
    let ordinary = command(
        "assets.register",
        json!({"path":"quota-control"}),
        "quota-ordinary",
    );
    let write = store.db.begin_control_write().unwrap();
    let history_key = format!("receipt/{:064x}", 9_999);
    {
        let mut table = write.open_table(RECORDS).unwrap();
        seed_media_project(&mut table, &plan);
        let mut response = Response::success("historical", json!({"job_id":"historical"}));
        response.receipt_id = Some(uuid::Uuid::new_v4().to_string());
        let receipt = encode(&crate::Receipt {
            digest: "ab".repeat(32),
            response,
            expires_at: 1000,
        })
        .unwrap();
        for index in 1..=9_999 {
            table
                .insert(format!("receipt/{index:064x}").as_str(), receipt.as_slice())
                .unwrap();
        }
    }
    write.commit().unwrap();

    let rejected = store
        .accept_media_with_clock(
            &submit,
            &job,
            &accepted,
            &authorization,
            &tokio_util::sync::CancellationToken::new(),
            || Ok(101),
        )
        .unwrap_err();
    assert_eq!(rejected.code, "RESOURCE_LIMIT");
    assert_eq!(
        store.inspect_execution(&job.id).unwrap_err().code,
        "OBJECT_NOT_FOUND"
    );
    assert!(store.replay(&job.creator, &submit, 101).unwrap().is_none());
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        assert!(table.remove(history_key.as_str()).unwrap().is_some());
    }
    write.commit().unwrap();

    let submitted = store
        .accept_media_with_clock(
            &submit,
            &job,
            &accepted,
            &authorization,
            &tokio_util::sync::CancellationToken::new(),
            || Ok(102),
        )
        .unwrap();
    assert_eq!(submitted.result.unwrap()["state"], "queued");
    let rejected = store
        .commit(
            &job.creator,
            &ordinary,
            103,
            json!({"asset_id":"quota-control"}),
            &[],
        )
        .unwrap_err();
    assert_eq!(rejected.code, "RESOURCE_LIMIT");
    assert!(rejected.message.contains("Retained receipt/"));
    assert!(
        store
            .replay(&job.creator, &ordinary, 103)
            .unwrap()
            .is_none()
    );
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for index in table.len().unwrap()..48_998 {
            table
                .insert(
                    format!("unit-quota/media-v1-{index}").as_str(),
                    b"null".as_slice(),
                )
                .unwrap();
        }
    }
    write.commit().unwrap();
    let rejected = store.put("unit-quota/last-ordinary", &true).unwrap_err();
    assert_eq!(rejected.code, "RESOURCE_LIMIT");
    store
        .update_media_job(&job.id, |current| {
            current.state = MediaJobState::Preparing;
            Ok(())
        })
        .unwrap();
    let cancelled = store
        .cancel_media_with_clock(&job.creator, &cancel, &job.id, || Ok(104))
        .unwrap();
    assert_eq!(cancelled.result.as_ref().unwrap()["state"], "cancelling");
    assert_eq!(
        store
            .replay(&job.creator, &cancel, 104)
            .unwrap()
            .unwrap()
            .receipt_id,
        cancelled.receipt_id
    );
    let read = store.db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    assert_eq!(table.len().unwrap(), 49_000);
    assert_eq!(
        table
            .get(format!("cancel/{}", job.id).as_str())
            .unwrap()
            .unwrap()
            .value(),
        b"true"
    );
}
