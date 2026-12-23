//! Check that only admitted native maintenance invalidates project views.
use super::*;
use nw_domain::commands::ProjectRef;

pub(super) async fn review_after_denied_maintenance(
    service: &Arc<Service>,
    owner: &Context,
    scope: &str,
) -> Response {
    let mut create = Request::query("projects.create", json!({"name":"Live project view"}));
    create.replay_scope = Some(scope.into());
    create.idempotency_key = Some("live-project-view".into());
    let created = service.dispatch(owner.clone(), create).await;
    assert!(created.ok, "{:?}", created.error);
    let project = created.result.unwrap()["project_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut summary = Request::query("projects.inspect", json!({"projection":"summary"}));
    summary.project = Some(ProjectRef {
        id: project,
        expected_revision: None,
    });
    let first = service.dispatch(owner.clone(), summary.clone()).await;
    let before = first.result.unwrap()["snapshot_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let browser = service.profile_context("browser").unwrap();
    let review_request = Request::query("maintenance.plan", json!({}));
    let denied = service.dispatch(browser, review_request.clone()).await;
    assert_eq!(denied.error.unwrap().code, "PERMISSION_DENIED");
    let after_denial = service.dispatch(owner.clone(), summary.clone()).await;
    assert_eq!(after_denial.result.unwrap()["snapshot_id"], before);

    let reviewed = service.dispatch(owner.clone(), review_request).await;
    assert!(reviewed.ok, "{:?}", reviewed.error);
    let after_review = service.dispatch(owner.clone(), summary).await;
    let after_review = after_review.result.unwrap();
    assert_ne!(after_review["snapshot_id"].as_str().unwrap(), before);
    reviewed
}
