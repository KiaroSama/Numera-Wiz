//! A genuine finite public project compiler review using the actual hosted component profile.
use super::{fixture, owner::Cli, project_topology};
use nw_domain::commands::{ProjectRef, Request};
use serde_json::{Value, json};
#[path = "project_render/compiler.rs"]
mod compiler;
#[path = "project_render/interchange.rs"]
mod interchange;
#[path = "project_render/markers.rs"]
mod markers;
#[path = "project_render/mixed.rs"]
mod mixed;
#[path = "project_render/monitor.rs"]
mod monitor;
#[path = "project_render/motion.rs"]
mod motion;
#[path = "native_preview.rs"]
mod native_preview;
#[path = "project_render/straight_alpha.rs"]
pub mod straight_alpha;

pub use compiler::review;
pub use monitor::registered_timeline_frame;

async fn edit(
    cli: &Cli,
    scope: &str,
    project: &str,
    revision: &str,
    key: &str,
    id: &str,
    params: Value,
) -> Value {
    let mut request = Request::query(id, params);
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some(revision.into()),
    });
    request.replay_scope = Some(scope.into());
    request.idempotency_key = Some(key.into());
    let response = cli.raw(&request).await;
    assert_eq!(
        response["ok"], true,
        "Public compiler fixture edit {id} ({key}) failed: {} {}",
        response["error"]["code"], response["error"]["message"]
    );
    assert!(response["receipt_id"].is_string());
    response["result"].clone()
}

pub struct FiniteTimeline {
    project: String,
    sequence: String,
}
