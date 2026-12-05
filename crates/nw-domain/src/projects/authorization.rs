//! Finite observations describe checks still required; they never authorize a request.
use super::Revision;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AvailabilityState {
    Unavailable,
    RequiresRequestValidation,
}
impl AvailabilityState {
    pub fn for_reasons(reasons: &[BlockReason]) -> Self {
        if reasons.is_empty() {
            Self::RequiresRequestValidation
        } else {
            Self::Unavailable
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum BlockReason {
    CommandNotAllowed,
    ProjectReadNotGranted,
    ProjectEditNotGranted,
    UnsupportedProjectSchema,
    WriterObservedUnavailable,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RequestGate {
    CurrentPolicy,
    ProjectContext,
    ProjectRights,
    RequestParameters,
    ExpectedRevision,
    WriterLease,
    AffectedScope,
    HistoryState,
    SourceObjectRights,
    SourcePathAndIdentity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectAction {
    Read,
    Edit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AuthorizationRequirements {
    #[schemars(extend("const" = 1))]
    pub schema_version: u32,
    pub command_id: String,
    pub project_action: Option<ProjectAction>,
    #[schemars(length(max = 10), extend("uniqueItems" = true))]
    pub request_gates: Vec<RequestGate>,
}

pub const PROJECT_TARGET_COMMANDS: [&str; 12] = [
    "projects.inspect",
    "sequences.create",
    "sequences.inspect",
    "clips.place",
    "clips.move",
    "clips.link",
    "clips.unlink",
    "clips.split",
    "clips.trim",
    "clips.remove",
    "history.undo",
    "history.redo",
];

pub(crate) fn project_action(command: &str) -> Option<ProjectAction> {
    match command {
        "projects.inspect"
        | crate::projects::package_plan::COMMAND
        | crate::projects::asset_query::COMMAND
        | crate::viewport::OPEN
        | crate::projects::notes::GET
        | crate::projects::asset_log::INSPECT
        | crate::projects::relink::REVIEW
        | crate::projects::captions::EXPORT
        | crate::projects::captions::EXPORT_VTT
        | "sequences.inspect"
        | crate::projects::clipboard::COPY
        | "markers.wave_projection"
        | crate::projects::marker_csv::COMMAND
        | crate::projects::marker_navigation::COMMAND
        | crate::projects::gap_navigation::COMMAND
        | crate::projects::through_edits::COMMAND
        | crate::projects::reverse_match::COMMAND
        | crate::projects::frame_match::COMMAND
        | crate::projects::source_timecode::COMMAND
        | crate::projects::source_availability::COMMAND
        | "timeline.render"
        | "timeline.preview_frame"
        | crate::preview::FRAME_EXPORT_COMMAND
        | crate::gif_export::COMMAND
        | crate::scopes::COMMAND
        | crate::scopes::STATISTICS_COMMAND
        | crate::preview::PROGRAM_SEGMENT_COMMAND
        | crate::preview::PROGRAM_PLAYBACK_COMMAND
        | "timeline.render_mixed"
        | crate::projects::mix_peak::COMMAND
        | "interchange.edl.export"
        | "interchange.otio.export"
        | "interchange.fcp7.export"
        | "interchange.fcpxml.export"
        | "interchange.aaf.export"
        | "interchange.omf.export" => Some(ProjectAction::Read),
        "bins.add"
        | crate::projects::BIN_UPDATE
        | crate::projects::notes::UPDATE
        | crate::projects::asset_log::UPDATE
        | crate::projects::asset_labels::UPDATE
        | crate::projects::source_timecode::UPDATE
        | crate::projects::relink::APPLY
        | crate::projects::captions::UPDATE
        | crate::projects::captions::SPLIT
        | crate::projects::captions::RETIME
        | crate::projects::captions::MERGE
        | crate::projects::captions::REMOVE
        | crate::projects::captions::ADD
        | crate::projects::captions::MOVE
        | "sequences.create"
        | crate::projects::subsequence::COMMAND
        | "clips.place"
        | "clips.place_patched"
        | crate::projects::import_place::COMMAND
        | "clips.move"
        | crate::projects::clip_rename::COMMAND
        | crate::projects::clipboard::DUPLICATE
        | "clips.link"
        | "clips.unlink"
        | "clips.split"
        | crate::projects::add_edit::COMMAND
        | "clips.join_through_edit"
        | crate::projects::through_edits::JOIN
        | "clips.trim"
        | "clips.slip"
        | "clips.roll"
        | "clips.slide"
        | "clips.set_locked"
        | crate::projects::clip_participation::COMMAND
        | "clips.remove"
        | "tracks.set_enabled"
        | "tracks.set_locked"
        | crate::projects::track_remove::COMMAND
        | "markers.place"
        | crate::projects::MARKER_UPDATE
        | "markers.remove"
        | crate::scene_analysis::APPLY_COMMAND
        | crate::scene_analysis::PLACE_COMMAND
        | "timeline.remove_gap"
        | "mixer.set_track_gain"
        | crate::projects::clip_gain::COMMAND
        | crate::projects::clipboard::APPLY_PICTURE_ATTRIBUTES
        | "effects.add"
        | "effects.update"
        | "effects.remove"
        | crate::projects::transitions::ADD
        | crate::projects::transitions::REMOVE
        | "interchange.edl.import"
        | "interchange.fcp7.import"
        | "interchange.fcpxml.import"
        | "interchange.aaf.import"
        | "interchange.omf.import"
        | "interchange.otio.import"
        | "history.undo"
        | "history.redo" => Some(ProjectAction::Edit),
        _ => None,
    }
}

/// The shared table contains static requirements only, independent of any caller.
pub fn requirements(command: &str) -> Option<AuthorizationRequirements> {
    let project_action = project_action(command);
    if project_action.is_none() && !matches!(command, "projects.create" | "projects.list") {
        return None;
    }
    let write = project_action == Some(ProjectAction::Edit);
    let mut request_gates = vec![RequestGate::CurrentPolicy];
    if project_action.is_some() {
        request_gates.push(RequestGate::ProjectContext);
    }
    if project_action.is_some() || command == "projects.list" {
        request_gates.push(RequestGate::ProjectRights);
    }
    request_gates.push(RequestGate::RequestParameters);
    let timeline_query = matches!(
        command,
        "timeline.render"
            | crate::projects::package_plan::COMMAND
            | crate::projects::clipboard::COPY
            | crate::viewport::OPEN
            | crate::projects::notes::GET
            | crate::projects::asset_log::INSPECT
            | crate::projects::relink::REVIEW
            | crate::projects::captions::EXPORT
            | crate::projects::captions::EXPORT_VTT
            | "timeline.preview_frame"
            | crate::preview::FRAME_EXPORT_COMMAND
            | crate::gif_export::COMMAND
            | crate::scopes::COMMAND
            | crate::scopes::STATISTICS_COMMAND
            | crate::preview::PROGRAM_SEGMENT_COMMAND
            | crate::preview::PROGRAM_PLAYBACK_COMMAND
            | "timeline.render_mixed"
            | crate::projects::mix_peak::COMMAND
            | "markers.wave_projection"
            | crate::projects::marker_csv::COMMAND
            | crate::projects::marker_navigation::COMMAND
            | crate::projects::gap_navigation::COMMAND
            | crate::projects::through_edits::COMMAND
            | crate::projects::reverse_match::COMMAND
            | crate::projects::frame_match::COMMAND
            | crate::projects::source_timecode::COMMAND
            | crate::projects::source_availability::COMMAND
            | "interchange.edl.export"
            | "interchange.fcp7.export"
            | "interchange.fcpxml.export"
            | "interchange.aaf.export"
            | "interchange.omf.export"
            | "interchange.otio.export"
    );
    if write || timeline_query {
        request_gates.push(RequestGate::ExpectedRevision);
    }
    if write || command == "projects.create" {
        request_gates.push(RequestGate::WriterLease);
    }
    if write || timeline_query {
        request_gates.push(RequestGate::AffectedScope);
    }
    if matches!(command, "history.undo" | "history.redo") {
        request_gates.push(RequestGate::HistoryState);
    }
    if matches!(
        command,
        "clips.place"
            | crate::projects::reverse_match::COMMAND
            | crate::projects::frame_match::COMMAND
            | crate::projects::source_timecode::COMMAND
            | crate::projects::source_availability::COMMAND
            | crate::projects::package_plan::COMMAND
            | crate::projects::relink::REVIEW
            | crate::projects::relink::APPLY
            | crate::projects::import_place::COMMAND
            | crate::projects::asset_log::INSPECT
            | crate::projects::asset_log::UPDATE
            | crate::projects::source_timecode::UPDATE
            | crate::scene_analysis::APPLY_COMMAND
            | crate::scene_analysis::PLACE_COMMAND
            | "clips.place_patched"
            | "interchange.aaf.export"
            | "interchange.omf.export"
            | "interchange.edl.import"
            | "interchange.fcp7.import"
            | "interchange.fcpxml.import"
            | "interchange.aaf.import"
            | "interchange.omf.import"
            | "interchange.otio.import"
            | "clips.slip"
            | "clips.roll"
            | "clips.slide"
            | "timeline.preview_frame"
            | crate::preview::FRAME_EXPORT_COMMAND
            | crate::gif_export::COMMAND
            | crate::scopes::COMMAND
            | crate::scopes::STATISTICS_COMMAND
            | crate::preview::PROGRAM_SEGMENT_COMMAND
            | "timeline.render_mixed"
            | crate::projects::mix_peak::COMMAND
            | "markers.wave_projection"
    ) {
        request_gates.extend([
            RequestGate::SourceObjectRights,
            RequestGate::SourcePathAndIdentity,
        ]);
    }
    Some(AuthorizationRequirements {
        schema_version: 1,
        command_id: command.to_owned(),
        project_action,
        request_gates,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurrentRight {
    pub state: AvailabilityState,
    #[schemars(length(max = 1), extend("uniqueItems" = true))]
    pub reasons: Vec<BlockReason>,
}
impl CurrentRight {
    pub fn observed(granted: bool, reason: BlockReason) -> Self {
        let reasons = if granted { Vec::new() } else { vec![reason] };
        Self {
            state: AvailabilityState::for_reasons(&reasons),
            reasons,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActionAvailability {
    pub command_id: String,
    pub state: AvailabilityState,
    #[schemars(length(max = 5), extend("uniqueItems" = true))]
    pub reasons: Vec<BlockReason>,
    #[schemars(length(max = 10), extend("uniqueItems" = true))]
    pub unchecked_gates: Vec<RequestGate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectAuthorization {
    #[schemars(extend("const" = 1))]
    pub schema_version: u32,
    pub policy_revision: String,
    pub observed_project_revision: String,
    pub current_read: CurrentRight,
    pub current_edit: CurrentRight,
    #[schemars(length(min = 12, max = 12))]
    pub actions: Vec<ActionAvailability>,
}

fn ordered<T: Ord>(values: &[T]) -> bool {
    values.windows(2).all(|pair| pair[0] < pair[1])
}

impl ProjectAuthorization {
    /// Unknown or malformed metadata remains unknown, including all newer markers.
    pub fn from_observation(value: Option<&Value>) -> Option<Self> {
        let value = value?;
        if value.get("schema_version")?.as_u64()? != 1
            || value.as_object()?.len() != 6
            || value.get("actions")?.as_array()?.len() != PROJECT_TARGET_COMMANDS.len()
        {
            return None;
        }
        for key in ["policy_revision", "observed_project_revision"] {
            let text = value.get(key)?.as_str()?;
            if text.len() > 20 || Revision::parse(text).is_err() {
                return None;
            }
        }
        for key in ["current_read", "current_edit"] {
            let right = value.get(key)?;
            if right.as_object()?.len() != 2
                || right.get("reasons")?.as_array()?.len() > 1
                || !matches!(
                    right.get("state")?.as_str()?,
                    "unavailable" | "requires_request_validation"
                )
                || right
                    .get("reasons")?
                    .as_array()?
                    .iter()
                    .any(|reason| reason.as_str().is_none_or(|text| text.len() > 32))
            {
                return None;
            }
        }
        for action in value.get("actions")?.as_array()? {
            if action.as_object()?.len() != 4
                || action.get("command_id")?.as_str()?.len() > 32
                || action.get("reasons")?.as_array()?.len() > 5
                || action.get("unchecked_gates")?.as_array()?.len() > 10
                || !matches!(
                    action.get("state")?.as_str()?,
                    "unavailable" | "requires_request_validation"
                )
                || action
                    .get("reasons")?
                    .as_array()?
                    .iter()
                    .chain(action.get("unchecked_gates")?.as_array()?)
                    .any(|label| label.as_str().is_none_or(|text| text.len() > 32))
            {
                return None;
            }
        }
        let decoded: Self = serde_json::from_value(value.clone()).ok()?;
        for (right, reason) in [
            (&decoded.current_read, BlockReason::ProjectReadNotGranted),
            (&decoded.current_edit, BlockReason::ProjectEditNotGranted),
        ] {
            if (!right.reasons.is_empty() && right.reasons != [reason])
                || right.state != AvailabilityState::for_reasons(&right.reasons)
            {
                return None;
            }
        }
        for (action, command) in decoded.actions.iter().zip(PROJECT_TARGET_COMMANDS) {
            let requirement = requirements(command)?;
            let gates: Vec<_> = requirement
                .request_gates
                .into_iter()
                .filter(|gate| *gate != RequestGate::ProjectRights)
                .collect();
            if action.command_id != command
                || action.state != AvailabilityState::for_reasons(&action.reasons)
                || !ordered(&action.reasons)
                || !ordered(&action.unchecked_gates)
                || action.unchecked_gates != gates
            {
                return None;
            }
            let read = requirement.project_action == Some(ProjectAction::Read);
            let denied = if read {
                &decoded.current_read
            } else {
                &decoded.current_edit
            };
            let reason = if read {
                BlockReason::ProjectReadNotGranted
            } else {
                BlockReason::ProjectEditNotGranted
            };
            let missing_right = !denied.reasons.is_empty();
            if action.reasons.contains(&reason) != missing_right
                || action.reasons.contains(&if read {
                    BlockReason::ProjectEditNotGranted
                } else {
                    BlockReason::ProjectReadNotGranted
                })
                || (read
                    && action.reasons.iter().any(|reason| {
                        matches!(
                            reason,
                            BlockReason::UnsupportedProjectSchema
                                | BlockReason::WriterObservedUnavailable
                        )
                    }))
            {
                return None;
            }
        }
        Some(decoded)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeAuthorization {
    #[schemars(extend("const" = 1))]
    pub schema_version: u32,
    pub policy_revision: String,
    #[schemars(length(min = 13, max = 13))]
    pub actions: Vec<ActionAvailability>,
}
