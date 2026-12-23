//! Qualify relinking a moved file by held bytes and frozen identity, never by basename.
use super::*;
use nw_domain::{
    mux::{Stream, StreamKind},
    projects::relink as model,
    time::Rational,
};

pub(super) fn register(
    fixture: &Fixture,
    path: &Path,
    probe: nw_domain::records::MediaProbe,
) -> Asset {
    let asset = Asset {
        id: Uuid::new_v4().to_string(),
        creator: fixture.context.principal.clone(),
        display_name: "take.mkv".into(),
        identity: files::identity(path, &CancellationToken::new()).unwrap(),
        source_object: Some(files::source_object(path).unwrap()),
        probe,
    };
    fixture
        .service
        .store
        .put(&format!("asset/{}", asset.id), &asset)
        .unwrap();
    asset
}

pub(super) fn fixture_probe() -> nw_domain::records::MediaProbe {
    nw_domain::records::MediaProbe {
        probe_timeout: None,
        streams: vec![Stream {
            index: 7,
            kind: StreamKind::Video,
            codec: "model-only".into(),
            tags: Default::default(),
            dispositions: Default::default(),
        }],
        stream_details: [(7, json!({"time_base":"1/4","start_pts":0,"duration_ts":32}))]
            .into_iter()
            .collect(),
        format: "model-only".into(),
        container_duration: None,
        global_tags: Default::default(),
        chapters: json!([]),
        verification_scope: "Frozen byte and probe fixture".into(),
    }
}

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let scope = fixture._root.path();
    let directory = |name| {
        let directory = scope.join(name);
        std::fs::create_dir(&directory).unwrap();
        directory.join("take.mkv")
    };
    let original_path = directory("original");
    let candidate_path = directory("relocated");
    let other_path = directory("other");
    std::fs::write(&original_path, b"original picture bytes").unwrap();
    std::fs::write(&other_path, b"different picture bytes").unwrap();
    let original = register(&fixture, &original_path, fixture_probe());
    let wrong = register(&fixture, &other_path, fixture_probe());
    let existing: Clip = fixture.entity(&fixture.clips[0]).payload("clip").unwrap();
    let time = |seconds| Rational::new(seconds, 1).unwrap();
    let placed=fixture.accept(fixture.request("clips.place","relink-original",json!({
        "sequence_id":existing.sequence_id,"track_id":existing.track_id,
        "source":{"kind":"registered","asset_id":original.id,"stream_index":7},"source_clock":"asset_relative",
        "source_range":{"start":time(1),"end":time(3)},"sequence_start":time(6),"collision":"reject"
    }))).await;
    let source = EntityId::parse(placed["created"]["source_id"].as_str().unwrap()).unwrap();
    let left = EntityId::parse(placed["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
    let split = fixture
        .accept(fixture.request(
            "clips.split",
            "relink-split",
            json!({
                "clip_id":left,"at_sequence":time(7),"link_policy":"expand"
            }),
        ))
        .await;
    let right = EntityId::parse(split["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
    let original_binding = fixture.raw(&source);
    let original_entities = [fixture.raw(&left), fixture.raw(&right)];

    std::fs::rename(&original_path, &candidate_path).unwrap();
    let mut candidate = register(&fixture, &candidate_path, fixture_probe());
    assert!(!original_path.exists());
    let review_request = |id: &str| {
        let mut request = fixture.request(
            model::REVIEW,
            "source-review",
            json!({"source_id":source,"candidate_asset_id":id}),
        );
        let revision = request
            .project
            .as_mut()
            .unwrap()
            .expected_revision
            .take()
            .unwrap();
        request.params["revision"] = json!(revision);
        request.replay_scope = None;
        request.idempotency_key = None;
        request
    };
    let review = |id: &str| {
        fixture
            .service
            .dispatch(fixture.context.clone(), review_request(id))
    };
    let apply = |report: &model::Review, key| {
        fixture.request(
            model::APPLY,
            key,
            serde_json::to_value(report.approval()).unwrap(),
        )
    };
    let decode = |response: Response| {
        assert!(
            response.ok && response.receipt_id.is_none(),
            "{:?}",
            response.error
        );
        let payload = response.result.unwrap();
        assert!(!payload.to_string().contains("take.mkv"));
        serde_json::from_value::<model::Review>(payload).unwrap()
    };
    let denied = review(&wrong.id).await;
    assert_eq!(denied.error.unwrap().code, "RELINK_MISMATCH");
    let good = decode(review(&candidate.id).await);
    assert_eq!(good.original_asset_id, original.id);
    assert_eq!(good.candidate_asset_id, candidate.id);
    assert_eq!(good.stream_index, 7);
    assert_eq!(good.content_sha256, original.identity.sha256);
    assert_eq!(
        good.affected_clip_ids
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>(),
        [left.clone(), right.clone()].into_iter().collect()
    );

    let mut browser: AccessProfile = fixture
        .service
        .store
        .get("profile/browser")
        .unwrap()
        .unwrap();
    browser.owned_object_access = false;
    browser.object_grants = vec![nw_domain::access::ObjectGrant {
        kind: ObjectKind::Project,
        id: fixture.project.to_string(),
        actions: [ObjectAction::Read].into_iter().collect(),
    }];
    browser.revision += 1;
    fixture
        .service
        .store
        .put("profile/browser", &browser)
        .unwrap();
    let ungranted = fixture
        .service
        .dispatch(
            fixture.service.profile_context("browser").unwrap(),
            review_request(&candidate.id),
        )
        .await;
    assert_eq!(ungranted.error.unwrap().code, "OBJECT_NOT_FOUND");

    candidate.display_name = "Updated registered name".into();
    fixture
        .service
        .store
        .put(&format!("asset/{}", candidate.id), &candidate)
        .unwrap();
    fixture
        .reject_unchanged(apply(&good, "relink-stale-record"), "STALE_RELINK_REVIEW")
        .await;
    let reviewed = decode(review(&candidate.id).await);
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "relink-lock",
            json!({"track_id":existing.track_id,"locked":true}),
        ))
        .await;
    fixture
        .reject_unchanged(
            apply(&reviewed, "relink-stale-project"),
            "STALE_RELINK_REVIEW",
        )
        .await;
    let locked = decode(review(&candidate.id).await);
    fixture
        .reject_unchanged(apply(&locked, "relink-blocked"), "ENTITY_LOCKED")
        .await;
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "relink-unlock",
            json!({"track_id":existing.track_id,"locked":false}),
        ))
        .await;
    let reviewed = decode(review(&candidate.id).await);
    let accepted = apply(&reviewed, "relink-accept");
    let result = fixture.accept(accepted.clone()).await;
    assert_eq!(result["changed_ids"], json!([source]));
    assert_eq!(result["created"]["asset_id"], candidate.id);
    assert_eq!(
        result["created"]["affected_clip_ids"],
        json!(reviewed.affected_clip_ids)
    );
    assert_eq!([fixture.raw(&left), fixture.raw(&right)], original_entities);
    let binding: SourceBinding = fixture.entity(&source).payload("source_binding").unwrap();
    let (mut verified, held) = fixture
        .service
        .registered_project_source(
            &fixture.context,
            &candidate.id,
            7,
            &CancellationToken::new(),
        )
        .unwrap();
    let binding_json = serde_json::to_value(&binding).unwrap();
    let original_source: SourceBinding = serde_json::from_str::<EntityEnvelope>(&original_binding)
        .unwrap()
        .payload("source_binding")
        .unwrap();
    assert!(binding_json.get("source_clock").is_some());
    assert_eq!(
        binding_json.get("source_clock"),
        serde_json::to_value(&original_source)
            .unwrap()
            .get("source_clock")
    );
    if let (
        SourceBinding::Registered {
            source_clock: target,
            ..
        },
        SourceBinding::Registered {
            source_clock: preserved,
            ..
        },
    ) = (&mut verified, &binding)
    {
        *target = *preserved;
    }
    assert_eq!(serde_json::to_value(verified).unwrap(), binding_json);
    drop(held);

    let rebound = fixture.raw(&source);
    std::fs::remove_file(&candidate_path).unwrap();
    assert_eq!(fixture.accept(accepted).await, result);
    fixture
        .accept(fixture.request("history.undo", "relink-undo", json!({})))
        .await;
    assert_eq!(fixture.raw(&source), original_binding);
    fixture
        .accept(fixture.request("history.redo", "relink-redo", json!({})))
        .await;
    assert_eq!(fixture.raw(&source), rebound);
    assert_eq!([fixture.raw(&left), fixture.raw(&right)], original_entities);
}
