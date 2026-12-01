//! Project note round trips and independent history changes.
use super::*;

pub(super) async fn survive_other_edits() {
    let fixture = Fixture::new().await;
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    let root = read.header().root_bin_id.clone();
    let get = |revision: &Value| {
        let mut request = Request::query(notes::GET, json!({"revision":revision}));
        request.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        fixture.service.dispatch(fixture.context.clone(), request)
    };
    let original_revision = json!(read.header().revision);
    drop(read);
    let original = get(&original_revision).await;
    assert_eq!(original.result.unwrap()["body"], "");
    let body = "Cut list \u{2014} \u{0646}\u{0645}\u{0648}\u{0646}\u{0647}\r\n\tCheck original PTS";
    let updated = fixture
        .accept(fixture.request(notes::UPDATE, "note-update", json!({"body":body})))
        .await;
    assert_eq!(updated["changed_ids"], json!([root]));
    let blank = get(&original_revision).await;
    assert_eq!(blank.error.unwrap().code, "STALE_REVISION");
    assert_eq!(
        get(&updated["revision"]).await.result.unwrap()["body"],
        body
    );
    let unchanged = fixture
        .accept(fixture.request(notes::UPDATE, "note-noop", json!({"body":body})))
        .await;
    assert_eq!(unchanged["no_change"], true);
    fixture
        .reject_unchanged(
            fixture.request(notes::UPDATE, "note-invalid", json!({"body":"Invalid\0"})),
            "VALIDATION_ERROR",
        )
        .await;
    let created = fixture
        .accept(fixture.request(
            "bins.add",
            "note-other-edit",
            json!({"parent_id":root,"name":"After note"}),
        ))
        .await;
    assert_eq!(
        get(&created["revision"]).await.result.unwrap()["body"],
        body
    );
    fixture
        .accept(fixture.request("history.undo", "note-undo-bin", json!({})))
        .await;
    let undo = fixture
        .accept(fixture.request("history.undo", "note-undo", json!({})))
        .await;
    assert_eq!(get(&undo["revision"]).await.result.unwrap()["body"], "");
    let redo = fixture
        .accept(fixture.request("history.redo", "note-redo", json!({})))
        .await;
    assert_eq!(get(&redo["revision"]).await.result.unwrap()["body"], body);
}
