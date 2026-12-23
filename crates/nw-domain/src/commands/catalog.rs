//! Canonical descriptor construction and stable discovery ordering.
use super::{Descriptor, StateClass, canonical_order, project_context, results::result_schema};
use schemars::{JsonSchema, schema_for};

macro_rules! row {
    ($id:expr, $label:literal, $class:ident, $params:ty) => {
        $crate::commands::catalog::descriptor_for::<$params>(
            $id,
            $label,
            $crate::commands::StateClass::$class,
        )
    };
}

mod projects;
mod runtime;

fn descriptor_for<P: JsonSchema>(id: &str, label: &str, state_class: StateClass) -> Descriptor {
    Descriptor {
        descriptor_schema_version: 2,
        id: id.into(),
        version: 1,
        label: label.into(),
        state_class,
        qualification: "development_only; five-surface/package qualification pending".into(),
        params_schema: crate::projects::contracts::input_schema(
            id,
            serde_json::to_value(schema_for!(P)).expect("schema"),
        ),
        result_schema: result_schema(id),
        authorization_requirements: crate::projects::authorization::requirements(id),
        project_context: project_context(id),
    }
}

fn build_registry() -> Vec<Descriptor> {
    projects::rows()
        .into_iter()
        .chain(runtime::rows())
        .collect()
}

fn registered_descriptors() -> &'static [Descriptor] {
    static DESCRIPTORS: std::sync::OnceLock<Vec<Descriptor>> = std::sync::OnceLock::new();
    DESCRIPTORS.get_or_init(build_registry)
}

pub fn registry() -> Vec<Descriptor> {
    registered_descriptors().to_vec()
}

pub fn descriptor(id: &str) -> Option<Descriptor> {
    registered_descriptors()
        .iter()
        .find(|entry| entry.id == id)
        .cloned()
}
pub fn is_registered(id: &str) -> bool {
    registered_descriptors().iter().any(|entry| entry.id == id)
}

/// The single active-handler set; planned DTOs remain separate from offered tools.
pub const ACTIVE_COMMANDS: &[&str] = &[
    // Keep the discovery tools on the first MCP page as the registry grows.
    "commands.list",
    "commands.schema",
    "projects.list",
    "projects.create",
    "projects.inspect",
    crate::projects::package_plan::COMMAND,
    "bins.add",
    crate::projects::BIN_UPDATE,
    crate::projects::asset_query::COMMAND,
    crate::projects::asset_presets::LIST,
    crate::projects::asset_presets::SAVE,
    crate::projects::asset_presets::RENAME,
    crate::projects::asset_presets::REMOVE,
    crate::projects::notes::GET,
    crate::projects::notes::UPDATE,
    crate::projects::asset_labels::UPDATE,
    crate::projects::source_availability::COMMAND,
    crate::projects::source_timecode::COMMAND,
    crate::projects::source_timecode::UPDATE,
    crate::projects::asset_log::INSPECT,
    crate::projects::asset_log::UPDATE,
    crate::projects::relink::REVIEW,
    crate::projects::relink::APPLY,
    crate::projects::captions::EXPORT,
    crate::projects::captions::EXPORT_VTT,
    crate::projects::captions::UPDATE,
    crate::projects::captions::SPLIT,
    crate::projects::captions::RETIME,
    crate::projects::captions::MERGE,
    crate::projects::captions::REMOVE,
    crate::projects::captions::ADD,
    crate::projects::captions::MOVE,
    "sequences.inspect",
    "sequences.create",
    crate::projects::subsequence::COMMAND,
    "timeline.render",
    "timeline.preview_frame",
    crate::preview::FRAME_EXPORT_COMMAND,
    crate::gif_export::COMMAND,
    crate::scopes::COMMAND,
    crate::scopes::STATISTICS_COMMAND,
    "timeline.render_mixed",
    crate::projects::mix_peak::COMMAND,
    "timeline.remove_gap",
    "interchange.edl.export",
    "interchange.edl.import",
    "interchange.otio.export",
    "interchange.otio.import",
    "interchange.fcp7.export",
    "interchange.fcp7.import",
    "interchange.fcpxml.export",
    "interchange.fcpxml.import",
    "interchange.aaf.export",
    "interchange.aaf.import",
    "interchange.omf.export",
    "interchange.omf.import",
    "clips.place",
    crate::shortcuts::INSPECT,
    crate::shortcuts::UPDATE,
    crate::events::LIST,
    crate::events::CLEAR,
    crate::viewport::OPEN,
    crate::viewport::INSPECT,
    crate::viewport::ATTACH,
    crate::viewport::DETACH,
    crate::viewport::PAGE,
    crate::viewport::TRACK_HEIGHTS,
    "clips.place_patched",
    "clips.move",
    crate::projects::clip_rename::COMMAND,
    crate::projects::clipboard::COPY,
    crate::projects::clipboard::DUPLICATE,
    "clips.link",
    "clips.unlink",
    "clips.split",
    crate::projects::add_edit::COMMAND,
    "clips.join_through_edit",
    crate::projects::through_edits::JOIN,
    "clips.trim",
    "clips.slip",
    "clips.roll",
    "clips.slide",
    "clips.set_locked",
    crate::projects::clip_participation::COMMAND,
    "tracks.set_enabled",
    "tracks.set_locked",
    crate::projects::track_remove::COMMAND,
    "mixer.set_track_gain",
    crate::projects::clip_gain::COMMAND,
    crate::projects::clipboard::APPLY_PICTURE_ATTRIBUTES,
    "effects.add",
    "effects.update",
    "effects.remove",
    crate::projects::transitions::ADD,
    crate::projects::transitions::REMOVE,
    "clips.remove",
    "markers.place",
    crate::projects::MARKER_UPDATE,
    "markers.remove",
    crate::scene_analysis::APPLY_COMMAND,
    crate::scene_analysis::PLACE_COMMAND,
    crate::projects::reverse_match::COMMAND,
    crate::projects::frame_match::COMMAND,
    crate::projects::through_edits::COMMAND,
    "markers.wave_projection",
    crate::projects::marker_csv::COMMAND,
    crate::projects::marker_navigation::COMMAND,
    crate::projects::gap_navigation::COMMAND,
    "history.undo",
    "history.redo",
    "maintenance.plan",
    "maintenance.migrate",
    "maintenance.inspect",
    "maintenance.promotion.plan",
    "maintenance.promotion.accept",
    "maintenance.promotion.inspect",
    "maintenance.promotion.restore.plan",
    "maintenance.promotion.restore.accept",
    "maintenance.promotion.restore.inspect",
    "maintenance.initialization.plan",
    "maintenance.media_v2.plan",
    "maintenance.media_v2.accept",
    "maintenance.media_v2.restore.plan",
    "maintenance.media_v2.restore.accept",
    "maintenance.media_v2.restore.inspect",
    "maintenance.initialization.accept",
    "maintenance.initialization.inspect",
    "maintenance.initialization.restore.plan",
    "maintenance.initialization.restore.accept",
    "maintenance.initialization.restore.inspect",
    "streams.clean.batch_plan",
    "streams.clean.folder_batch_plan",
    "batches.plan_inspect",
    "batches.submit",
    "batches.list",
    "batches.inspect",
    "batches.cancel",
    "artifacts.list",
    "artifacts.manifest",
    "artifacts.read_chunk",
    "logs.status",
    "streams.clean.resolve",
    "config.import.ffmwiz",
    "streams.clean.report",
    "access.replay_scope.create",
    "access.profiles.put",
    "access.profiles.create",
    "access.profiles.update",
    "access.profiles.inspect",
    "access.tokens.issue",
    "access.tokens.revoke",
    "access.profiles.list",
    "access.credentials.issue",
    "media.probe",
    "media.cut",
    "media.encode_folder_plan",
    "media.encode",
    "media.retime",
    "media.join",
    "subtitles.burn",
    "media.split_plan",
    "media.analyze.volume",
    "media.analyze.loudness",
    "audio.edit",
    "audio.normalize",
    "media.analyze.reference",
    "media.analyze.stream",
    crate::contact_sheet::COMMAND,
    crate::cover_extract::COMMAND,
    crate::cover_add::COMMAND,
    crate::cover_edit::REMOVE,
    crate::cover_edit::REPLACE,
    crate::reports::registered_inventory::COMMAND,
    crate::scene_analysis::COMMAND,
    "media.analyze.audio_tracks",
    "media.preview_frame",
    crate::preview::OBSERVE_COMMAND,
    "previews.source_segment",
    crate::preview::PROGRAM_SEGMENT_COMMAND,
    crate::preview::PROGRAM_PLAYBACK_COMMAND,
    "capabilities.inspect",
    "capabilities.refresh",
    "capabilities.clear",
    crate::gpu_accel::STATUS_COMMAND,
    crate::gpu_accel::CONFIGURE_COMMAND,
    crate::gpu_accel::BENCHMARK_COMMAND,
    "chapters.inspect",
    "chapters.wave_cues",
    "chapters.export",
    "interchange.ale.export",
    "chapters.remove",
    "chapters.import",
    "disposition.patch",
    "metadata.patch",
    crate::video_signaling::COMMAND,
    crate::video_signaling::inspect::COMMAND,
    crate::video_signaling::estimate::COMMAND,
    "assets.register",
    crate::projects::import_place::COMMAND,
    "assets.register_folder",
    "assets.folder_inspect",
    "assets.list",
    "assets.inspect",
    "assets.output_suggest",
    "streams.clean",
    "streams.add",
    "streams.replace",
    "streams.extract",
    "streams.extract.batch_plan",
    "streams.extract.folder_batch_plan",
    "plans.inspect",
    "jobs.plan",
    "jobs.submit",
    "jobs.inspect",
    "jobs.list",
    "jobs.cancel",
];
pub fn active_registry() -> Vec<Descriptor> {
    registered_descriptors()
        .iter()
        .filter(|descriptor| ACTIVE_COMMANDS.contains(&descriptor.id.as_str()))
        .cloned()
        .collect()
}
pub fn registry_fingerprint() -> String {
    static FINGERPRINT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FINGERPRINT
        .get_or_init(|| {
            use sha2::{Digest, Sha256};
            let value = canonical_order(
                serde_json::to_value(active_registry()).expect("registry serializes"),
            );
            hex::encode(Sha256::digest(
                serde_json::to_vec(&value).expect("registry serializes"),
            ))
        })
        .clone()
}
