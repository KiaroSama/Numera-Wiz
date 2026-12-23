//! Exercise the existing project controller's rename action.
use super::*;

pub(super) fn exercise() {
    let (mut app, port, ctx) = ready();
    app.scope = Some(scope());
    app.projects.forms.bin_rename = "Édit selects".into();
    assert!(app.project_rename_current_bin(&ctx));
    let request = port.accept(json!({
        "project_id":PROJECT,"revision":"1","created":{"bin_id":BIN},"changed_ids":[BIN]
    }));
    assert_eq!(request.command.id, nw_domain::projects::BIN_UPDATE);
    assert_eq!(request.params, json!({"bin_id":BIN,"name":"Édit selects"}));
    let project = request.project.as_ref().unwrap();
    assert_eq!(project.id, PROJECT);
    assert_eq!(project.expected_revision.as_deref(), Some("0"));
    assert_eq!(request.replay_scope.as_deref(), app.scope.as_deref());
    assert_eq!(
        request.idempotency_key.as_deref(),
        Some(request.request_id.as_str())
    );
    app.receive(&ctx);
    assert!(app.projects.forms.bin_rename.is_empty());
    assert!(
        app.projects
            .acceptance
            .as_deref()
            .unwrap()
            .contains("Édit selects")
    );
    assert!(
        matches!(&app.projects.navigation, Some(Navigation::Open(view))
        if view.bin.as_deref() == Some(BIN) && view.revision.as_deref() == Some("1"))
    );
    assert_eq!(port.pop().0.command.id, "projects.list");
}
