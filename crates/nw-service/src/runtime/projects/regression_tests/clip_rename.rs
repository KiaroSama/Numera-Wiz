//! Observe rename, replay, inverse history and untouched linked media facts.
use super::Fixture;
use nw_domain::{
    commands::{ProjectRef, Request},
    projects::{Clip, EntityId, LinkInput, LinkPolicy, clip_rename::COMMAND},
};
use serde_json::json;

pub(super) async fn exercise() {
    let fixture = Fixture::new().await;
    let clip = &fixture.clips[0];
    let peer = &fixture.clips[2];
    fixture
        .accept(fixture.request(
            "clips.link",
            "rename-fixture-link",
            json!(LinkInput {
                clip_ids: vec![clip.clone(), peer.clone()],
                link_policy: LinkPolicy::Expand,
            }),
        ))
        .await;
    let original = fixture.entity(clip);
    let detail: Clip = original.payload("clip").unwrap();
    assert!(detail.link_group_id.is_some());
    let graph_ids = [
        peer,
        &detail.track_id,
        &detail.sequence_id,
        &detail.source_id,
    ];
    let graph = graph_ids.map(|id| fixture.raw(id));
    let original_bytes = fixture.raw(clip);
    let name = "Édit — first take";
    let params = json!({"clip_id":clip,"name":name});
    let request = fixture.request(COMMAND, "rename-first-take", params.clone());
    let accepted = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(
        accepted.ok && accepted.receipt_id.is_some(),
        "{:?}",
        accepted.error
    );
    let replayed = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert_eq!(accepted.receipt_id, replayed.receipt_id);
    assert_eq!(accepted.result, replayed.result);
    let result = accepted.result.unwrap();
    assert_eq!(result["created"]["clip_id"], clip.as_str());
    assert_eq!(result["changed_ids"], json!([clip]));
    let mut renamed = original;
    renamed.label = name.into();
    assert_eq!(fixture.raw(clip), renamed.bytes().unwrap());
    assert_eq!(graph_ids.map(|id| fixture.raw(id)), graph);

    let no_change = fixture
        .accept(fixture.request(COMMAND, "rename-identical", params))
        .await;
    assert_eq!(no_change["revision"], result["revision"]);
    assert_eq!(no_change["changed_ids"], json!([]));
    assert_eq!(no_change["no_change"], true);

    let mut stale = fixture.request(
        COMMAND,
        "rename-stale",
        json!({"clip_id":clip,"name":"Stale"}),
    );
    stale.project.as_mut().unwrap().expected_revision = request.project.unwrap().expected_revision;
    fixture.reject_unchanged(stale, "STALE_REVISION").await;
    let missing = EntityId::parse("3217cde0-adc8-4d4a-9e27-9f7fcd0c1faa").unwrap();
    for (target, invalid_name, code) in [
        (clip, "bad\nname".to_owned(), "VALIDATION_ERROR"),
        (clip, "é".repeat(65), "VALIDATION_ERROR"),
        (
            &detail.source_id,
            "Source".to_owned(),
            "UNSUPPORTED_SEMANTIC_NODE",
        ),
        (&missing, "Missing".to_owned(), "OBJECT_NOT_FOUND"),
    ] {
        fixture
            .reject_unchanged(
                fixture.request(
                    COMMAND,
                    "rename-rejected",
                    json!({"clip_id":target,"name":invalid_name}),
                ),
                code,
            )
            .await;
    }

    assert_name(&fixture, clip, name).await;
    reject_read_only(&fixture, clip).await;
    fixture
        .accept(fixture.request("history.undo", "rename-undo", json!({})))
        .await;
    assert_eq!(fixture.raw(clip), original_bytes);
    fixture
        .accept(fixture.request("history.redo", "rename-redo", json!({})))
        .await;
    assert_eq!(fixture.raw(clip), renamed.bytes().unwrap());
    assert_eq!(graph_ids.map(|id| fixture.raw(id)), graph);
    assert_name(&fixture, clip, name).await;

    fixture
        .accept(fixture.request(
            "clips.set_locked",
            "rename-lock",
            json!({"clip_ids":[clip],"locked":true,"link_policy":"expand"}),
        ))
        .await;
    fixture
        .reject_unchanged(
            fixture.request(
                COMMAND,
                "rename-locked",
                json!({"clip_id":clip,"name":"Locked"}),
            ),
            "ENTITY_LOCKED",
        )
        .await;
}

async fn reject_read_only(fixture: &Fixture, clip: &EntityId) {
    let mut profile = Request::query(
        "access.profiles.put",
        json!({
            "name":"rename-read-only","expected_revision":null,"enabled":true,"mode":"operate",
            "owned_object_access":false,"allowed_command_ids":[COMMAND],
            "object_grants":[{"kind":"project","id":fixture.project,"actions":["read"]}],
            "read_roots":[],"write_roots":[],
        }),
    );
    profile.replay_scope = Some(fixture.scope.clone());
    profile.idempotency_key = Some("rename-read-only-profile".into());
    fixture.accept(profile).await;
    let reader = fixture.service.profile_context("rename-read-only").unwrap();
    let scope = fixture
        .service
        .store
        .issue_scope_with_clock(&reader.principal, || fixture.service.clock.now())
        .unwrap();
    let original = fixture.raw(clip);
    let mut rename = fixture.request(
        COMMAND,
        "rename-read-only",
        json!({"clip_id":clip,"name":"Denied"}),
    );
    rename.replay_scope = Some(scope);
    let rejected = fixture.service.dispatch(reader, rename).await;
    assert_eq!(rejected.error.unwrap().code, "OBJECT_NOT_FOUND");
    assert!(rejected.result.is_none() && rejected.receipt_id.is_none());
    assert_eq!(fixture.raw(clip), original);
}

async fn assert_name(fixture: &Fixture, clip: &EntityId, expected: &str) {
    let mut request = Request::query(
        "projects.inspect",
        json!({"projection":"entity","entity_id":clip}),
    );
    request.project = Some(ProjectRef {
        id: fixture.project.to_string(),
        expected_revision: None,
    });
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert!(response.ok, "{:?}", response.error);
    let entity = &response.result.unwrap()["entity"];
    assert_eq!(entity["id"], clip.as_str());
    assert_eq!(entity["name"], expected);
}
