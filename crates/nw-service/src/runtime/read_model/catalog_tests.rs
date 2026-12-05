//! Catalog regressions called by the original inventory test entrypoints.
#[path = "catalog_tests/command_metadata.rs"]
mod command_metadata;
#[path = "catalog_tests/inventory.rs"]
mod inventory;
#[path = "catalog_tests/publication.rs"]
mod publication;

use super::{tests, *};
use nw_domain::commands::ProjectRef;

pub(super) use command_metadata::rights_and_command_metadata;
pub(super) use inventory::{headers_and_rights, retirement_and_quotas};
pub(super) use publication::cursor_and_publication;

struct Fixture {
    service: Arc<Service>,
    scopes: Mutex<HashMap<String, String>>,
    root: tempfile::TempDir,
}
impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let service = Service::open(root.path().join("data"), None).await.unwrap();
        Self {
            service,
            scopes: Mutex::new(HashMap::new()),
            root,
        }
    }
    async fn write(&self, context: &Context, command: &str, params: Value) -> Value {
        self.write_project(context, command, params, None).await
    }
    async fn write_project(
        &self,
        context: &Context,
        command: &str,
        params: Value,
        project: Option<ProjectRef>,
    ) -> Value {
        let retained = self.scopes.lock().unwrap().get(&context.principal).cloned();
        let scope = if let Some(scope) = retained {
            scope
        } else {
            let response = view(
                self.service
                    .dispatch(
                        context.clone(),
                        Request::query("access.replay_scope.create", json!({})),
                    )
                    .await,
            );
            let scope = response["replay_scope"].as_str().unwrap().to_owned();
            self.scopes
                .lock()
                .unwrap()
                .insert(context.principal.clone(), scope.clone());
            scope
        };
        let mut request = Request::query(command, params);
        request.project = project;
        request.replay_scope = Some(scope);
        request.idempotency_key = Some(Uuid::new_v4().to_string());
        let response = self.service.dispatch(context.clone(), request).await;
        assert!(response.ok, "{response:?}");
        assert!(response.receipt_id.is_some());
        response.result.unwrap()
    }
    async fn project(&self, context: &Context, name: &str) -> String {
        self.write(context, "projects.create", json!({"name":name}))
            .await["project_id"]
            .as_str()
            .unwrap()
            .into()
    }
    async fn profile(&self, name: &str, ids: &[String]) -> Context {
        let old: Option<AccessProfile> =
            self.service.store.get(&format!("profile/{name}")).unwrap();
        let grants: Vec<_> = ids
            .iter()
            .map(|id| json!({"kind":"project","id":id,"actions":["read"]}))
            .collect();
        self.write(&self.service.owner(), "access.profiles.put", json!({
            "name":name,"expected_revision":old.as_ref().map(|p| p.revision),
            "enabled":true,"mode":"operate","owned_object_access":false,
            "allowed_command_ids":["access.replay_scope.create","projects.list","projects.inspect","assets.list","jobs.list","artifacts.list","batches.list"],
            "object_grants":grants,"read_roots":[self.root.path().to_str().unwrap()],"write_roots":[]
        })).await;
        let context = self.service.profile_context(name).unwrap();
        if let Some(old) = old {
            assert_eq!(context.principal, old.principal);
            assert_eq!(context.profile.as_deref(), Some(old.id.as_str()));
        }
        context
    }
    async fn update(&self, context: &Context, change: impl FnOnce(&mut Value)) {
        let old: AccessProfile = self
            .service
            .store
            .get(&format!("profile/{}", context.profile.as_ref().unwrap()))
            .unwrap()
            .unwrap();
        let mut input = json!({"name":old.id,"expected_revision":old.revision,"enabled":old.enabled,
            "mode":old.mode,"owned_object_access":old.owned_object_access,"client_sessions":old.client_sessions,
            "allowed_command_ids":old.allowed_command_ids,"object_grants":old.object_grants,
            "read_roots":old.read_roots,"write_roots":old.write_roots});
        change(&mut input);
        self.write(&self.service.owner(), "access.profiles.update", input)
            .await;
        let current: AccessProfile = self
            .service
            .store
            .get(&format!("profile/{}", context.profile.as_ref().unwrap()))
            .unwrap()
            .unwrap();
        assert_eq!(current.principal, context.principal);
        assert_eq!(Some(&current.id), context.profile.as_ref());
    }
    async fn list(&self, context: &Context, params: Value) -> Response {
        self.service
            .dispatch(context.clone(), Request::query("projects.list", params))
            .await
    }
    async fn ticket(&self, context: &Context, project: &str, replacement: Option<&str>) -> String {
        let mut request = Request::query(
            "projects.inspect",
            json!({"projection":"summary","replace_snapshot":replacement}),
        );
        request.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: None,
        });
        let summary = view(self.service.dispatch(context.clone(), request).await);
        let id = summary["snapshot_id"].as_str().unwrap().to_owned();
        assert!(
            self.service
                .snapshots
                .lock()
                .unwrap()
                .projects
                .contains_key(&id)
        );
        id
    }
    fn count(&self) -> usize {
        self.service.snapshots.lock().unwrap().count()
    }
}
fn view(response: Response) -> Value {
    assert!(response.ok, "{response:?}");
    assert!(response.receipt_id.is_none());
    response.result.unwrap()
}
fn failed(response: Response, code: &str) {
    assert!(!response.ok, "{response:?}");
    assert!(response.receipt_id.is_none());
    assert_eq!(response.error.unwrap().code, code);
}
fn header(id: &str, creator: &str, name: &str) -> Value {
    json!({"id":id,"creator":creator,"name":name,"revision":"18446744073709551615",
        "schema_major":2,"envelope_version":7,"private_path":"/private/never-catalog",
        "future":{"opaque":["not a content projection"]}})
}

pub(super) fn legacy_header(row: &Value) -> Value {
    let current: nw_domain::projects::views::ProjectSummary =
        serde_json::from_value(row.clone()).expect("R2_PUBLIC_HEADER_DECODE");
    assert!(
        current.known_authorization().is_some(),
        "R2_PUBLIC_AUTHORIZATION_UNKNOWN"
    );
    let mut legacy = row.clone();
    assert!(
        legacy
            .as_object_mut()
            .unwrap()
            .remove("authorization")
            .is_some()
    );
    legacy
}

fn pause(
    service: &Service,
    phase: CatalogPhase,
) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<bool>) {
    let (started, ready) = std::sync::mpsc::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    *service.catalog_hook.lock().unwrap() = Some(CatalogHook {
        phase,
        started,
        waiting,
    });
    (ready, resume)
}
async fn reached(ready: std::sync::mpsc::Receiver<()>) {
    tokio::task::spawn_blocking(move || {
        ready
            .recv_timeout(Duration::from_secs(5))
            .expect("Catalog phase not reached")
    })
    .await
    .unwrap();
}
async fn finish(task: tokio::task::JoinHandle<Response>) -> Response {
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("Catalog did not resume")
        .unwrap()
}
