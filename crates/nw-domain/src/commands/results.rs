//! Output schemas associated with canonical command IDs.
use schemars::schema_for;
use serde_json::Value;

#[inline(never)]
pub(super) fn result_schema(id: &str) -> Option<Value> {
    use crate::projects::contracts::{self, EditResult};
    match id {
        crate::viewport::OPEN | crate::viewport::INSPECT => {
            Some(serde_json::to_value(schema_for!(crate::viewport::State)).expect("schema"))
        }
        crate::viewport::ATTACH => {
            Some(serde_json::to_value(schema_for!(crate::viewport::Attachment)).expect("schema"))
        }
        crate::viewport::DETACH => {
            Some(serde_json::to_value(schema_for!(crate::viewport::Detached)).expect("schema"))
        }
        crate::viewport::PAGE | crate::viewport::TRACK_HEIGHTS => {
            Some(serde_json::to_value(schema_for!(crate::viewport::Ack)).expect("schema"))
        }
        crate::projects::clipboard::APPLY_PICTURE_ATTRIBUTES => {
            Some(contracts::edit(EditResult::PictureAttributes))
        }
        "effects.add" | "effects.remove" => Some(contracts::edit(EditResult::Effect)),
        "effects.update" => Some(contracts::edit(EditResult::EffectUpdate)),
        crate::projects::transitions::ADD | crate::projects::transitions::REMOVE => {
            Some(contracts::edit(EditResult::Transition))
        }
        "config.import.ffmwiz" => Some(
            serde_json::to_value(schema_for!(crate::config_import::ImportReport)).expect("schema"),
        ),
        "media.analyze.volume" => Some(
            serde_json::to_value(schema_for!(crate::audio_analysis::VolumeMeasurement))
                .expect("schema"),
        ),
        "media.analyze.loudness" => Some(
            serde_json::to_value(schema_for!(crate::audio_analysis::LoudnessMeasurement))
                .expect("schema"),
        ),
        "media.analyze.reference" => Some(
            serde_json::to_value(schema_for!(crate::reference_metrics::Comparison))
                .expect("schema"),
        ),
        crate::reports::registered_inventory::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::reports::registered_inventory::Report))
                .expect("schema"),
        ),
        "media.analyze.stream" => Some(
            serde_json::to_value(schema_for!(crate::stream_observations::Report)).expect("schema"),
        ),
        crate::contact_sheet::COMMAND => {
            Some(serde_json::to_value(schema_for!(crate::contact_sheet::Export)).expect("schema"))
        }
        crate::cover_extract::COMMAND => {
            Some(serde_json::to_value(schema_for!(crate::cover_extract::Export)).expect("schema"))
        }
        crate::scene_analysis::COMMAND => {
            Some(serde_json::to_value(schema_for!(crate::scene_analysis::Report)).expect("schema"))
        }
        crate::scene_analysis::APPLY_COMMAND => Some(contracts::edit(EditResult::Scenes)),
        crate::scene_analysis::PLACE_COMMAND => Some(contracts::edit(EditResult::Place)),
        crate::video_signaling::inspect::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::video_signaling::inspect::Report))
                .expect("schema"),
        ),
        crate::video_signaling::estimate::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::video_signaling::estimate::Report))
                .expect("schema"),
        ),
        "media.analyze.audio_tracks" => Some(
            serde_json::to_value(schema_for!(crate::audio_analysis::AudioTrackReport))
                .expect("schema"),
        ),
        "media.encode"
        | "media.retime"
        | "media.join"
        | "audio.edit"
        | "audio.normalize"
        | "subtitles.burn"
        | "media.cut"
        | "streams.add"
        | "streams.replace"
        | "streams.extract"
        | "jobs.plan"
        | crate::cover_add::COMMAND
        | crate::cover_edit::REMOVE
        | crate::cover_edit::REPLACE
        | crate::video_signaling::COMMAND => {
            Some(serde_json::to_value(schema_for!(crate::views::PlanReview)).expect("schema"))
        }
        "streams.extract.batch_plan" | "media.split_plan" => Some(
            serde_json::to_value(schema_for!(crate::batches::BatchPlanReview)).expect("schema"),
        ),
        "media.encode_folder_plan"
        | "streams.clean.folder_batch_plan"
        | "streams.extract.folder_batch_plan" => Some(
            serde_json::to_value(schema_for!(crate::batches::FolderBatchReview)).expect("schema"),
        ),
        "interchange.edl.export" => {
            Some(serde_json::to_value(schema_for!(crate::interchange::EdlExport)).expect("schema"))
        }
        "interchange.otio.export" | "interchange.fcp7.export" | "interchange.fcpxml.export" => {
            Some(serde_json::to_value(schema_for!(crate::interchange::OtioExport)).expect("schema"))
        }
        "interchange.aaf.export" | "interchange.omf.export" => Some(
            serde_json::to_value(schema_for!(crate::interchange::BinaryTrackExport))
                .expect("schema"),
        ),
        "interchange.ale.export" => Some(
            serde_json::to_value(schema_for!(crate::interchange::ale::Export)).expect("schema"),
        ),
        "media.preview_frame" => {
            Some(serde_json::to_value(schema_for!(crate::preview::Frame)).expect("schema"))
        }
        crate::preview::OBSERVE_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::preview::ObservationResult)).expect("schema"),
        ),
        crate::gif_export::COMMAND => {
            Some(serde_json::to_value(schema_for!(crate::gif_export::Export)).expect("schema"))
        }
        crate::preview::FRAME_EXPORT_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::preview::InlineObservation)).expect("schema"),
        ),
        "previews.source_segment" => {
            Some(serde_json::to_value(schema_for!(crate::preview::SourceSegment)).expect("schema"))
        }
        crate::preview::PROGRAM_SEGMENT_COMMAND => {
            Some(serde_json::to_value(schema_for!(crate::preview::ProgramSegment)).expect("schema"))
        }
        crate::preview::PROGRAM_PLAYBACK_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::preview::ProgramPlaybackManifest))
                .expect("schema"),
        ),
        "timeline.preview_frame" => {
            Some(serde_json::to_value(schema_for!(crate::preview::TimelineFrame)).expect("schema"))
        }
        crate::shortcuts::INSPECT | crate::shortcuts::UPDATE => {
            Some(serde_json::to_value(schema_for!(crate::shortcuts::View)).expect("schema"))
        }
        crate::scopes::COMMAND => {
            Some(serde_json::to_value(schema_for!(crate::scopes::ScopeResult)).expect("schema"))
        }
        crate::scopes::STATISTICS_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::scopes::StatisticsResult)).expect("schema"),
        ),
        "capabilities.inspect" | "capabilities.refresh" => Some(
            serde_json::to_value(schema_for!(crate::capabilities::CapabilityReport))
                .expect("schema"),
        ),
        "capabilities.clear" => Some(
            serde_json::to_value(schema_for!(crate::capabilities::ClearResult)).expect("schema"),
        ),
        crate::gpu_accel::STATUS_COMMAND | crate::gpu_accel::CONFIGURE_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::gpu_accel::GpuStatusReport)).expect("schema"),
        ),
        crate::gpu_accel::BENCHMARK_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::gpu_accel::GpuBenchmarkReport))
                .expect("schema"),
        ),
        crate::formats::LIST_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::formats::FormatsListOutput)).expect("schema"),
        ),
        crate::preferences::GET_COMMAND | crate::preferences::SET_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::preferences::StudioPreferences))
                .expect("schema"),
        ),
        crate::donor_tools::QUICK_PLAN_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::donor_tools::QuickOutputSpec)).expect("schema"),
        ),
        crate::effect_catalog::LIST_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::effect_catalog::ListResult)).expect("schema"),
        ),
        crate::effect_catalog::INSPECT_COMMAND => Some(
            serde_json::to_value(schema_for!(crate::effect_catalog::EffectSummary))
                .expect("schema"),
        ),
        "chapters.inspect" => {
            Some(serde_json::to_value(schema_for!(crate::chapters::Inventory)).expect("schema"))
        }
        "chapters.wave_cues" => Some(
            serde_json::to_value(schema_for!(crate::chapters::WaveCueInventory)).expect("schema"),
        ),
        "chapters.export" => {
            Some(serde_json::to_value(schema_for!(crate::chapters::Export)).expect("schema"))
        }
        "timeline.render" => {
            Some(serde_json::to_value(schema_for!(crate::media::MediaPlanV1)).expect("schema"))
        }
        crate::projects::mix_peak::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::mix_peak::Review)).expect("schema"),
        ),
        "timeline.render_mixed" => {
            Some(serde_json::to_value(schema_for!(crate::media::MediaPlanV2)).expect("schema"))
        }
        "maintenance.media_v2.plan" => Some(
            serde_json::to_value(schema_for!(crate::maintenance::media_v2::EnablementPlanV2))
                .expect("schema"),
        ),
        "maintenance.promotion.plan" => Some(crate::maintenance::promotion::result_schema()),
        "maintenance.initialization.plan" => Some(
            serde_json::to_value(schema_for!(
                crate::maintenance::media_lifecycle::MediaInitializationPlan
            ))
            .expect("schema"),
        ),
        "maintenance.promotion.restore.plan"
        | "maintenance.initialization.restore.plan"
        | "maintenance.media_v2.restore.plan" => Some(
            serde_json::to_value(schema_for!(
                crate::maintenance::media_lifecycle::GenerationRestorationPlan
            ))
            .expect("schema"),
        ),
        "projects.create" => Some(
            serde_json::to_value(schema_for!(crate::projects::views::ProjectCreateResult))
                .expect("schema"),
        ),
        "projects.list" => Some(contracts::catalog()),
        crate::projects::notes::GET => {
            Some(serde_json::to_value(schema_for!(crate::projects::notes::Note)).expect("schema"))
        }
        crate::projects::notes::UPDATE
        | crate::projects::captions::UPDATE
        | crate::projects::captions::SPLIT
        | crate::projects::captions::RETIME
        | crate::projects::captions::MERGE
        | crate::projects::captions::REMOVE
        | crate::projects::captions::ADD
        | crate::projects::captions::MOVE => Some(contracts::edit(EditResult::Move)),
        crate::projects::relink::REVIEW => Some(
            serde_json::to_value(schema_for!(crate::projects::relink::Review)).expect("schema"),
        ),
        crate::projects::relink::APPLY => Some(contracts::edit(EditResult::Relink)),
        crate::projects::captions::EXPORT | crate::projects::captions::EXPORT_VTT => Some(
            serde_json::to_value(schema_for!(crate::projects::captions::Sidecar)).expect("schema"),
        ),
        crate::projects::asset_log::INSPECT => Some(
            serde_json::to_value(schema_for!(crate::projects::asset_log::Observation))
                .expect("schema"),
        ),
        crate::projects::asset_log::UPDATE
        | crate::projects::asset_labels::UPDATE
        | crate::projects::source_timecode::UPDATE => Some(contracts::edit(EditResult::Move)),
        crate::events::LIST => {
            Some(serde_json::to_value(schema_for!(crate::events::Page)).expect("schema"))
        }
        crate::events::CLEAR => {
            Some(serde_json::to_value(schema_for!(crate::events::Cleared)).expect("schema"))
        }
        "projects.inspect" => Some(contracts::inspect(false)),
        crate::projects::package_plan::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::package_plan::Preview))
                .expect("schema"),
        ),
        crate::projects::asset_query::COMMAND => Some(contracts::bin_page()),
        crate::projects::asset_presets::LIST
        | crate::projects::asset_presets::SAVE
        | crate::projects::asset_presets::RENAME
        | crate::projects::asset_presets::REMOVE => Some(
            serde_json::to_value(schema_for!(crate::projects::asset_presets::Catalog))
                .expect("schema"),
        ),
        "sequences.inspect" => Some(contracts::inspect(true)),
        "bins.add" => Some(contracts::edit(EditResult::Bin)),
        crate::projects::BIN_UPDATE => Some(contracts::edit(EditResult::BinUpdate)),
        "sequences.create" | crate::projects::subsequence::COMMAND => {
            Some(contracts::edit(EditResult::Sequence))
        }
        crate::projects::clip_rename::COMMAND => Some(contracts::edit(EditResult::ClipRename)),
        "clips.place" => Some(contracts::edit(EditResult::Place)),
        crate::projects::import_place::COMMAND => Some(contracts::edit(EditResult::ImportPlace)),
        "clips.place_patched" => Some(contracts::edit(EditResult::PlacePatched)),
        crate::projects::clipboard::COPY => Some(
            serde_json::to_value(schema_for!(crate::projects::clipboard::Capture)).expect("schema"),
        ),
        crate::projects::clipboard::DUPLICATE => Some(contracts::edit(EditResult::Duplicate)),
        "interchange.edl.import"
        | "interchange.otio.import"
        | "interchange.fcp7.import"
        | "interchange.fcpxml.import"
        | "interchange.aaf.import"
        | "interchange.omf.import" => Some(contracts::edit(EditResult::ImportCuts)),
        "clips.move"
        | "clips.trim"
        | "clips.slip"
        | "clips.roll"
        | "clips.slide"
        | "clips.set_locked"
        | crate::projects::clip_participation::COMMAND
        | "tracks.set_enabled"
        | "tracks.set_locked"
        | "timeline.remove_gap"
        | "mixer.set_track_gain"
        | crate::projects::clip_gain::COMMAND => Some(contracts::edit(EditResult::Move)),
        "clips.link" => Some(contracts::edit(EditResult::Link)),
        "clips.unlink" => Some(contracts::edit(EditResult::Unlink)),
        "clips.split" | crate::projects::add_edit::COMMAND => {
            Some(contracts::edit(EditResult::Split))
        }
        "clips.remove" | "clips.join_through_edit" | crate::projects::track_remove::COMMAND => {
            Some(contracts::edit(EditResult::Remove))
        }
        crate::projects::through_edits::JOIN => Some(contracts::edit(EditResult::JoinThroughEdits)),
        "markers.place" => Some(contracts::edit(EditResult::Marker)),
        crate::projects::MARKER_UPDATE => Some(contracts::edit(EditResult::MarkerUpdate)),
        "markers.remove" => Some(contracts::edit(EditResult::Remove)),
        crate::projects::source_availability::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::source_availability::Report))
                .expect("schema"),
        ),
        crate::projects::source_timecode::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::source_timecode::Report))
                .expect("schema"),
        ),
        crate::projects::frame_match::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::frame_match::Match)).expect("schema"),
        ),
        crate::projects::reverse_match::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::reverse_match::Match))
                .expect("schema"),
        ),
        crate::projects::through_edits::COMMAND => {
            let mut schema =
                serde_json::to_value(schema_for!(crate::projects::through_edits::Matches))
                    .expect("schema");
            schema["properties"]["candidates"]["maxItems"] =
                serde_json::json!(crate::projects::through_edits::MAX_SCANNED_CLIPS - 1);
            Some(schema)
        }
        crate::projects::marker_csv::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::marker_csv::Export)).expect("schema"),
        ),
        crate::projects::marker_navigation::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::marker_navigation::Neighbor))
                .expect("schema"),
        ),
        crate::projects::gap_navigation::COMMAND => Some(
            serde_json::to_value(schema_for!(crate::projects::gap_navigation::Neighbor))
                .expect("schema"),
        ),
        "markers.wave_projection" => Some(
            serde_json::to_value(schema_for!(crate::projects::wave_projection::Projection))
                .expect("schema"),
        ),
        "history.undo" | "history.redo" => Some(contracts::edit(EditResult::History)),
        _ => None,
    }
}
