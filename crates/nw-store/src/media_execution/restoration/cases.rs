//! Validate accepted MediaV1 snapshots using real redb readers and writers.
use super::*;
use crate::{RECORDS, Store, encode};
use nw_domain::{
    commands::Request,
    media::{
        self, AudioCodec, AudioIntent, AudioLayout, Capture, ComponentIdentity, Container,
        Destination, MediaSettings, MediaTools, OutputIntent, RawFact, VideoCodec,
    },
    media_execution::{
        AcceptedMediaPayload, MEDIA_PUBLISH_STAGE, MEDIA_RENDER_STAGE, MEDIA_VERIFY_STAGE,
        MediaArtifact, MediaJobKind, MediaOutputClaim, MediaResourceReservation, MediaStage,
    },
    projects::{EntityId, ProjectId, Revision},
    records::FileIdentity,
    time::{Rational, TimeRange},
};
use serde_json::json;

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
        header_sha256: "cd".repeat(32),
        header_bytes: 1,
        facts: vec![RawFact {
            id: sequence,
            sha256: "dc".repeat(32),
            bytes: 1,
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
            output: output.to_str().unwrap().to_owned(),
            parent: nw_platform::files::DirectoryStamp::capture_resolved(output.parent().unwrap())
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
    let path = data.path().join("output.mkv");
    let (job, accepted) = accepted_gap_fixture(&store, &path);
    seed_accepted_snapshot(&store, &job, &accepted);
    let id = job.id.as_str();
    let key = job_key(id).unwrap();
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

    // Startup reconciliation can retain an unpublished fence on an interrupted job.
    let mut interrupted = cancelled;
    interrupted.state = MediaJobState::Interrupted;
    interrupted.artifact.state = MediaArtifactState::Publishing;
    interrupted.revision = "5".into();
    let publication = Publication {
        read_purpose_version: 1,
        job_id: job.id.clone(),
        proof: "retained-proof".into(),
        output: job.output.output.clone(),
        identity: FileIdentity {
            path: job.output.output.clone(),
            bytes: "1".into(),
            sha256: "56".repeat(32),
        },
        verified: "fixture verification".into(),
        published: false,
    };
    interrupted.artifact.identity = Some(publication.identity.clone());
    interrupted.artifact.verification = Some(publication.verified.clone());
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        table
            .insert(key.as_str(), encode(&interrupted).unwrap().as_slice())
            .unwrap();
        table
            .insert(
                publication_key(id).as_str(),
                encode(&publication).unwrap().as_slice(),
            )
            .unwrap();
    }
    write.commit().unwrap();
    let recovered_read = store.db.begin_read().unwrap();
    let recovered = recovered_read.open_table(RECORDS).unwrap();
    validate_job(&recovered, id).unwrap();
    validate_publication(&recovered, &publication_key(id), &publication).unwrap();
    assert!(validate_publication(&recovered, &format!("publication/{id}"), &publication).is_err());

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
}
