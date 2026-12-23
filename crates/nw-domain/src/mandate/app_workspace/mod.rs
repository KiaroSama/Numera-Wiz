//! Mandate Wave 2A: App, workspace, preferences, cache, presets, shortcuts, bins, projects, jobs & UI.
//!
//! Provides exact descriptor metadata and deterministic in-memory/JSON-serializable state
//! transitions for the 153 canonical operations covered by this slice.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{DomainError, Result};

mod handlers_core;
mod handlers_presets;
mod handlers_projects;
mod handlers_shortcuts;
mod handlers_ui_views;
mod handlers_ui_workspace;
mod specs_core;
mod specs_ui;

#[cfg(test)]
mod tests;

pub use specs_core::SPECS_CORE;
pub use specs_ui::SPECS_UI;

/// Static metadata row for one canonical mandate command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MandateCommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub domain_id: &'static str,
    pub state_class: &'static str,
    pub canonical_params: &'static str,
    pub summary: &'static str,
}

/// Compact shared JSON-Schema parameter envelope keeping `commands.list` payloads `<= 256 KiB`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MandateParams(pub BTreeMap<String, Value>);

/// Combined slice of all 153 canonical specs in deterministic sorted order.
pub fn specs() -> &'static [MandateCommandSpec] {
    static ALL: OnceLock<Vec<MandateCommandSpec>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut items = Vec::with_capacity(SPECS_CORE.len() + SPECS_UI.len());
        items.extend_from_slice(SPECS_CORE);
        items.extend_from_slice(SPECS_UI);
        items.sort_by_key(|spec| spec.id);
        items
    })
}

/// Look up a command specification by its canonical operation ID.
pub fn lookup(id: &str) -> Option<&'static MandateCommandSpec> {
    specs().iter().find(|spec| spec.id == id)
}

/// Return all canonical operation IDs owned by this slice.
pub fn ids() -> Vec<&'static str> {
    specs().iter().map(|spec| spec.id).collect()
}

/// Default setting values declared by `settings.schema` and restored by `settings.reset`.
pub fn default_settings() -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    map.insert("appearance.theme".into(), json!("dark"));
    map.insert("appearance.interface_zoom".into(), json!(1.0));
    map.insert("appearance.locale".into(), json!("en"));
    map.insert("autosave.enabled".into(), json!(true));
    map.insert("autosave.interval_seconds".into(), json!(300));
    map.insert("autosave.max_checkpoints".into(), json!(20));
    map.insert("cache.max_bytes".into(), json!(10_737_418_240u64));
    map.insert("cache.auto_prune".into(), json!(false));
    map.insert("timeline.snap".into(), json!(true));
    map.insert("timeline.audio_scrubbing".into(), json!(true));
    map.insert("playback.loop_trim".into(), json!(false));
    map.insert("media_browser.show_hidden".into(), json!(false));
    map
}

/// Durable JSON-serializable state for the Wave 2A App/Workspace/UI slice.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppWorkspaceState {
    pub schema_version: u32,
    pub revision: u64,
    pub settings: BTreeMap<String, Value>,
    pub label_presets: BTreeMap<String, Value>,
    pub effect_presets: BTreeMap<String, Value>,
    pub shortcut_profiles: BTreeMap<String, Value>,
    pub shortcut_overrides: BTreeMap<String, String>,
    pub shortcut_undo: Vec<BTreeMap<String, String>>,
    pub shortcut_redo: Vec<BTreeMap<String, String>>,
    pub workspaces: BTreeMap<String, Value>,
    pub panels: BTreeMap<String, bool>,
    pub asset_arrangements: BTreeMap<String, Value>,
    pub asset_view_presets: BTreeMap<String, Value>,
    pub asset_columns: Value,
    pub guides: Vec<Value>,
    pub guide_presets: BTreeMap<String, Value>,
    pub media_browser_prefs: Value,
    pub bins: BTreeMap<String, Value>,
    pub search_bins: BTreeMap<String, Value>,
    pub project_notes: BTreeMap<String, String>,
    pub project_templates: BTreeMap<String, Value>,
    pub project_checkpoints: BTreeMap<String, Vec<Value>>,
    pub projects: BTreeMap<String, Value>,
    pub project_history: BTreeMap<String, Vec<Value>>,
    pub project_redo: BTreeMap<String, Vec<Value>>,
    pub recovery_candidates: BTreeMap<String, Value>,
    pub jobs: BTreeMap<String, Value>,
    pub job_queues: BTreeMap<String, Value>,
    pub ui_session: Value,
    pub ui_events: Vec<Value>,
    pub cache_leases: BTreeSet<String>,
    pub cache_entries: BTreeMap<String, u64>,
    pub trim_clock_ticks: BTreeMap<String, u64>,
}

impl Default for AppWorkspaceState {
    fn default() -> Self {
        let mut workspaces = BTreeMap::new();
        for name in [
            "editing", "color", "audio", "assembly", "effects", "captions",
        ] {
            workspaces.insert(
                name.into(),
                json!({
                    "id": name,
                    "name": name,
                    "revision": 1,
                    "builtin": true,
                    "panels": {
                        "project": true,
                        "source": true,
                        "program": true,
                        "timeline": true,
                        "effects": name == "effects" || name == "color",
                        "audio_mixer": name == "audio",
                        "captions": name == "captions"
                    }
                }),
            );
        }
        let mut panels = BTreeMap::new();
        for panel in ["project", "source", "program", "timeline"] {
            panels.insert(panel.into(), true);
        }
        let mut label_presets = BTreeMap::new();
        label_presets.insert(
            "numera_default".into(),
            json!({
                "id": "numera_default",
                "name": "Numera Default",
                "builtin": true,
                "colors": {
                    "iris": "#6d5dfc",
                    "cerulean": "#0891b2",
                    "forest": "#16a34a",
                    "amber": "#d97706",
                    "rose": "#e11d48"
                }
            }),
        );
        let mut project_templates = BTreeMap::new();
        project_templates.insert(
            "numera_demo".into(),
            json!({
                "id": "numera_demo",
                "name": "Numera Demo Project",
                "builtin": true,
                "dependencies": [],
                "timebase": "24000/1001"
            }),
        );
        let mut shortcut_profiles = BTreeMap::new();
        shortcut_profiles.insert(
            "numera_default".into(),
            json!({
                "id": "numera_default",
                "name": "Numera Default",
                "builtin": true,
                "overrides": {}
            }),
        );
        Self {
            schema_version: 1,
            revision: 1,
            settings: default_settings(),
            label_presets,
            effect_presets: BTreeMap::new(),
            shortcut_profiles,
            shortcut_overrides: BTreeMap::new(),
            shortcut_undo: Vec::new(),
            shortcut_redo: Vec::new(),
            workspaces,
            panels,
            asset_arrangements: BTreeMap::new(),
            asset_view_presets: BTreeMap::new(),
            asset_columns: json!([
                {"id": "name", "label": "Name", "visible": true, "order": 0},
                {"id": "media_type", "label": "Type", "visible": true, "order": 1},
                {"id": "duration", "label": "Duration", "visible": true, "order": 2},
                {"id": "frame_rate", "label": "Frame Rate", "visible": true, "order": 3},
                {"id": "label", "label": "Label", "visible": true, "order": 4}
            ]),
            guides: Vec::new(),
            guide_presets: BTreeMap::new(),
            media_browser_prefs: json!({
                "favorites": [],
                "recents": [],
                "directory": "/",
                "filters": {},
                "sort": "name",
                "view_mode": "list"
            }),
            bins: BTreeMap::new(),
            search_bins: BTreeMap::new(),
            project_notes: BTreeMap::new(),
            project_templates,
            project_checkpoints: BTreeMap::new(),
            projects: BTreeMap::new(),
            project_history: BTreeMap::new(),
            project_redo: BTreeMap::new(),
            recovery_candidates: BTreeMap::new(),
            jobs: BTreeMap::new(),
            job_queues: BTreeMap::new(),
            ui_session: json!({
                "mode": "edit",
                "workspace_id": "editing",
                "locale": "en",
                "theme": "dark",
                "interface_zoom": 1.0,
                "fullscreen": false,
                "tool_id": "selection",
                "focused_panel": "timeline",
                "captions_visibility": "auto",
                "marker_filter": "all",
                "monitors": {},
                "monitor_overlays": {},
                "sequence_tabs": [],
                "source_tabs": [],
                "selection": [],
                "snapping": true,
                "targeting": { "source_patches": [], "destination_targets": [] },
                "track_heights": {},
                "viewport": { "scale": 1.0, "anchor_time": 0, "viewport_width": 1280 },
                "trim": { "selection": [], "playback_rate": 0.0, "active": false, "preview_generation": 0 }
            }),
            ui_events: Vec::new(),
            cache_leases: BTreeSet::new(),
            cache_entries: BTreeMap::new(),
            trim_clock_ticks: BTreeMap::new(),
        }
    }
}

impl AppWorkspaceState {
    pub(crate) fn bump(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    pub(crate) fn record_event(&mut self, command_id: &str, detail: Value) {
        self.ui_events.push(json!({
            "seq": self.ui_events.len() + 1,
            "command": command_id,
            "revision": self.revision,
            "detail": detail
        }));
        if self.ui_events.len() > 512 {
            let overflow = self.ui_events.len() - 512;
            self.ui_events.drain(0..overflow);
        }
    }
}

/// Execute any of the 153 canonical operations against `state`.
pub fn apply_operation(state: &mut AppWorkspaceState, id: &str, params: &Value) -> Result<Value> {
    if lookup(id).is_none() {
        return Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Operation '{id}' is not registered in app_workspace slice"),
        ));
    }
    if let Some(res) = handlers_core::handle(state, id, params) {
        return res;
    }
    if let Some(res) = handlers_presets::handle(state, id, params) {
        return res;
    }
    if let Some(res) = handlers_shortcuts::handle(state, id, params) {
        return res;
    }
    if let Some(res) = handlers_projects::handle(state, id, params) {
        return res;
    }
    if let Some(res) = handlers_ui_workspace::handle(state, id, params) {
        return res;
    }
    if let Some(res) = handlers_ui_views::handle(state, id, params) {
        return res;
    }
    Err(DomainError::new(
        "UNKNOWN_COMMAND",
        format!("No handler wired for '{id}'"),
    ))
}

pub(crate) fn str_arg<'a>(params: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| params.get(*key).and_then(Value::as_str))
}

pub(crate) fn opt_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params.get(key).and_then(Value::as_str)
}

pub(crate) fn bool_arg(params: &Value, keys: &[&str], default: bool) -> bool {
    keys.iter()
        .find_map(|key| params.get(*key).and_then(Value::as_bool))
        .unwrap_or(default)
}

pub(crate) fn u64_arg(params: &Value, keys: &[&str], default: u64) -> u64 {
    keys.iter()
        .find_map(|key| params.get(*key).and_then(Value::as_u64))
        .unwrap_or(default)
}

pub(crate) fn i64_arg(params: &Value, keys: &[&str], default: i64) -> i64 {
    keys.iter()
        .find_map(|key| params.get(*key).and_then(Value::as_i64))
        .unwrap_or(default)
}

pub(crate) fn f64_arg(params: &Value, keys: &[&str], default: f64) -> f64 {
    keys.iter()
        .find_map(|key| params.get(*key).and_then(Value::as_f64))
        .unwrap_or(default)
}

pub(crate) fn str_vec(params: &Value, key: &str) -> Vec<String> {
    params
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn slug_id(prefix: &str, name: &str, seq: u64) -> String {
    let mut slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    while slug.contains("__") {
        slug = slug.replace("__", "_");
    }
    let slug = slug.trim_matches('_');
    if slug.is_empty() {
        format!("{prefix}_{seq}")
    } else {
        format!("{prefix}_{slug}")
    }
}

pub(crate) fn merge_obj(target: &mut Value, patch: &Map<String, Value>) {
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    if let Some(obj) = target.as_object_mut() {
        for (k, v) in patch {
            obj.insert(k.clone(), v.clone());
        }
    }
}

pub(crate) fn ensure_session_obj(session: &mut Value) -> &mut Map<String, Value> {
    if !session.is_object() {
        *session = Value::Object(Map::new());
    }
    session.as_object_mut().expect("session is object")
}

pub(crate) fn session_field_mut<'a>(session: &'a mut Value, key: &str) -> &'a mut Value {
    let obj = ensure_session_obj(session);
    obj.entry(key.to_owned()).or_insert_with(|| json!({}))
}

pub(crate) fn non_empty_string(params: &Value, key: &str, fallback: &str) -> String {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}
