//! Saved settings persist independently of the project and resolve through the live item query.
use super::*;
use nw_domain::projects::{asset_presets as model, asset_query};

pub(super) async fn cases() {
    let fixture = Fixture::new().await;
    let service = &fixture.service;
    let owner = &fixture.context;
    let history = fixture.history_hash();
    let (bin, revision) = {
        let project = service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        (
            project.header().root_bin_id.clone(),
            project.header().revision,
        )
    };
    let list = || Request::query(model::LIST, json!({}));
    let initial = service.dispatch(owner.clone(), list()).await;
    assert!(initial.ok, "{:?}", initial.error);
    assert!(initial.receipt_id.is_none());
    assert_eq!(
        initial.result.unwrap(),
        json!({"revision":"0","presets":[]})
    );
    let options = json!({"filter":{"conditions":[{"field":"kind","operator":"equals","text":"sequence"}],
        "match_all":true,"case_sensitive":false},"sort":"name_desc"});
    let save = |key: &str, name: &str, expected: &str| {
        let mut request = Request::query(
            model::SAVE,
            json!({"name":name,"expected_revision":expected,"options":options}),
        );
        request.replay_scope = Some(fixture.scope.clone());
        request.idempotency_key = Some(key.into());
        request
    };
    let first = save("save-asset-view", "Cut sequences", "0");
    let accepted = service.dispatch(owner.clone(), first.clone()).await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let replayed = service.dispatch(owner.clone(), first).await;
    assert_eq!(accepted.receipt_id, replayed.receipt_id);
    assert_eq!(accepted.result, replayed.result);
    let catalog = accepted.result.unwrap();
    assert_eq!(catalog["revision"], "1");
    assert_eq!(catalog["presets"][0]["options"], options);
    let preset = catalog["presets"][0]["id"].clone();
    let stored = service.dispatch(owner.clone(), list()).await;
    assert_eq!(stored.result.unwrap(), catalog);
    let browser = service.profile_context("browser").unwrap();
    let separate = service.dispatch(browser, list()).await;
    assert!(separate.ok, "{:?}", separate.error);
    assert_eq!(separate.result.unwrap()["revision"], "0");

    fixture
        .reject_unchanged(save("preset-stale", "Other", "0"), "STALE_REVISION")
        .await;
    fixture
        .reject_unchanged(
            save("preset-duplicate", "CUT SEQUENCES", "1"),
            "OBJECT_CONFLICT",
        )
        .await;
    let apply = || {
        let mut request = Request::query(
            asset_query::COMMAND,
            json!({
                "bin_id":bin,"preset_id":preset,"revision":revision,"limit":128
            }),
        );
        request.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        request
    };
    let applied = service.dispatch(owner.clone(), apply()).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert!(applied.receipt_id.is_none());
    let items = applied.result.unwrap();
    assert_eq!(items["project_revision"], json!(revision));
    assert_eq!(items["items"][0]["name"], "Sequence 1");
    assert_eq!(items["items"][1]["name"], "Sequence 0");
    assert_eq!(items["total_count"], 2);
    assert_eq!(fixture.history_hash(), history);

    let mutation = |command: &str, key: &str, params: Value| {
        let mut request = Request::query(command, params);
        request.replay_scope = Some(fixture.scope.clone());
        request.idempotency_key = Some(key.into());
        request
    };
    let mut page_request = apply();
    page_request.params["limit"] = json!(1);
    let mut first_page = Value::Null;
    for _ in 0..8 {
        let page = service.dispatch(owner.clone(), page_request.clone()).await;
        assert!(page.ok, "{:?}", page.error);
        first_page = page.result.unwrap();
        page_request.params["cursor"] = first_page["next_cursor"].clone();
        if !first_page["items"].as_array().unwrap().is_empty() {
            break;
        }
        assert!(page_request.params["cursor"].is_string());
    }
    assert_eq!(first_page["items"][0]["name"], "Sequence 1");
    assert!(page_request.params["cursor"].is_string());

    let legacy: model::State = nw_domain::commands::parse(catalog.clone()).unwrap();
    let (new, projected) = legacy
        .clone()
        .change(
            Revision(1),
            model::Change::Rename {
                preset_id: EntityId::parse(preset.as_str().unwrap()).unwrap(),
                name: "Sequence review".into(),
            },
        )
        .unwrap();
    assert!(new.is_append_of(&legacy).unwrap());
    assert!(!legacy.is_append_of(&new).unwrap());
    assert_eq!(projected.presets[0].name, "Sequence review");
    let rename = mutation(
        model::RENAME,
        "preset-rename",
        json!({
            "preset_id":preset,"expected_revision":"1","name":"Sequence review"
        }),
    );
    let renamed = service.dispatch(owner.clone(), rename.clone()).await;
    assert!(renamed.ok, "{:?}", renamed.error);
    assert!(renamed.receipt_id.is_some());
    let named = renamed.result.as_ref().unwrap();
    assert_eq!(named["presets"][0]["id"], preset);
    assert_eq!(named["presets"][0]["name"], "Sequence review");
    assert_eq!(named["presets"][0]["options"], options);
    assert_eq!(named["revision"], "2");
    let stale = mutation(
        model::REMOVE,
        "preset-remove-stale",
        json!({
            "preset_id":preset,"expected_revision":"1"
        }),
    );
    fixture.reject_unchanged(stale, "STALE_REVISION").await;
    let remove = mutation(
        model::REMOVE,
        "preset-remove",
        json!({
            "preset_id":preset,"expected_revision":"2"
        }),
    );
    let removed = service.dispatch(owner.clone(), remove.clone()).await;
    assert!(removed.ok, "{:?}", removed.error);
    assert!(removed.receipt_id.is_some());
    assert_eq!(
        removed.result.as_ref().unwrap(),
        &json!({"revision":"3","presets":[]})
    );
    let retry = service.dispatch(owner.clone(), remove).await;
    assert_eq!(retry.receipt_id, removed.receipt_id);
    assert_eq!(retry.result, removed.result);
    let original_rename = service.dispatch(owner.clone(), rename).await;
    assert_eq!(original_rename.receipt_id, renamed.receipt_id);
    assert_eq!(original_rename.result, renamed.result);
    assert_eq!(
        service.dispatch(owner.clone(), list()).await.result,
        removed.result
    );
    let fresh = service.dispatch(owner.clone(), apply()).await;
    assert_eq!(fresh.error.unwrap().code, "OBJECT_NOT_FOUND");
    let continued = service.dispatch(owner.clone(), page_request).await;
    assert!(continued.ok, "{:?}", continued.error);
    let continued = continued.result.unwrap();
    assert_eq!(continued["snapshot_id"], first_page["snapshot_id"]);
    assert_eq!(continued["project_revision"], json!(revision));
    assert_eq!(continued["items"][0]["name"], "Sequence 0");
    assert_eq!(fixture.history_hash(), history);

    let mut conflicting = apply();
    conflicting.params["sort"] = json!("name_asc");
    let rejected = service.dispatch(owner.clone(), conflicting).await;
    assert_eq!(rejected.error.unwrap().code, "VALIDATION_ERROR");
    let mut grant = Request::query(
        "access.profiles.put",
        json!({"name":"preset-reader", "expected_revision":null,
        "enabled":true,"mode":"operate","owned_object_access":false,"allowed_command_ids":[asset_query::COMMAND],
        "object_grants":[{"kind":"project","id":fixture.project,"actions":["read"]}],"read_roots":[],"write_roots":[]}),
    );
    grant.replay_scope = Some(fixture.scope.clone());
    grant.idempotency_key = Some("preset-reader-profile".into());
    fixture.accept(grant).await;
    let reader = service.profile_context("preset-reader").unwrap();
    let denied = service.dispatch(reader.clone(), apply()).await;
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");
    let mut direct = apply();
    direct.params.as_object_mut().unwrap().remove("preset_id");
    assert!(service.dispatch(reader, direct).await.ok);
}
