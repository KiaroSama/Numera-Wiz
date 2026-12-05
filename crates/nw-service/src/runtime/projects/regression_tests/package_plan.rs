use super::*;
use nw_domain::{projects::package_plan as model, time::Rational};

pub(super) async fn direct_collection_observes_one_revision_without_disclosing_source_paths() {
    let fixture = Fixture::new().await;
    let path = fixture._root.path().join("private-source.mkv");
    std::fs::write(&path, b"collection preview input").unwrap();
    let source = relink::register(&fixture, &path, relink::fixture_probe());
    let clip: Clip = fixture.entity(&fixture.clips[0]).payload("clip").unwrap();
    let time = |seconds| Rational::new(seconds, 1).unwrap();
    let mut placed = Vec::new();
    for start in [6, 7] {
        let result = fixture
            .accept(fixture.request(
                "clips.place",
                &format!("collection-preview-{start}"),
                json!({
                    "sequence_id":clip.sequence_id, "track_id":clip.track_id,
                    "source":{"kind":"registered","asset_id":source.id,"stream_index":7},
                    "source_clock":"asset_relative", "source_range":{"start":time(1),"end":time(2)},
                    "sequence_start":time(start),"collision":"reject",
                }),
            ))
            .await;
        placed.push((
            result["created"]["clip_ids"][0]
                .as_str()
                .unwrap()
                .to_owned(),
            result["created"]["source_id"].as_str().unwrap().to_owned(),
        ));
    }
    let revision = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap()
        .header()
        .revision;
    let request = |revision: Revision| {
        let mut request = Request::query(
            model::COMMAND,
            json!({"sequence_id":clip.sequence_id,"revision":revision}),
        );
        request.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        request
    };
    let content_request = |revision| {
        let mut query = request(revision);
        query.params["verify_content"] = json!(true);
        query
    };
    let history = fixture.history_hash();
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request(revision))
        .await;
    assert!(
        response.ok && response.receipt_id.is_none(),
        "{:?}",
        response.error
    );
    let value = response.result.unwrap();
    assert!(!value.to_string().contains("private-source.mkv"));
    let plan: model::Preview = serde_json::from_value(value).unwrap();
    assert_eq!(plan.revision, revision);
    assert_eq!(plan.generated_clip_count, 3);
    assert_eq!(plan.sources.len(), 1);
    assert_eq!(plan.sources[0].asset_id, source.id);
    assert_eq!(plan.sources[0].registered_bytes, source.identity.bytes);
    assert_eq!(plan.sources[0].registered_sha256, source.identity.sha256);
    assert_eq!(plan.sources[0].referenced_streams, vec![7]);
    assert!(plan.content_review.is_none());
    let verified = fixture
        .service
        .dispatch(fixture.context.clone(), content_request(revision))
        .await;
    assert!(
        verified.ok && verified.receipt_id.is_none(),
        "{:?}",
        verified.error
    );
    let verified: model::Preview = serde_json::from_value(verified.result.unwrap()).unwrap();
    assert_eq!(verified.sources.len(), 1);
    let contents = verified.content_review.unwrap();
    assert_eq!(contents.checked_bytes, source.identity.bytes);
    assert!(contents.issues.is_empty());
    assert_eq!(fixture.history_hash(), history);
    fixture
        .reject_unchanged(request(Revision(0)), "STALE_REVISION")
        .await;

    let mut browser: AccessProfile = fixture
        .service
        .store
        .get("profile/browser")
        .unwrap()
        .unwrap();
    browser.allowed_command_ids.insert(model::COMMAND.into());
    browser.owned_object_access = false;
    browser.object_grants.push(nw_domain::access::ObjectGrant {
        kind: ObjectKind::Project,
        id: fixture.project.to_string(),
        actions: [ObjectAction::Read].into_iter().collect(),
    });
    browser.revision += 1;
    fixture
        .service
        .store
        .put("profile/browser", &browser)
        .unwrap();
    let response = fixture
        .service
        .dispatch(
            fixture.service.profile_context("browser").unwrap(),
            request(revision),
        )
        .await;
    assert_eq!(response.error.unwrap().code, "OBJECT_NOT_FOUND");
    assert!(response.result.is_none() && response.receipt_id.is_none());

    let denied = fixture
        .service
        .dispatch(
            fixture.service.profile_context("browser").unwrap(),
            content_request(revision),
        )
        .await;
    assert!(
        denied.ok && denied.receipt_id.is_none(),
        "{:?}",
        denied.error
    );
    let value = denied.result.unwrap();
    assert!(!value.to_string().contains("private-source.mkv"));
    assert!(!value.to_string().contains(&source.id));
    let denied: model::Preview = serde_json::from_value(value).unwrap();
    assert!(denied.sources.is_empty());
    let denied = denied.content_review.unwrap();
    assert_eq!(denied.checked_bytes, "0");
    assert_eq!(denied.issues.len(), 2);
    assert!(
        denied
            .issues
            .iter()
            .all(|issue| issue.reason == model::IssueReason::Unavailable)
    );

    let size = std::fs::metadata(&path).unwrap().len() as usize;
    std::fs::write(&path, vec![b'Z'; size]).unwrap();
    let changed = fixture
        .service
        .dispatch(fixture.context.clone(), content_request(revision))
        .await;
    assert!(
        changed.ok && changed.receipt_id.is_none(),
        "{:?}",
        changed.error
    );
    let changed: model::Preview = serde_json::from_value(changed.result.unwrap()).unwrap();
    assert!(changed.sources.is_empty());
    let changed = changed.content_review.unwrap();
    assert_eq!(changed.checked_bytes, source.identity.bytes);
    assert_eq!(changed.issues.len(), 2);
    for ((clip_id, source_id), issue) in placed.iter().zip(changed.issues) {
        assert_eq!(issue.clip_id.as_str(), clip_id);
        assert_eq!(issue.source_binding_id.as_str(), source_id);
        assert_eq!(issue.reason, model::IssueReason::SourceChanged);
    }
    assert_eq!(fixture.history_hash(), history);

    std::fs::write(&path, b"changed length").unwrap();
    fixture
        .reject_unchanged(request(revision), "SOURCE_CHANGED")
        .await;
    std::fs::remove_file(&path).unwrap();
    let missing = fixture
        .service
        .dispatch(fixture.context.clone(), content_request(revision))
        .await;
    assert!(missing.ok, "{:?}", missing.error);
    let missing: model::Preview = serde_json::from_value(missing.result.unwrap()).unwrap();
    let issues = missing.content_review.unwrap().issues;
    assert_eq!(issues.len(), 2);
    assert!(
        issues
            .iter()
            .all(|issue| issue.reason == model::IssueReason::Unavailable)
    );
    assert_eq!(fixture.history_hash(), history);
}
