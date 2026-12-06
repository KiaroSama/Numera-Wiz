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

pub(super) fn write_constant_stereo(path: &std::path::Path, [left, right]: [i16; 2]) {
    const SAMPLE_RATE: usize = 48_000;
    const STEREO_FRAME_BYTES: usize = 4;
    let data_bytes = u32::try_from(SAMPLE_RATE * STEREO_FRAME_BYTES).unwrap();
    let rate = u32::try_from(SAMPLE_RATE).unwrap();
    let mut wave = Vec::with_capacity(44 + data_bytes as usize);
    wave.extend_from_slice(b"RIFF");
    wave.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wave.extend_from_slice(b"WAVEfmt ");
    wave.extend_from_slice(&16u32.to_le_bytes());
    wave.extend_from_slice(&1u16.to_le_bytes());
    wave.extend_from_slice(&2u16.to_le_bytes());
    wave.extend_from_slice(&rate.to_le_bytes());
    wave.extend_from_slice(&(4 * rate).to_le_bytes());
    wave.extend_from_slice(&4u16.to_le_bytes());
    wave.extend_from_slice(&16u16.to_le_bytes());
    wave.extend_from_slice(b"data");
    wave.extend_from_slice(&data_bytes.to_le_bytes());
    for _ in 0..SAMPLE_RATE {
        wave.extend_from_slice(&left.to_le_bytes());
        wave.extend_from_slice(&right.to_le_bytes());
    }
    std::fs::write(path, wave).unwrap();
}
