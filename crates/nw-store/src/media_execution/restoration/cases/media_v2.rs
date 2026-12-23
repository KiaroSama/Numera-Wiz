//! Exercise accepted MediaV2 cancellation at the retained receipt and record limits.
use super::*;
use crate::media_execution_v2::MixedAcceptance;
use nw_domain::{
    maintenance::media_v2::MEDIA_V2_CAPABILITIES,
    media::{MediaPlanV2, MixedCapture, MixedReview, MixedTools, RenderContractV2},
    media_v2_execution::{
        AcceptedMixedPayload, MediaJobV2, MixedExecutionAuthority, MixedJobKind,
        MixedOriginalBindings, MixedReservation,
    },
};
use tokio_util::sync::CancellationToken;

pub(super) fn exercise_cancel_capacity() {
    let data = tempfile::tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    let output = files::output_path(&data.path().join("mixed-capacity.mkv")).unwrap();
    let output_parent = output.parent().unwrap();
    let (starter, accepted) = accepted_gap_fixture(&store, &output);
    let capture = accepted.plan().unwrap().payload.capture;
    let id = starter.id;
    let principal = starter.creator;
    let project = capture.project_id;
    let sequence = capture.sequence_id;
    let request: RenderContractV2 = serde_json::from_value(json!({
        "contract_kind":"media_v2", "sequence_id":sequence, "revision":capture.project_revision,
        "range":capture.range, "output":{"container":"matroska", "video_codec":"ffv1",
            "audio_codec":"pcm_s16le", "destination":{"kind":"download"}}
    }))
    .unwrap();
    let component = ComponentIdentity {
        sha256: "ab".repeat(32),
        bytes: "1".into(),
    };
    let plan = MediaPlanV2::compile(
        &request,
        MixedCapture {
            project_id: project.clone(),
            project_revision: capture.project_revision,
            sequence_id: sequence.clone(),
            range: capture.range,
            settings: capture.settings,
            header_sha256: capture.header_sha256,
            header_bytes: capture.header_bytes,
            facts: capture.facts,
            tracks: Vec::new(),
            composition: None,
        },
        Vec::new(),
        MixedTools {
            ffmpeg: component.clone(),
            ffprobe: component,
            profile_sha256: "cd".repeat(32),
        },
        MixedReview {
            root_id: store.root_id(),
            application_build: &"ef".repeat(32),
            principal: &principal,
            id: &starter.plan_id,
            now: 100,
        },
    )
    .unwrap();
    let raw_plan = serde_json::to_string(&plan).unwrap();
    let raw_plan_sha256 = nw_domain::projects::hash(raw_plan.as_bytes());
    let originals = MixedOriginalBindings {
        schema_version: 2,
        job_id: id.clone(),
        root_id: store.root_id().into(),
        principal: principal.clone(),
        raw_plan_sha256: raw_plan_sha256.clone(),
        plan_hash: plan.hash.clone(),
        sources: Vec::new(),
    };
    let original_bindings_sha256 = originals.digest().unwrap();
    let payload = AcceptedMixedPayload {
        schema_version: 2,
        job_id: id.clone(),
        root_id: store.root_id().into(),
        principal: principal.clone(),
        raw_plan,
        raw_plan_sha256: raw_plan_sha256.clone(),
        plan_hash: plan.hash.clone(),
        original_bindings_sha256: original_bindings_sha256.clone(),
    };
    let authority = MixedExecutionAuthority {
        schema_version: 2,
        job_id: id.clone(),
        root_id: store.root_id().into(),
        principal: principal.clone(),
        profile: None,
        plan_hash: plan.hash.clone(),
        raw_plan_sha256: raw_plan_sha256.clone(),
        original_bindings_sha256: original_bindings_sha256.clone(),
        output: files::path_text(&output).unwrap(),
        output_parent: files::DirectoryStamp::capture_resolved(output_parent)
            .unwrap()
            .object_identity()
            .unwrap(),
    };
    let job = MediaJobV2 {
        envelope_version: 2,
        payload_kind: MixedJobKind::MediaJobV2,
        id: id.clone(),
        creator: principal.clone(),
        plan_id: plan.id,
        state: MediaJobState::Queued,
        accepted_at: "0".into(),
        queue_ticket: String::new(),
        revision: "0".into(),
        output: authority.output.clone(),
        raw_plan_sha256,
        plan_hash: plan.hash,
        original_bindings_sha256,
        reservation: MixedReservation {
            schema_version: 2,
            decoded_output_bytes: plan.payload.resources.decoded_output_bytes,
            retained_buffer_bytes: "1".into(),
            source_count: 0,
        },
        owned_staging: None,
        artifact: None,
        error: None,
    };
    let scope = store.issue_scope(&principal, 100).unwrap();
    let command = |id: &str, params: serde_json::Value, key: &str| {
        let mut request = Request::query(id, params);
        request.replay_scope = Some(scope.clone());
        request.idempotency_key = Some(key.into());
        request
    };
    let submit = command(
        "jobs.submit",
        json!({"media_plan_json":payload.raw_plan}),
        "v2-submit",
    );
    let cancel = command("jobs.cancel", json!({"id":id}), "v2-cancel");
    let ordinary = command(
        "assets.register",
        json!({"path":"ordinary-v2-control"}),
        "v2-control",
    );
    let history_key = format!("receipt/{:064x}", 9_999);
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        let capabilities = encode(&MEDIA_V2_CAPABILITIES).unwrap();
        table.insert("meta/schema", b"3".as_slice()).unwrap();
        table
            .insert("meta/required-capabilities", capabilities.as_slice())
            .unwrap();
        table
            .insert(format!("project/{project}").as_str(), HEADER)
            .unwrap();
        table
            .insert(
                format!("project-entity/{project}/{sequence}").as_str(),
                ENTITY,
            )
            .unwrap();
        let mut response = Response::success("history", json!({"job_id":"historical"}));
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
    let submit_at = |now| {
        store.accept_mixed_with_clock(
            &principal,
            &submit,
            MixedAcceptance {
                job: &job,
                payload: &payload,
                originals: &originals,
                authority: &authority,
            },
            || Ok(now),
        )
    };
    assert_eq!(submit_at(101).unwrap_err().code, "RESOURCE_LIMIT");
    assert_eq!(
        store.inspect_execution(&id).unwrap_err().code,
        "OBJECT_NOT_FOUND"
    );
    assert!(store.replay(&principal, &submit, 101).unwrap().is_none());
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        assert!(table.remove(history_key.as_str()).unwrap().is_some());
    }
    write.commit().unwrap();
    assert_eq!(submit_at(102).unwrap().result.unwrap()["state"], "queued");
    let refused = store
        .commit(
            &principal,
            &ordinary,
            103,
            json!({"asset_id":"v2-control"}),
            &[],
        )
        .unwrap_err();
    assert_eq!(refused.code, "RESOURCE_LIMIT");
    assert!(refused.message.contains("Retained receipt/"));
    store
        .advance_mixed_job(&id, MediaJobState::Preparing, None)
        .unwrap();
    let workspace = output_parent.join(format!(".numera-job-{id}"));
    store.journal_mixed_workspace(&id, &workspace).unwrap();
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for index in table.len().unwrap()..48_999 {
            table
                .insert(
                    format!("unit-quota/media-v2-{index}").as_str(),
                    b"null".as_slice(),
                )
                .unwrap();
        }
    }
    write.commit().unwrap();
    assert_eq!(
        store
            .put("unit-quota/last-ordinary-v2", &true)
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    let cancelled = store
        .cancel_mixed_with_clock(&principal, &cancel, &id, || Ok(104))
        .unwrap();
    assert_eq!(cancelled.result.as_ref().unwrap()["state"], "cancelled");
    assert_eq!(
        store
            .replay(&principal, &cancel, 104)
            .unwrap()
            .unwrap()
            .receipt_id,
        cancelled.receipt_id
    );
    assert_eq!(
        store
            .advance_mixed_job(&id, MediaJobState::Running, None)
            .unwrap_err()
            .code,
        "STALE_JOB_STATE"
    );
    let read = store.db.begin_read().unwrap();
    let table = read.open_table(RECORDS).unwrap();
    assert_eq!(table.len().unwrap(), 48_999);
    assert!(
        table
            .get(format!("job-queue/{id}").as_str())
            .unwrap()
            .is_none()
    );
    let execution = store.inspect_execution(&id).unwrap();
    let nw_domain::media_execution::StoredJob::MediaV2(saved) = execution else {
        panic!("Expected the retained mixed job")
    };
    assert_eq!(saved.state, MediaJobState::Cancelled);
    assert_eq!(
        saved.owned_staging.as_ref().unwrap().directory,
        workspace.to_str().unwrap()
    );
    drop(table);
    drop(read);

    // Retire only this fixture's synthetic quota entries for a fresh accepted job.
    let write = store.db.begin_control_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for index in 48_950..48_999 {
            assert!(
                table
                    .remove(format!("unit-quota/media-v2-{index}").as_str())
                    .unwrap()
                    .is_some()
            );
        }
        for index in 1..=2 {
            assert!(
                table
                    .remove(format!("receipt/{index:064x}").as_str())
                    .unwrap()
                    .is_some()
            );
        }
    }
    write.commit().unwrap();

    let id = uuid::Uuid::new_v4().to_string();
    let mut job = job;
    let mut payload = payload;
    let mut originals = originals;
    let mut authority = authority;
    job.id.clone_from(&id);
    payload.job_id.clone_from(&id);
    originals.job_id.clone_from(&id);
    authority.job_id.clone_from(&id);
    let input_digest = originals.digest().unwrap();
    job.original_bindings_sha256.clone_from(&input_digest);
    payload.original_bindings_sha256.clone_from(&input_digest);
    authority.original_bindings_sha256 = input_digest;
    let submit = command(
        "jobs.submit",
        json!({"media_plan_json":payload.raw_plan}),
        "v2-publication-recovery",
    );
    store
        .accept_mixed_with_clock(
            &principal,
            &submit,
            MixedAcceptance {
                job: &job,
                payload: &payload,
                originals: &originals,
                authority: &authority,
            },
            || Ok(105),
        )
        .unwrap();
    store
        .advance_mixed_job(&id, MediaJobState::Preparing, None)
        .unwrap();
    let workspace =
        nw_platform::security::private_directory(&output_parent.join(format!(".numera-job-{id}")))
            .unwrap();
    store.journal_mixed_workspace(&id, &workspace).unwrap();
    store
        .advance_mixed_job(&id, MediaJobState::Running, None)
        .unwrap();
    store
        .advance_mixed_job(&id, MediaJobState::Verifying, None)
        .unwrap();

    let proof = workspace.join(format!(".numera-proof-{}", uuid::Uuid::new_v4()));
    let media_bytes = b"the exact retained verified publication";
    std::fs::write(&proof, media_bytes).unwrap();
    let mut identity = files::identity(&proof, &CancellationToken::new()).unwrap();
    identity.path.clone_from(&authority.output);
    let publication = Publication {
        read_purpose_version: 1,
        job_id: id.clone(),
        proof: files::path_text(&proof).unwrap(),
        output: authority.output,
        identity,
        verified: "Observed verified mixed bytes".into(),
        published: false,
    };
    store.fence_mixed_publication(&publication).unwrap();
    std::fs::hard_link(&proof, &output).unwrap();
    let observed = files::identity(&output, &CancellationToken::new()).unwrap();
    assert_eq!(observed, publication.identity);
    assert_eq!(
        files::source_object(&output).unwrap(),
        files::source_object(&proof).unwrap()
    );

    let fenced = store.inspect_mixed_execution(&id).unwrap().job;
    let wait = store
        .advance_mixed_job(
            &id,
            MediaJobState::Publishing,
            Some(DomainError::new(
                "PROCESS_WAIT_FAILED",
                "New native child wait did not finish",
            )),
        )
        .unwrap();
    assert!(wait.has_uncertain_process_lifetime());
    let saved = store.inspect_mixed_execution(&id).unwrap().job;
    let error = saved.error.as_ref().unwrap();
    assert_eq!(error.code, "TREE_SETTLEMENT_UNCERTAIN");
    assert_eq!(error.message, "New native child wait did not finish");
    assert_eq!(
        store
            .complete_mixed_publication(&id, observed.clone(), &publication.verified)
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );
    let after: Publication = store
        .get(&format!("publication/{id}/output"))
        .unwrap()
        .unwrap();
    assert!(!after.published && saved.artifact.is_none());
    assert_eq!(std::fs::read(&proof).unwrap().as_slice(), media_bytes);
    store.put(&format!("job/{id}"), &fenced).unwrap();

    let mut historical = store
        .advance_mixed_job(
            &id,
            MediaJobState::Publishing,
            Some(DomainError::new(
                "TREE_TERMINATION_UNCERTAIN",
                "Retained native child uncertainty",
            )),
        )
        .unwrap();
    assert!(historical.has_uncertain_process_lifetime());
    assert_eq!(
        store
            .complete_mixed_publication(&id, observed.clone(), &publication.verified)
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );
    historical.error = Some(DomainError::new(
        "PROCESS_WAIT_FAILED",
        "Retained old worker join error",
    ));
    let mut earlier = historical.clone();
    earlier.state = MediaJobState::Verifying;
    assert!(earlier.has_uncertain_process_lifetime());
    assert!(!historical.has_uncertain_process_lifetime());
    store.put(&format!("job/{id}"), &historical).unwrap();

    let completed = store
        .complete_mixed_publication(&id, observed.clone(), &publication.verified)
        .unwrap();
    assert_eq!(completed.state, MediaJobState::Succeeded);
    assert!(completed.error.is_none());
    assert_eq!(completed.artifact.as_ref(), Some(&observed));
    let journal: Publication = store
        .get(&format!("publication/{id}/output"))
        .unwrap()
        .unwrap();
    assert!(journal.published);
    assert_eq!(journal.identity, observed);
    assert_eq!(std::fs::read(output).unwrap().as_slice(), media_bytes);
}
