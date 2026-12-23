//! Project, timeline, editor and interchange commands.
use super::Descriptor;
use crate::commands::Empty;

pub(super) fn rows() -> Vec<Descriptor> {
    descriptor_vec![
        row!(
            "projects.list",
            "List readable project headers in ascending ID order",
            Query,
            crate::views::PageInput
        ),
        row!(
            "projects.create",
            "Create a durable project",
            DurableMutation,
            crate::projects::CreateInput
        ),
        row!(
            "projects.inspect",
            "Read a bounded captured project projection",
            Query,
            crate::projects::views::InspectInput
        ),
        row!(
            crate::projects::package_plan::COMMAND,
            "Preview direct registered whole-file sources for one sequence at an exact revision",
            Query,
            crate::projects::package_plan::Input
        ),
        row!(
            "bins.add",
            "Create an empty child bin in a committed project",
            DurableMutation,
            crate::projects::CreateBinInput
        ),
        row!(
            crate::projects::BIN_UPDATE,
            "Rename a bin in a committed project",
            DurableMutation,
            crate::projects::RenameBinInput
        ),
        row!(
            "sequences.inspect",
            "Read captured sequence tracks or intervals",
            Query,
            crate::projects::views::SequenceInspectInput
        ),
        row!(
            "sequences.create",
            "Create a sequence and explicit tracks",
            DurableMutation,
            crate::projects::SequenceInput
        ),
        row!(
            crate::projects::subsequence::COMMAND,
            "Copy an exact source timeline range on explicit tracks into a new sequence",
            DurableMutation,
            crate::projects::subsequence::Input
        ),
        row!(
            crate::projects::captions::EXPORT,
            "Read the captured sequence captions as a verified SubRip sidecar",
            Query,
            crate::projects::captions::ExportInput
        ),
        row!(
            crate::projects::captions::EXPORT_VTT,
            "Read the captured sequence captions as a verified WebVTT sidecar",
            Query,
            crate::projects::captions::ExportInput
        ),
        row!(
            crate::projects::captions::UPDATE,
            "Replace one sequence caption set from a bounded SubRip document",
            DurableMutation,
            crate::projects::captions::UpdateInput
        ),
        row!(
            crate::projects::captions::SPLIT,
            "Split one captured SubRip cue at an exact millisecond",
            DurableMutation,
            crate::projects::captions::SplitInput
        ),
        row!(
            crate::projects::captions::RETIME,
            "Set one captured SubRip cue interval while preserving the text",
            DurableMutation,
            crate::projects::captions::RetimeInput
        ),
        row!(
            crate::projects::captions::MERGE,
            "Merge consecutive captured SubRip cues with explicit text and gap policies",
            DurableMutation,
            crate::projects::captions::MergeInput
        ),
        row!(
            crate::projects::captions::REMOVE,
            "Remove selected cues from the captured SubRip sidecar",
            DurableMutation,
            crate::projects::captions::RemoveInput
        ),
        row!(
            crate::projects::captions::ADD,
            "Add a plain-text cue to the captured SubRip track",
            DurableMutation,
            crate::projects::captions::AddInput
        ),
        row!(
            crate::projects::captions::MOVE,
            "Move selected captured SubRip cues by an exact millisecond offset",
            DurableMutation,
            crate::projects::captions::MoveInput
        ),
        row!(
            "timeline.render",
            "Compile a finite opaque project review; media acceptance requires a qualified generation",
            Query,
            crate::media::RenderInput
        ),
        row!(
            "timeline.preview_frame",
            "Decode the visible source at one exact timeline frame",
            Query,
            crate::preview::TimelineFrameInput
        ),
        row!(
            "media.frame.export",
            "Export one exact committed timeline frame as sequence-resolution PNG",
            Query,
            crate::preview::TimelineFrameInput
        ),
        row!(
            crate::gif_export::COMMAND,
            "Export two edited timeline ranges as a bounded GIF with optional boomerang and repeat",
            Query,
            crate::gif_export::Input
        ),
        row!(
            crate::projects::mix_peak::COMMAND,
            "Measure the committed stereo sample peak and remeasure a proposed gain",
            Query,
            crate::projects::mix_peak::Input
        ),
        row!(
            "timeline.render_mixed",
            "Review opaque layered picture and mixed sound for a committed timeline range",
            Query,
            crate::media::RenderContractV2
        ),
        row!(
            "analysis.scopes.request",
            "Render the selected signal scope from one exact timeline monitor frame",
            Query,
            crate::scopes::ScopeRequest
        ),
        row!(
            "analysis.scopes.statistics",
            "Measure luma and chroma code levels for one exact timeline monitor frame",
            Query,
            crate::scopes::StatisticsRequest
        ),
        row!(
            crate::viewport::OPEN,
            "Open a named timeline viewport at an exact project revision",
            VolatileSession,
            crate::viewport::Open
        ),
        row!(
            crate::viewport::INSPECT,
            "Inspect the current range and scale of an authorized live timeline viewport",
            Query,
            crate::viewport::Target
        ),
        row!(
            crate::viewport::ATTACH,
            "Attach an ordered controller to an authorized timeline viewport",
            VolatileSession,
            crate::viewport::Target
        ),
        row!(
            crate::viewport::DETACH,
            "Release an ordered controller from an authorized timeline viewport",
            VolatileSession,
            crate::viewport::Detach
        ),
        row!(
            crate::viewport::PAGE,
            "Page an authorized live timeline viewport without changing the project",
            VolatileSession,
            crate::viewport::Page
        ),
        row!(
            crate::viewport::TRACK_HEIGHTS,
            "Adjust the picture or audio lane height of an authorized live timeline viewport",
            VolatileSession,
            crate::viewport::ResizeTracks
        ),
        row!(
            crate::shortcuts::INSPECT,
            "Inspect effective editor keyboard shortcuts",
            Query,
            Empty
        ),
        row!(
            crate::shortcuts::UPDATE,
            "Update editor shortcuts with conflict checking",
            DurableMutation,
            crate::shortcuts::Update
        ),
        row!(
            "clips.place",
            "Place a finite generator or authorized registered stream",
            DurableMutation,
            crate::projects::PlaceInput
        ),
        row!(
            crate::projects::clip_rename::COMMAND,
            "Rename one committed timeline clip",
            DurableMutation,
            crate::projects::clip_rename::Input
        ),
        row!(
            "clips.move",
            "Move the complete linked clip selection",
            DurableMutation,
            crate::projects::MoveInput
        ),
        row!(
            crate::projects::clipboard::COPY,
            "Capture the exact linked timeline clipboard",
            Query,
            crate::projects::clipboard::CopyInput
        ),
        row!(
            crate::projects::clipboard::DUPLICATE,
            "Duplicate a linked clip selection or paste a verified clipboard",
            DurableMutation,
            crate::projects::clipboard::DuplicateInput
        ),
        row!(
            "clips.place_patched",
            "Place linked physical streams with explicit insert or overwrite",
            DurableMutation,
            crate::projects::PlacePatchedInput
        ),
        row!(
            "clips.link",
            "Link complete same-sequence clip components without changing geometry",
            DurableMutation,
            crate::projects::LinkInput
        ),
        row!(
            "clips.unlink",
            "Unlink complete same-sequence clip components without changing geometry",
            DurableMutation,
            crate::projects::UnlinkInput
        ),
        row!(
            "clips.split",
            "Split exact source and sequence intervals",
            DurableMutation,
            crate::projects::SplitInput
        ),
        row!(
            crate::projects::add_edit::COMMAND,
            "Split selected clips or the focused track at an exact playhead",
            DurableMutation,
            crate::projects::add_edit::Input
        ),
        row!(
            "clips.join_through_edit",
            "Rejoin adjacent source-contiguous halves and preserve the left clip identities",
            DurableMutation,
            crate::projects::JoinThroughEditInput
        ),
        row!(
            crate::projects::through_edits::JOIN,
            "Rejoin explicit through-edit boundaries and their compatible linked clips in one edit",
            DurableMutation,
            crate::projects::through_edits::JoinInput
        ),
        row!(
            "clips.trim",
            "Trim the beginning or end of a complete linked clip selection",
            DurableMutation,
            crate::projects::TrimInput
        ),
        row!(
            "clips.slip",
            "Shift the source windows of linked clips while retaining their timeline positions",
            DurableMutation,
            crate::projects::SlipInput
        ),
        row!(
            "clips.roll",
            "Move an exact cut while retaining both linked clips and their combined timeline extent",
            DurableMutation,
            crate::projects::RollInput
        ),
        row!(
            "clips.slide",
            "Move linked clips between adjacent neighbors while retaining the outer timeline extent",
            DurableMutation,
            crate::projects::SlideInput
        ),
        row!(
            "interchange.edl.export",
            "Export one committed picture track as a non-drop CMX 3600 cut list",
            Query,
            crate::interchange::EdlInput
        ),
        row!(
            "interchange.edl.import",
            "Apply a non-drop CMX 3600 picture cut list as one reversible project edit",
            DurableMutation,
            crate::interchange::EdlImportInput
        ),
        row!(
            "interchange.otio.export",
            "Export one committed track as an OpenTimelineIO cut list with media bindings",
            Query,
            crate::interchange::EdlInput
        ),
        row!(
            "interchange.otio.import",
            "Apply one OpenTimelineIO track as a reversible edit with explicit media bindings",
            DurableMutation,
            crate::interchange::OtioImportInput
        ),
        row!(
            "interchange.fcp7.export",
            "Export one committed track as Final Cut Pro 7 XML with media bindings",
            Query,
            crate::interchange::EdlInput
        ),
        row!(
            "interchange.fcp7.import",
            "Apply one Final Cut Pro 7 XML track as a reversible edit with media bindings",
            DurableMutation,
            crate::interchange::OtioImportInput
        ),
        row!(
            "interchange.fcpxml.export",
            "Export one committed track as Final Cut Pro XML with media bindings",
            Query,
            crate::interchange::EdlInput
        ),
        row!(
            "interchange.fcpxml.import",
            "Apply one Final Cut Pro XML track as a reversible edit with media bindings",
            DurableMutation,
            crate::interchange::OtioImportInput
        ),
        row!(
            "interchange.aaf.export",
            "Export one committed track as linked AAF with media bindings",
            Query,
            crate::interchange::EdlInput
        ),
        row!(
            "interchange.aaf.import",
            "Apply one linked AAF track as a reversible edit with media bindings",
            DurableMutation,
            crate::interchange::BinaryTrackImport
        ),
        row!(
            "interchange.omf.export",
            "Export one committed track as linked OMF 2 with media bindings",
            Query,
            crate::interchange::EdlInput
        ),
        row!(
            "interchange.omf.import",
            "Apply one linked OMF 2 track as a reversible edit with media bindings",
            DurableMutation,
            crate::interchange::BinaryTrackImport
        ),
        row!(
            "timeline.remove_gap",
            "Close a verified empty region and shift the later clips on explicitly selected tracks",
            DurableMutation,
            crate::projects::RemoveGapInput
        ),
        row!(
            "mixer.set_track_gain",
            "Set one audio track's gain before the mixed timeline sum",
            DurableMutation,
            crate::projects::SetTrackGainInput
        ),
        row!(
            crate::projects::clip_gain::COMMAND,
            "Set or adjust the gain of explicitly selected audio clips",
            DurableMutation,
            crate::projects::clip_gain::Input
        ),
        row!(
            crate::projects::track_remove::COMMAND,
            "Remove one empty, unlocked track with no live dependents",
            DurableMutation,
            crate::projects::track_remove::Input
        ),
        row!(
            "tracks.set_enabled",
            "Set a committed audio or video track's participation in preview and render",
            DurableMutation,
            crate::projects::SetTrackEnabledInput
        ),
        row!(
            crate::projects::clipboard::APPLY_PICTURE_ATTRIBUTES,
            "Append selected picture effects from one held clip to another video clip",
            DurableMutation,
            crate::projects::clipboard::ApplyPictureAttributes
        ),
        row!(
            "effects.add",
            "Append a supported picture effect, including clipped RGB8 channel arithmetic, with optional source-clock holds",
            DurableMutation,
            crate::projects::effects::AddInput
        ),
        row!(
            "scenes.apply",
            "Apply verified scene changes as reversible cuts, markers or bin subclips",
            DurableMutation,
            crate::scene_analysis::ApplyInput
        ),
        row!(
            "scenes.place_subclip",
            "Place one retained scene subclip on a compatible track at an exact time",
            DurableMutation,
            crate::scene_analysis::PlaceSubclip
        ),
        row!(
            "projects.notes.get",
            "Read the project-wide note at one committed revision",
            Query,
            crate::projects::notes::GetInput
        ),
        row!(
            "ui.events.list",
            "Inspect the current owner's bounded command activity for this principal",
            Query,
            crate::events::ListInput
        ),
        row!(
            "ui.events.clear",
            "Clear the selected display window while preserving durable command history",
            VolatileSession,
            crate::events::ClearInput
        ),
        row!(
            "projects.notes.update",
            "Update the project-wide note as one reversible edit",
            DurableMutation,
            crate::projects::notes::UpdateInput
        ),
        row!(
            crate::projects::asset_query::COMMAND,
            "Filter a captured page directly or through a saved asset view preset",
            Query,
            crate::projects::asset_query::Input
        ),
        row!(
            crate::projects::asset_presets::LIST,
            "List your saved asset view presets and their settings revision",
            Query,
            Empty
        ),
        row!(
            crate::projects::asset_presets::SAVE,
            "Save a new asset view preset at the expected settings revision",
            DurableMutation,
            crate::projects::asset_presets::Save
        ),
        row!(
            crate::projects::asset_presets::RENAME,
            "Rename one saved asset view at the expected settings revision",
            DurableMutation,
            crate::projects::asset_presets::Rename
        ),
        row!(
            crate::projects::asset_presets::REMOVE,
            "Remove one saved asset view at the expected settings revision",
            DurableMutation,
            crate::projects::asset_presets::Remove
        ),
        row!(
            crate::projects::asset_labels::UPDATE,
            "Apply one color label to explicit project items and timeline occurrences",
            DurableMutation,
            crate::projects::asset_labels::UpdateInput
        ),
        row!(
            "assets.metadata.inspect",
            "Read authored logging fields for a registered asset in a committed project",
            Query,
            crate::projects::asset_log::InspectInput
        ),
        row!(
            crate::projects::relink::REVIEW,
            "Review an exact same-content replacement for a registered project source",
            Query,
            crate::projects::relink::ReviewInput
        ),
        row!(
            crate::projects::relink::APPLY,
            "Relink a registered project source after exact verification",
            DurableMutation,
            crate::projects::relink::ApplyInput
        ),
        row!(
            "assets.metadata.update",
            "Replace authored logging fields for one asset as a reversible project edit",
            DurableMutation,
            crate::projects::asset_log::UpdateInput
        ),
        row!(
            "effects.update",
            "Update or reorder a supported clip picture effect, including RGB8 channel arithmetic, while retaining its ID",
            DurableMutation,
            crate::projects::effects::UpdateInput
        ),
        row!(
            "effects.remove",
            "Remove one identified clip picture effect",
            DurableMutation,
            crate::projects::effects::RemoveInput
        ),
        row!(
            "transitions.add_dip_to_black",
            "Join adjacent video clips through an authored opaque dip to black",
            DurableMutation,
            crate::projects::transitions::AddDip
        ),
        row!(
            "transitions.remove_dip_to_black",
            "Remove both sides of one existing dip to black",
            DurableMutation,
            crate::projects::transitions::RemoveDip
        ),
        row!(
            "tracks.set_locked",
            "Set the current track edit lock and retain its inverse",
            DurableMutation,
            crate::projects::SetTrackLockedInput
        ),
        row!(
            crate::projects::clip_participation::COMMAND,
            "Enable, disable or individually toggle selected clips and their linked companions",
            DurableMutation,
            crate::projects::clip_participation::Input
        ),
        row!(
            "clips.set_locked",
            "Lock or unlock the selected clips and their linked companions",
            DurableMutation,
            crate::projects::SetClipLockedInput
        ),
        row!(
            "clips.remove",
            "Lift the linked clip selection",
            DurableMutation,
            crate::projects::RemoveInput
        ),
        row!(
            "history.undo",
            "Compensate the latest retained project edit",
            DurableMutation,
            Empty
        ),
        row!(
            "markers.place",
            "Create an exact sequence-anchored marker",
            DurableMutation,
            crate::projects::SequenceMarkerInput
        ),
        row!(
            crate::projects::MARKER_UPDATE,
            "Edit an existing sequence marker at its exact project revision",
            DurableMutation,
            crate::projects::UpdateMarkerInput
        ),
        row!(
            "markers.remove",
            "Remove a marker from its owning sequence",
            DurableMutation,
            crate::projects::SequenceMarkerTarget
        ),
        row!(
            crate::projects::source_timecode::UPDATE,
            "Set or restore the project start timecode for one exact registered picture source",
            DurableMutation,
            crate::projects::source_timecode::UpdateInput
        ),
        row!(
            crate::projects::source_availability::COMMAND,
            "Check whole-file availability for explicit project source bindings",
            Query,
            crate::projects::source_availability::Input
        ),
        row!(
            crate::projects::source_timecode::COMMAND,
            "Inspect the original timecode metadata of one committed picture clip",
            Query,
            crate::projects::source_timecode::Input
        ),
        row!(
            crate::projects::reverse_match::COMMAND,
            "Find a decoded original frame on one committed timeline track",
            Query,
            crate::projects::reverse_match::Input
        ),
        row!(
            crate::projects::frame_match::COMMAND,
            "Find the observed original video frame at one exact point of a selected timeline clip",
            Query,
            crate::projects::frame_match::Input
        ),
        row!(
            crate::projects::through_edits::COMMAND,
            "Find cuts the owner can join in one captured timeline range",
            Query,
            crate::projects::through_edits::Input
        ),
        row!(
            crate::projects::marker_csv::COMMAND,
            "Export exact committed sequence markers as a verified CSV",
            Query,
            crate::projects::marker_csv::Input
        ),
        row!(
            crate::projects::marker_navigation::COMMAND,
            "Find the previous or next marker start at an exact sequence playhead",
            Query,
            crate::projects::marker_navigation::Input
        ),
        row!(
            crate::projects::gap_navigation::COMMAND,
            "Find the previous or next gap start on a committed sequence or track",
            Query,
            crate::projects::gap_navigation::Input
        ),
        row!(
            "markers.wave_projection",
            "Project original WAVE cues through a committed audio occurrence",
            Query,
            crate::projects::wave_projection::Input
        ),
        row!(
            "history.redo",
            "Reapply a retained project edit",
            DurableMutation,
            Empty
        ),
    ]
}
