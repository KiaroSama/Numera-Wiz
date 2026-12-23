//! Verify authorization and capacity at the legacy publication fence.
mod cancel_capacity;
mod reservation_cases;
use super::*;

pub(crate) fn additive_policy_revisions_preserve_accepted_work_but_revocation_blocks_the_atomic_fence()
 {
    use nw_domain::access::{AccessProfile, ExecutionAuthorization, Publication};
    let root = tempfile::tempdir().unwrap();
    let staging = root.path().join("staging");
    let proof = format!(".numera-proof-{}", uuid::Uuid::new_v4());
    let valid = crate::media_execution::valid_publication_proof_path;
    assert!(valid(&staging.join(&proof), &staging));
    assert!(!valid(&staging.join("payload.mkv"), &staging));
    assert!(!valid(&staging.join(".numera-proof-payload"), &staging));
    assert!(!valid(&root.path().join(&proof), &staging));

    let store = Store::open(root.path()).unwrap();
    let path = root.path().to_str().unwrap().to_owned();
    let mut job = job();
    job.plan.source.identity.path = root.path().join("source.mkv").to_str().unwrap().into();
    job.plan.output = root.path().join("result.mkv").to_str().unwrap().into();
    job.plan.hash = nw_domain::plans::digest(&job.plan).unwrap();
    job.state = JobState::Verifying;
    let auth = ExecutionAuthorization {
        principal: "alice".into(),
        profile: Some("operator".into()),
        revision: 1,
    };
    let mut policy = AccessProfile {
        schema_version: 2,
        id: "operator".into(),
        name: "operator".into(),
        principal: "alice".into(),
        revision: 1,
        enabled: true,
        client_sessions: false,
        mode: nw_domain::access::ProfileMode::Operate,
        owned_object_access: true,
        allowed_command_ids: std::collections::BTreeSet::from(["jobs.submit".into()]),
        object_grants: Default::default(),
        read_roots: vec![path.clone()],
        write_roots: vec![path.clone()],
    };
    store.put("job/test-job", &job).unwrap();
    store.put("job/mismatched-key", &job).unwrap();
    assert_eq!(
        store
            .inspect_execution("mismatched-key")
            .err()
            .unwrap()
            .code,
        "INVALID_RECORD"
    );
    assert_eq!(
        store
            .execution_is_queued("mismatched-key")
            .unwrap_err()
            .code,
        "INVALID_RECORD"
    );
    store.put("job-auth/test-job", &auth).unwrap();
    store.put("profile/operator", &policy).unwrap();
    assert!(store.execution_allowed("test-job").is_ok());
    policy.revision = 2;
    policy.allowed_command_ids.insert("jobs.inspect".into());
    store.put("profile/operator", &policy).unwrap();
    assert!(store.execution_allowed("test-job").is_ok());
    let publication = Publication {
        read_purpose_version: 1,
        job_id: "test-job".into(),
        proof: "unit-journal-proof".into(),
        output: job.plan.output.clone(),
        identity: FileIdentity {
            path: job.plan.output.clone(),
            ..job.plan.source.identity.clone()
        },
        verified: "unit authorization journal only".into(),
        published: false,
    };
    policy.revision = 3;
    policy.write_roots.clear();
    store.put("profile/operator", &policy).unwrap();
    assert!(store.execution_allowed("test-job").is_err());
    assert!(store.publication_fence(&publication).is_err());
    assert_eq!(
        store.inspect_job("test-job").unwrap().state,
        JobState::Verifying
    );
    assert!(
        store
            .get::<Publication>("publication/test-job")
            .unwrap()
            .is_none()
    );
    policy.revision = 4;
    policy.write_roots.push(path);
    store.put("profile/operator", &policy).unwrap();
    let unrelated = root
        .path()
        .join("other-output.mkv")
        .to_str()
        .unwrap()
        .to_owned();
    for (output, identity_path) in [
        (unrelated.clone(), job.plan.output.clone()),
        (job.plan.output.clone(), unrelated),
    ] {
        let mut mismatched = publication.clone();
        mismatched.output = output;
        mismatched.identity.path = identity_path;
        assert_eq!(
            store.publication_fence(&mismatched).unwrap_err().code,
            "VERIFICATION_FAILED"
        );
        assert_eq!(
            store.inspect_job("test-job").unwrap().state,
            JobState::Verifying
        );
        assert!(
            store
                .get::<Publication>("publication/test-job")
                .unwrap()
                .is_none()
        );
    }
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(RECORDS).unwrap();
        for slot in 0..4096 {
            let key = format!("publication/quota-fixture-{slot}");
            table.insert(key.as_str(), b"null".as_slice()).unwrap();
        }
    }
    write.commit().unwrap();
    assert_eq!(
        store.publication_fence(&publication).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(
        store.inspect_job("test-job").unwrap().state,
        JobState::Verifying
    );
    assert!(
        store
            .get::<Publication>("publication/test-job")
            .unwrap()
            .is_none()
    );
    let write = store.db.begin_write().unwrap();
    write
        .open_table(RECORDS)
        .unwrap()
        .remove("publication/quota-fixture-0")
        .unwrap();
    write.commit().unwrap();
    store.publication_fence(&publication).unwrap();
    assert_eq!(
        store.inspect_job("test-job").unwrap().state,
        JobState::Publishing
    );
    let artifact = publication.identity.clone();
    assert_eq!(
        store
            .published(
                "test-job",
                artifact.clone(),
                "different verification".into()
            )
            .unwrap_err()
            .code,
        "VERIFICATION_FAILED"
    );
    assert_eq!(
        store.inspect_job("test-job").unwrap().state,
        JobState::Publishing
    );
    let retained: Publication = store.get("publication/test-job").unwrap().unwrap();
    assert_eq!(retained.verified, publication.verified);
    assert!(!retained.published);
    let completed = store
        .published("test-job", artifact, publication.verified.clone())
        .unwrap();
    assert_eq!(completed.verification, Some(publication.verified));
    assert_eq!(completed.state, JobState::Succeeded);
    reservation_cases::exercise();
    cancel_capacity::exercise();
}
