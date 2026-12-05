//! Verify the committed bin label, index, replay, and inverse.
use super::*;
use nw_domain::{commands::ProjectRef, projects::edit::ProjectRead};

pub(super) async fn exercise(
    service: &Arc<Service>,
    context: Context,
    scope: &str,
    project: &str,
    bin: &str,
    parent_id: &str,
    child_id: &str,
) {
    let change = |command: &str, revision: &str, key: &str, params: Value| {
        let mut request = Request::query(command, params);
        request.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: Some(revision.into()),
        });
        request.replay_scope = Some(scope.to_owned());
        request.idempotency_key = Some(key.into());
        request
    };
    let parent = EntityId::parse(parent_id).unwrap();
    let child = EntityId::parse(child_id).unwrap();
    let root = EntityId::parse(bin).unwrap();
    let original = service
        .store
        .project_read(project)
        .unwrap()
        .entity(&parent)
        .unwrap();
    let params = json!({"bin_id":parent,"name":"A Édit selects"});
    let rename = change(BIN_UPDATE, "5", "rename-source-bin", params.clone());
    let accepted = service.dispatch(context.clone(), rename.clone()).await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let replay = service.dispatch(context.clone(), rename).await;
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    let result = accepted.result.unwrap();
    assert_eq!(result["revision"], "6");
    assert_eq!(result["created"]["bin_id"], parent_id);
    assert_eq!(result["changed_ids"], json!([parent_id]));
    let read = service.store.project_read(project).unwrap();
    let current = read.entity(&parent).unwrap();
    assert_eq!(current.label, "A Édit selects");
    assert_eq!(current.payload_json, original.payload_json);
    assert_eq!(current.owner_id, original.owner_id);
    assert_eq!(read.entity(&child).unwrap().owner_id, Some(parent.clone()));
    let first = read.bin_page(&root, None, 1, 8192).unwrap();
    assert_eq!(first.items[0]["id"], parent_id);
    assert_eq!(first.items[0]["name"], "A Édit selects");
    assert!(
        read.bin_search_page(&root, None, 128, 8192, "Édit sources")
            .unwrap()
            .items
            .is_empty()
    );
    drop(read);
    let repeated = service
        .dispatch(
            context.clone(),
            change(BIN_UPDATE, "6", "rename-same-source-bin", params),
        )
        .await;
    assert!(repeated.ok, "{:?}", repeated.error);
    let repeated = repeated.result.unwrap();
    assert_eq!(repeated["revision"], "6");
    assert_eq!(repeated["no_change"], true);
    assert_eq!(repeated["created"]["bin_id"], parent_id);
    assert_eq!(repeated["changed_ids"], json!([]));
    let undone = service
        .dispatch(
            context,
            change("history.undo", "6", "undo-bin-name", json!({})),
        )
        .await;
    assert!(undone.ok, "{:?}", undone.error);
    let read = service.store.project_read(project).unwrap();
    assert_eq!(read.entity(&parent).unwrap().label, "Édit sources");
    let restored = read
        .bin_search_page(&root, None, 128, 8192, "Édit sources")
        .unwrap();
    assert_eq!(restored.items[0]["id"], parent_id);
    drop(read);
}
