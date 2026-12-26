//! Owner, asset, media and execution commands.
use super::Descriptor;
use crate::commands::{
    CleanInput, Empty, ExtractInput, IdInput, PathInput, ResolveInput, SubmissionInput,
};

pub(super) fn rows() -> Vec<Descriptor> {
    descriptor_vec![
        row!(
            "maintenance.plan",
            "Review an idle schema2 generation migration",
            Query,
            Empty
        ),
        row!(
            "maintenance.migrate",
            "Accept a reviewed generation migration exactly once",
            DurableMutation,
            crate::maintenance::MigrationSubmitInput
        ),
        row!(
            "maintenance.inspect",
            "Inspect an accepted owner migration",
            Query,
            IdInput
        ),
        row!(
            "maintenance.promotion.plan",
            "Review an adopted compatible source for MediaV1; native owner only",
            Query,
            Empty
        ),
        row!(
            "maintenance.promotion.accept",
            "Accept the reviewed media promotion",
            DurableMutation,
            crate::maintenance::media_lifecycle::PromotionSubmitInput
        ),
        row!(
            "maintenance.promotion.inspect",
            "Inspect accepted media promotion",
            Query,
            IdInput
        ),
        row!(
            "maintenance.promotion.restore.plan",
            "Review stopped restoration before media adoption",
            Query,
            IdInput
        ),
        row!(
            "maintenance.promotion.restore.accept",
            "Accept reviewed stopped restoration",
            DurableMutation,
            crate::maintenance::media_lifecycle::RestorationSubmitInput
        ),
        row!(
            "maintenance.promotion.restore.inspect",
            "Inspect accepted stopped restoration",
            Query,
            IdInput
        ),
        row!(
            "maintenance.initialization.plan",
            "Review a trusted compatible zero-revision baseline",
            Query,
            Empty
        ),
        row!(
            "maintenance.media_v2.plan",
            "Review the exact current MediaV1 source for mixed-media enablement; native owner only",
            Query,
            crate::maintenance::media_v2::EnablementReviewV2
        ),
        row!(
            "maintenance.media_v2.accept",
            "Accept the reviewed mixed-media enablement; native owner only",
            DurableMutation,
            crate::maintenance::media_v2::EnablementSubmitV2
        ),
        row!(
            "maintenance.media_v2.restore.plan",
            "Review restoration from an unadopted mixed generation to its stopped MediaV1 source",
            Query,
            IdInput
        ),
        row!(
            "maintenance.media_v2.restore.accept",
            "Accept the reviewed stopped MediaV1 restoration; native owner only",
            DurableMutation,
            crate::maintenance::media_lifecycle::RestorationSubmitInput
        ),
        row!(
            "maintenance.media_v2.restore.inspect",
            "Inspect an accepted MediaV1 restoration; native owner only",
            Query,
            IdInput
        ),
        row!(
            "maintenance.initialization.accept",
            "Accept reviewed zero-revision media initialization",
            DurableMutation,
            crate::maintenance::media_lifecycle::InitializationSubmitInput
        ),
        row!(
            "maintenance.initialization.inspect",
            "Inspect accepted media initialization",
            Query,
            IdInput
        ),
        row!(
            "maintenance.initialization.restore.plan",
            "Review stopped zero-revision baseline restoration",
            Query,
            IdInput
        ),
        row!(
            "maintenance.initialization.restore.accept",
            "Accept reviewed zero-revision baseline restoration",
            DurableMutation,
            crate::maintenance::media_lifecycle::RestorationSubmitInput
        ),
        row!(
            "maintenance.initialization.restore.inspect",
            "Inspect accepted zero-revision restoration",
            Query,
            IdInput
        ),
        row!(
            "streams.clean.batch_plan",
            "Review every explicit cleanup batch candidate",
            Query,
            crate::batches::CleanBatchInput
        ),
        row!(
            "streams.clean.folder_batch_plan",
            "Review cleanup from a retained folder snapshot in a separate output directory",
            Query,
            crate::batches::CleanFolderBatchInput
        ),
        row!(
            "batches.plan_inspect",
            "Inspect an authorized frozen cleanup batch",
            Query,
            IdInput
        ),
        row!(
            "batches.submit",
            "Atomically accept reviewed child jobs with one receipt",
            DurableMutation,
            crate::batches::SubmitBatchInput
        ),
        row!(
            "batches.list",
            "List authorized accepted batch identities",
            Query,
            crate::views::PageInput
        ),
        row!(
            "batches.inspect",
            "Inspect current authorized batch member outcomes",
            Query,
            IdInput
        ),
        row!(
            "batches.cancel",
            "Journal cancellation requests for controllable batch members",
            DurableMutation,
            IdInput
        ),
        row!(
            "artifacts.list",
            "List current job-readable artifact manifests",
            Query,
            crate::views::PageInput
        ),
        row!(
            "artifacts.manifest",
            "Inspect an authorized published artifact",
            Query,
            crate::artifacts::ManifestInput
        ),
        row!(
            "artifacts.read_chunk",
            "Read a bounded verified artifact byte range",
            Query,
            crate::artifacts::ChunkInput
        ),
        row!(
            "logs.status",
            "Inspect bounded protected owner logging status",
            Query,
            Empty
        ),
        row!(
            "access.profiles.create",
            "Create a named operational access profile",
            DurableMutation,
            crate::access::ProfileCreateInput
        ),
        row!(
            "access.profiles.update",
            "Replace an access policy at an exact revision",
            DurableMutation,
            crate::access::ProfileInput
        ),
        row!(
            "access.profiles.inspect",
            "Inspect one explicit access policy",
            Query,
            crate::access::ProfileNameInput
        ),
        row!(
            "access.tokens.issue",
            "Issue an audience-bound credential for private file delivery",
            Bootstrap,
            crate::access::TokenIssueInput
        ),
        row!(
            "access.tokens.revoke",
            "Revoke one credential without changing principal identity",
            DurableMutation,
            crate::access::TokenRevokeInput
        ),
        row!(
            "access.profiles.put",
            "Create or revise an explicit access profile",
            DurableMutation,
            crate::access::ProfileInput
        ),
        row!(
            "access.profiles.list",
            "Inspect configured access profiles",
            Query,
            Empty
        ),
        row!(
            "access.credentials.issue",
            "Issue a scoped credential",
            Bootstrap,
            crate::access::CredentialInput
        ),
        row!(
            "assets.list",
            "Page authorized asset summaries in a bounded snapshot",
            Query,
            crate::views::PageInput
        ),
        row!(
            "assets.inspect",
            "Inspect one authorized registered asset",
            Query,
            IdInput
        ),
        row!(
            "assets.output_suggest",
            "Suggest an authorized new cleanup output",
            Query,
            IdInput
        ),
        row!(
            "jobs.list",
            "Page authorized job summaries in a bounded snapshot",
            Query,
            crate::views::PageInput
        ),
        row!(
            "commands.list",
            "Discover implemented development commands",
            Query,
            Empty
        ),
        row!(
            "commands.schema",
            "Inspect a command parameter schema",
            Query,
            IdInput
        ),
        row!(
            "access.replay_scope.create",
            "Create own bounded replay scope",
            Bootstrap,
            Empty
        ),
        row!(
            "media.probe",
            "Probe an explicitly authorized native input",
            Query,
            PathInput
        ),
        row!(
            "media.cut",
            "Review a Matroska keyframe copy cut or a bounded exact-frame FFV1 picture cut",
            Query,
            crate::packet_cut::CutInput
        ),
        row!(
            "subtitles.burn",
            "Review text captions with the offline font, explicit SDR policy and original audio selection",
            Query,
            crate::subtitle_burn::BurnInput
        ),
        row!(
            "media.encode_folder_plan",
            "Review H.264, HEVC or AV1 export of a retained folder into a separate directory",
            Query,
            crate::avc_export::FolderEncodeInput
        ),
        row!(
            "media.encode",
            "Review SDR video export with original picture timing and typed CPU or required NVIDIA compute settings",
            Query,
            crate::avc_export::EncodeInput
        ),
        row!(
            "media.retime",
            "Review bounded lossless picture retime or reversal with an exact variable-rate clock",
            Query,
            crate::video_retime::RetimeInput
        ),
        row!(
            "media.join",
            "Review a strict packet-copy join of ordered compatible Matroska inputs",
            Query,
            crate::media_join::JoinInput
        ),
        row!(
            "media.split_plan",
            "Review two to sixteen packet-copy ranges in one registered Matroska source",
            Query,
            crate::packet_cut::SplitInput
        ),
        row!(
            "capabilities.inspect",
            "Inspect the component fingerprint and cached observations",
            Query,
            crate::capabilities::InspectInput
        ),
        row!(
            "media.preview_frame",
            "Decode one bounded frame from a registered video stream",
            Query,
            crate::preview::FrameInput
        ),
        row!(
            "previews.observe",
            "Observe a lossless inline frame or original PCM audio interval",
            Query,
            crate::preview::ObserveInput
        ),
        row!(
            "previews.source_segment",
            "Prepare a temporary 2-second browser segment from selected registered SDR streams",
            Query,
            crate::preview::SourceSegmentInput
        ),
        row!(
            "previews.program_segment",
            "Prepare a bounded browser playback window from the selected project revision",
            Query,
            crate::preview::ProgramSegmentInput
        ),
        row!(
            "previews.program_playback",
            "Describe the authenticated continuous program stream at a committed project revision. Program playback supports up to 60 fps and plays complete 48 kHz stereo samples inside the exact selected range.",
            Query,
            crate::preview::ProgramSegmentInput
        ),
        row!(
            "media.analyze.volume",
            "Measure peak and RMS for an explicitly selected registered audio stream",
            Query,
            crate::audio_analysis::VolumeInput
        ),
        row!(
            "media.analyze.loudness",
            "Measure EBU R128 integrated loudness, true peak, range and gate on one registered audio stream",
            Query,
            crate::audio_analysis::VolumeInput
        ),
        row!(
            "audio.edit",
            "Review ordered signed 16-bit PCM or FLAC cuts, reversal and tempo for WAVE or Matroska FLAC",
            Query,
            crate::audio_edit::EditInput
        ),
        row!(
            "audio.normalize",
            "Review independently measured two-pass loudness for selected original PCM tracks",
            Query,
            crate::audio_normalization::NormalizeInput
        ),
        row!(
            "media.analyze.reference",
            "Measure RGB PSNR and SSIM for aligned windows from two registered video streams",
            Query,
            crate::reference_metrics::CompareInput
        ),
        row!(
            crate::reports::registered_inventory::COMMAND,
            "Prepare the registered source inventory as HTML, text, or JSON",
            Query,
            crate::reports::registered_inventory::Input
        ),
        row!(
            "media.analyze.stream",
            "Read a page of packet or decoded frame observations from a registered stream",
            Query,
            crate::stream_observations::Input
        ),
        row!(
            crate::contact_sheet::COMMAND,
            "Measure five exact source samples and prepare a PNG contact sheet",
            Query,
            crate::contact_sheet::Input
        ),
        row!(
            crate::cover_extract::COMMAND,
            "Extract one original cover from a Matroska or MP4-family source",
            Query,
            crate::cover_extract::Input
        ),
        row!(
            crate::cover_add::COMMAND,
            "Review adding one registered image as a Matroska or MP4 cover",
            Query,
            crate::cover_add::Input
        ),
        row!(
            crate::cover_edit::REMOVE,
            "Review removing the selected original cover in a supported Matroska or MP4 source",
            Query,
            crate::cover_edit::RemoveInput
        ),
        row!(
            crate::cover_edit::REPLACE,
            "Review replacing the selected original cover in a supported Matroska or MP4 source",
            Query,
            crate::cover_edit::ReplaceInput
        ),
        row!(
            "analysis.scenes.plan",
            "Inspect FFmpeg scene candidates on an exact registered video clock",
            Query,
            crate::scene_analysis::Input
        ),
        row!(
            "media.analyze.audio_tracks",
            "Compare decoded audio signatures for selected registered streams",
            Query,
            crate::audio_analysis::TrackSelection
        ),
        row!(
            "capabilities.refresh",
            "Observe FFmpeg declarations, check a software round trip or explicitly probe NVENC as owner",
            Query,
            crate::capabilities::RefreshInput
        ),
        row!(
            "capabilities.clear",
            "Clear the in-memory component report for one fingerprint",
            Query,
            crate::capabilities::ClearInput
        ),
        row!(
            crate::gpu_accel::STATUS_COMMAND,
            "Inspect active GPU backend, zero-copy readiness, and hardware filter/encoder inventory",
            Query,
            crate::gpu_accel::GpuStatusInput
        ),
        row!(
            crate::gpu_accel::CONFIGURE_COMMAND,
            "Configure GPU acceleration policy across playback, decode, filters, render, and encode",
            Query,
            crate::gpu_accel::GpuConfigureInput
        ),
        row!(
            crate::gpu_accel::BENCHMARK_COMMAND,
            "Benchmark verified GPU encode pipeline versus CPU baseline on the local FFmpeg build",
            Query,
            crate::gpu_accel::GpuBenchmarkInput
        ),
        row!(
            crate::effect_catalog::LIST_COMMAND,
            "Browse and filter all 481 canonical Annex B effect capabilities",
            Query,
            crate::effect_catalog::ListInput
        ),
        row!(
            crate::effect_catalog::INSPECT_COMMAND,
            "Inspect one canonical effect descriptor, FFmpeg route, and disposition",
            Query,
            crate::effect_catalog::InspectInput
        ),
        row!(
            crate::effect_catalog::PLAN_COMMAND,
            "Lower one canonical effect capability into an FFmpeg filter chain with GPU policy",
            Query,
            crate::effect_catalog::PlanInput
        ),
        row!(
            crate::effect_catalog::APPLY_COMMAND,
            "Validate and lower a catalog effect for attachment to a project clip",
            Query,
            crate::effect_catalog::ApplyInput
        ),
        row!(
            "assets.register",
            "Register a native source or verified intake",
            DurableMutation,
            crate::ingest::RegisterInput
        ),
        row!(
            crate::projects::import_place::COMMAND,
            "Import one verified media file and place a physical stream in one project edit",
            DurableMutation,
            crate::projects::import_place::Input
        ),
        row!(
            "assets.register_folder",
            "Register a bounded native folder snapshot with per-file outcomes",
            DurableMutation,
            crate::ingest::RegisterFolderInput
        ),
        row!(
            "assets.folder_inspect",
            "Inspect an immutable creator-scoped folder intake snapshot",
            Query,
            IdInput
        ),
        row!(
            "streams.clean.resolve",
            "Resolve MuxCls selection without I/O",
            Query,
            ResolveInput
        ),
        row!(
            "config.import.ffmwiz",
            "Import a bounded FFmWiz configuration and report typed settings and diagnostics",
            Query,
            crate::config_import::ImportRequest
        ),
        row!(
            "chapters.inspect",
            "Inspect exact chapter times and tags from a registered probe",
            Query,
            IdInput
        ),
        row!(
            "chapters.wave_cues",
            "Inspect original RIFF WAVE or RF64 cue offsets, region lengths and labels",
            Query,
            IdInput
        ),
        row!(
            "chapters.export",
            "Export an original or retimed FFmetadata chapter document with its content digest",
            Query,
            crate::chapters::ExportInput
        ),
        row!(
            "interchange.ale.export",
            "Export an Avid Log Exchange document for authorized registered assets",
            Query,
            crate::interchange::ale::Input
        ),
        row!(
            "chapters.remove",
            "Review a stream-copy cleanup plan that removes chapters",
            Query,
            crate::chapters::RemoveInput
        ),
        row!(
            "chapters.import",
            "Review a chapter replacement from a bounded FFmetadata document",
            Query,
            crate::chapters::ImportInput
        ),
        row!(
            "disposition.patch",
            "Review a stream-copy plan with explicit audio or subtitle dispositions",
            Query,
            crate::dispositions::PatchInput
        ),
        row!(
            "metadata.patch",
            "Review a stream-copy plan for selected container or stream tags",
            Query,
            crate::metadata::PatchInput
        ),
        row!(
            crate::video_signaling::inspect::COMMAND,
            "Read registered declarations for one original video stream",
            Query,
            crate::video_signaling::inspect::Input
        ),
        row!(
            crate::video_signaling::estimate::COMMAND,
            "Sample decoded original 8-bit video for range evidence without converting its code values",
            Query,
            crate::video_signaling::estimate::Input
        ),
        row!(
            crate::video_signaling::COMMAND,
            "Review a signal-only AVC range or sample aspect ratio edit",
            Query,
            crate::video_signaling::CommandInput
        ),
        row!(
            "streams.clean.report",
            "Report authorized source inventory and cleanup selections",
            Query,
            crate::reports::ReportInput
        ),
        row!(
            "streams.clean",
            "Plan cleanup of a registered asset",
            Query,
            CleanInput
        ),
        row!(
            "streams.extract",
            "Review copy of one original stream into its own Matroska output",
            Query,
            ExtractInput
        ),
        row!(
            "streams.add",
            "Review strict-copy appending of authorized audio and subtitle tracks to Matroska",
            Query,
            crate::track_append::AppendInput
        ),
        row!(
            "streams.replace",
            "Review original audio or subtitle removal, replacement and global metadata stripping",
            Query,
            crate::track_append::ReplaceInput
        ),
        row!(
            "streams.extract.batch_plan",
            "Review distinct video, audio and subtitle outputs by per-file track ordinal",
            Query,
            crate::batches::ExtractBatchInput
        ),
        row!(
            "streams.extract.folder_batch_plan",
            "Review extraction of a track ordinal per source in a retained folder snapshot",
            Query,
            crate::batches::ExtractFolderBatchInput
        ),
        row!(
            "jobs.plan",
            "Review an admitted FFmWiz job against its registered media source",
            Query,
            crate::config_import::PlanInput
        ),
        row!(
            "plans.inspect",
            "Inspect a frozen cleanup plan",
            Query,
            IdInput
        ),
        row!(
            "jobs.submit",
            "Accept the reviewed plan exactly once",
            DurableMutation,
            SubmissionInput
        ),
        row!(
            "jobs.inspect",
            "Inspect durable execution and verification facts",
            Query,
            IdInput
        ),
        row!(
            "jobs.cancel",
            "Cancel an accepted job before publication",
            DurableMutation,
            IdInput
        ),
        row!(
            crate::formats::LIST_COMMAND,
            "List supported FFmpeg 9.1 import and export formats",
            Query,
            crate::formats::FormatsListInput
        ),
        row!(
            crate::preferences::GET_COMMAND,
            "Read current Studio appearance and workflow preferences",
            Query,
            crate::preferences::PreferencesGetInput
        ),
        row!(
            crate::preferences::SET_COMMAND,
            "Update Studio appearance, palette, accent, font size, or behavior preferences",
            Query,
            crate::preferences::PreferencesSetInput
        ),
        row!(
            crate::donor_tools::QUICK_PLAN_COMMAND,
            "Build FFmpeg quick-output plan (GIF, boomerang, loop, thumbnail)",
            Query,
            crate::donor_tools::QuickPlanInput
        ),
        row!(
            crate::donor_tools::COMPOSITE_PLAN_COMMAND,
            "Build multi-input overlay, PiP, stack, or 2x2 grid filtergraph plan",
            Query,
            crate::donor_tools::CompositePlanInput
        ),
        row!(
            crate::donor_tools::SPLIT_PLAN_COMMAND,
            "Calculate multi-part split segments and estimated output bytes",
            Query,
            crate::donor_tools::SplitPlanInput
        ),
        row!(
            crate::donor_tools::SMART_NAME_COMMAND,
            "Compute selection-based output filename and recursion safety check",
            Query,
            crate::donor_tools::SmartNameInput
        ),
        row!(
            crate::donor_tools::FFMPEG_STATUS_COMMAND,
            "Inspect detected FFmpeg/ffprobe paths, version, and source tier",
            Query,
            crate::donor_tools::FfmpegStatusInput
        ),
        row!(
            crate::donor_tools::FFMPEG_SET_PATH_COMMAND,
            "Validate and save custom FFmpeg/ffprobe directory or executable path",
            Query,
            crate::donor_tools::FfmpegSetPathInput
        ),
        row!(
            crate::donor_tools::STORAGE_GET_COMMAND,
            "Read configured workspace, cache, and temp directory paths",
            Query,
            crate::donor_tools::StorageGetInput
        ),
        row!(
            crate::donor_tools::STORAGE_SET_COMMAND,
            "Update custom cache and temporary staging directories",
            Query,
            crate::donor_tools::StorageSetInput
        ),
    ]
}
