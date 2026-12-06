//! Versioned reviewed execution requirements, independent of creation credentials.
use crate::{
    DomainError, Result,
    records::{FileIdentity, Plan},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

mod collision;
pub use collision::{CollisionPolicy, OutputCreate, ReviewedReplacement};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RequiredRights {
    pub data_root: String,
    pub source_read: SourceRead,
    pub output_create: OutputCreate,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceRead {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<crate::records::NativeObjectIdentity>,
    pub identity: FileIdentity,
    pub purpose: SourcePurpose,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourcePurpose {
    NativeFile,
    CreatorBoundManaged {
        principal: String,
    },
    RetainedFolderCompanion {
        source: crate::ingest::FolderCompanionSource,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreationAudit {
    pub principal: String,
    pub policy_revision: u64,
}
impl RequiredRights {
    pub fn native(source: FileIdentity, output: String) -> Self {
        Self {
            data_root: String::new(),
            source_read: SourceRead {
                object: None,
                identity: source,
                purpose: SourcePurpose::NativeFile,
            },
            output_create: OutputCreate {
                parent_object: None,
                path: output,
                collision_policy: CollisionPolicy::NoReplace,
                reviewed_replacement: None,
            },
        }
    }
}
fn invalid(message: &str) -> DomainError {
    DomainError::new("INVALID_PLAN", message)
}

/// No historical plan is silently upgraded or rehashed.
pub fn digest(plan: &Plan) -> Result<String> {
    match plan.schema_version {
        1 if plan.required_rights.is_none()
            && plan.cover_add.is_none()
            && plan.cover_edit.is_none()
            && plan.audio_normalization.is_empty()
            && plan.packet_cut.is_none()
            && plan.subtitle_burn.is_none()
            && plan.audio_edit.is_none()
            && plan.media_join.is_none()
            && plan.video_retime.is_none()
            && plan.avc_export.is_none()
            && plan.video_signaling.is_none()
            && plan.video_sample_aspect_ratio.is_none()
            && plan.nvidia_binding.is_none()
            && plan.added_tracks.is_empty()
            && plan.creation_audit.is_none()
            && plan.file_times.is_none()
            && plan.execution_limits.is_none()
            && plan.source.probe.probe_timeout.is_none() =>
        {
            let mut legacy = plan.clone();
            legacy.hash.clear();
            let bytes =
                serde_json::to_vec(&legacy).map_err(|_| invalid("Cannot encode legacy plan"))?;
            Ok(hex::encode(Sha256::digest(bytes)))
        }
        2 => {
            if let Some(deadline) = plan.source.probe.probe_timeout {
                deadline.duration()?;
            }
            if let Some(limits) = &plan.execution_limits {
                limits.validate()?;
            }
            if let Some(policy) = &plan.file_times {
                policy.validate()?;
            }
            validate_requirements(plan)?;
            digest_value(serde_json::to_value(plan).map_err(|_| invalid("Cannot encode plan"))?)
        }
        _ => Err(invalid(
            "Unsupported execution plan version; review a fresh plan",
        )),
    }
}
pub fn validate_requirements(plan: &Plan) -> Result<&RequiredRights> {
    if plan.schema_version != 2 {
        return Err(invalid("Review a fresh version 2 execution plan"));
    }
    if let Some(cover) = &plan.cover_add {
        cover.validate(&plan.source, &plan.output)?;
        if plan.resolution.action != crate::mux::CleanAction::Remux
            || plan.source.probe.streams != plan.resolution.streams
            || plan.resolution.preservation != crate::mux::Preservation::default()
            || plan.cover_edit.is_some()
            || cover_conflicts(plan)
        {
            return Err(invalid(
                "Adding a cover must retain all original tracks, tags and chapters",
            ));
        }
    }
    if let Some(edit) = &plan.cover_edit {
        let expected = edit.resolve(&plan.source, &plan.output)?;
        let actual = &plan.resolution;
        if actual.action != expected.action
            || actual.streams != expected.streams
            || actual.preservation != expected.preservation
            || actual.outcomes.len() != expected.outcomes.len()
            || actual
                .outcomes
                .iter()
                .zip(&expected.outcomes)
                .any(|(actual, expected)| {
                    actual.source_index != expected.source_index
                        || actual.output_index != expected.output_index
                })
            || plan.cover_add.is_some()
            || cover_conflicts(plan)
        {
            return Err(invalid(
                "Cover editing must retain every original timed stream, font and chapter",
            ));
        }
    }
    if plan.video_signaling.is_some()
        && (!signal_only_remux(plan) || plan.video_sample_aspect_ratio.is_some())
    {
        return Err(invalid(
            "Signal-only range requires a separate plan retaining all original streams and metadata",
        ));
    }
    if let Some(patch) = plan.video_sample_aspect_ratio {
        crate::video_signaling::sar::display_ratio(&plan.source.probe, patch)?;
        if !signal_only_remux(plan) || plan.video_signaling.is_some() {
            return Err(invalid(
                "Sample aspect ratio signaling must retain all original streams and unrelated metadata",
            ));
        }
    }
    if let Some(binding) = &plan.nvidia_binding {
        let (device, _) = plan
            .required_nvidia_encode()
            .ok_or_else(|| invalid("Only a required NVIDIA route can bind a GPU device"))?;
        binding.validate_for(device)?;
    }
    if let Some(encode) = &plan.avc_export {
        encode.validate()?;
        if plan.resolution.action != crate::mux::CleanAction::Remux
            || plan.video_retime.is_some()
            || plan.media_join.is_some()
            || plan.subtitle_burn.is_some()
            || plan.audio_edit.is_some()
            || plan.packet_cut.is_some()
            || !plan.audio_normalization.is_empty()
            || !plan.added_tracks.is_empty()
            || plan.resolution.chapter_import.is_some()
            || plan.resolution.metadata_patch.is_some()
        {
            return Err(invalid(
                "AVC export requires a separate reviewed render and output verification",
            ));
        }
    }
    if let Some(retime) = &plan.video_retime {
        retime.output_clock()?;
        if plan.resolution.action != crate::mux::CleanAction::Remux
            || plan.media_join.is_some()
            || plan.subtitle_burn.is_some()
            || plan.audio_edit.is_some()
            || plan.packet_cut.is_some()
            || !plan.audio_normalization.is_empty()
            || !plan.added_tracks.is_empty()
            || plan.resolution.preservation.chapters
            || plan.resolution.chapter_import.is_some()
            || plan.resolution.metadata_patch.is_some()
        {
            return Err(invalid(
                "Picture retiming requires its own original source and reviewed frame clock",
            ));
        }
    }
    if let Some(join) = &plan.media_join {
        join.validate(&plan.source, &plan.output)?;
        if plan.resolution.action != crate::mux::CleanAction::Remux
            || plan.subtitle_burn.is_some()
            || plan.audio_edit.is_some()
            || plan.packet_cut.is_some()
            || !plan.audio_normalization.is_empty()
            || !plan.added_tracks.is_empty()
            || plan.resolution.preservation.chapters
            || plan.resolution.chapter_import.is_some()
            || plan.resolution.metadata_patch.is_some()
        {
            return Err(invalid(
                "A packet join has its own ordered sources, track and chapter policy",
            ));
        }
    }
    if let Some(edit) = &plan.audio_edit {
        edit.output_samples()?;
        if plan.resolution.action != crate::mux::CleanAction::Remux
            || plan.packet_cut.is_some()
            || plan.subtitle_burn.is_some()
            || !plan.audio_normalization.is_empty()
            || !plan.added_tracks.is_empty()
        {
            return Err(invalid(
                "Sample-domain edits require one original source and one audio output",
            ));
        }
    }
    if let Some(burn) = &plan.subtitle_burn {
        burn.validate_profile()?;
        if plan.resolution.action != crate::mux::CleanAction::Remux
            || !plan.added_tracks.is_empty()
            || !plan.audio_normalization.is_empty()
            || plan.packet_cut.is_some()
            || plan.resolution.chapter_import.is_some()
            || plan.resolution.metadata_patch.is_some()
        {
            return Err(invalid(
                "Burning subtitles is a separate reviewed picture transformation",
            ));
        }
    }
    if !plan.added_tracks.is_empty() {
        crate::track_append::validate_sources(&plan.source, &plan.added_tracks, &plan.output)?;
    }
    if let Some(range) = plan.packet_cut {
        crate::packet_cut::validate(range)?;
        if !plan.added_tracks.is_empty()
            || plan.resolution.preservation.chapters
            || plan.resolution.chapter_import.is_some()
        {
            return Err(invalid(
                "A packet cut requires one source and an explicit chapter drop policy",
            ));
        }
    }
    if !plan.audio_normalization.is_empty() {
        if !plan.added_tracks.is_empty() || plan.packet_cut.is_some() {
            return Err(invalid(
                "Audio normalization uses one uncut original source",
            ));
        }
        let requests = plan
            .audio_normalization
            .iter()
            .map(|track| track.request)
            .collect::<Vec<_>>();
        crate::audio_normalization::validate_requests(&requests)?;
        for track in &plan.audio_normalization {
            track.validate()?;
        }
    }
    let rights = plan
        .required_rights
        .as_ref()
        .ok_or_else(|| invalid("Plan has no captured rights"))?;
    let audit = plan
        .creation_audit
        .as_ref()
        .ok_or_else(|| invalid("Plan has no creation audit"))?;
    if rights.source_read.object != plan.source.source_object
        || rights.source_read.identity != plan.source.identity
        || rights.output_create.path != plan.output
        || audit.principal != plan.creator
    {
        return Err(invalid(
            "Captured execution requirements do not match the frozen plan",
        ));
    }
    collision::validate_replacement(plan, rights)?;
    if let SourcePurpose::CreatorBoundManaged { principal } = &rights.source_read.purpose
        && (principal.is_empty() || principal != &plan.creator)
    {
        return Err(invalid(
            "Managed input purpose must remain bound to its planning principal",
        ));
    }
    if let SourcePurpose::RetainedFolderCompanion { source } = &rights.source_read.purpose
        && (source.snapshot_id.is_empty()
            || source.snapshot_id.len() > 128
            || source.index as usize >= crate::ingest::MAX_FOLDER_ENTRIES
            || plan.source.probe.format != crate::ingest::FOLDER_COMPANION_FORMAT
            || !plan.source.probe.streams.is_empty()
            || plan.resolution.action != crate::mux::CleanAction::CopyUnchanged
            || !plan.resolution.streams.is_empty()
            || !plan.argv_template.is_empty()
            || !plan.added_tracks.is_empty())
    {
        return Err(invalid(
            "Retained folder companions require an exact byte copy",
        ));
    }
    Ok(rights)
}
fn cover_conflicts(plan: &Plan) -> bool {
    plan.video_signaling.is_some()
        || plan.video_sample_aspect_ratio.is_some()
        || other_remux_processing(plan)
}

fn signal_only_remux(plan: &Plan) -> bool {
    plan.resolution.action == crate::mux::CleanAction::Remux
        && plan.source.probe.streams == plan.resolution.streams
        && plan.resolution.preservation == crate::mux::Preservation::default()
        && plan.cover_add.is_none()
        && plan.cover_edit.is_none()
        && !other_remux_processing(plan)
}

fn other_remux_processing(plan: &Plan) -> bool {
    plan.avc_export.is_some()
        || plan.nvidia_binding.is_some()
        || plan.video_retime.is_some()
        || plan.media_join.is_some()
        || plan.subtitle_burn.is_some()
        || plan.audio_edit.is_some()
        || plan.packet_cut.is_some()
        || !plan.audio_normalization.is_empty()
        || !plan.added_tracks.is_empty()
        || plan.resolution.chapter_import.is_some()
        || plan.resolution.metadata_patch.is_some()
}

fn digest_value(mut value: Value) -> Result<String> {
    let object = value
        .as_object_mut()
        .ok_or_else(|| invalid("Plan must be an object"))?;
    for key in [
        "id",
        "hash",
        "creator",
        "created_at",
        "expires_at",
        "creation_audit",
    ] {
        object.remove(key);
    }
    let source = object
        .get_mut("source")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| invalid("Plan source must be an object"))?;
    semantic_source(source);
    if let Some(cover) = object.get_mut("cover_add") {
        let image = cover
            .get_mut("source")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| invalid("Cover source must be an object"))?;
        semantic_source(image);
    }
    if let Some(cover) = object
        .get_mut("cover_edit")
        .and_then(|edit| edit.get_mut("image"))
    {
        let image = cover
            .get_mut("source")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| invalid("Replacement cover source must be an object"))?;
        semantic_source(image);
    }
    if let Some(inputs) = object.get_mut("added_tracks").and_then(Value::as_array_mut) {
        for input in inputs {
            let source = input
                .get_mut("source")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| invalid("Added track source must be an object"))?;
            semantic_source(source);
        }
    }
    if let Some(external) = object
        .get_mut("subtitle_burn")
        .and_then(|burn| burn.get_mut("subtitle"))
        .and_then(|source| source.get_mut("source"))
    {
        semantic_source(
            external
                .as_object_mut()
                .ok_or_else(|| invalid("External subtitle source must be an object"))?,
        );
    }
    if let Some(segments) = object
        .get_mut("media_join")
        .and_then(|join| join.get_mut("following"))
        .and_then(Value::as_array_mut)
    {
        for segment in segments {
            let source = segment
                .get_mut("input")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| invalid("Joined source must be an object"))?;
            semantic_source(source);
        }
    }
    let bytes =
        serde_json::to_vec(&ordered(value)).map_err(|_| invalid("Cannot encode semantic plan"))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

fn semantic_source(source: &mut serde_json::Map<String, Value>) {
    for key in ["id", "creator", "display_name"] {
        source.remove(key);
    }
    if let Some(probe) = source.get_mut("probe").and_then(Value::as_object_mut) {
        // The timeout of a completed source observation is audit, not future execution.
        probe.remove("probe_timeout");
    }
}
fn ordered(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let pairs: std::collections::BTreeMap<_, _> =
                object.into_iter().map(|(k, v)| (k, ordered(v))).collect();
            Value::Object(pairs.into_iter().collect())
        }
        Value::Array(values) => Value::Array(values.into_iter().map(ordered).collect()),
        scalar => scalar,
    }
}
/// Verify the stored raw semantic payload before typed decoding can discard fields.
pub fn decode(value: Value) -> Result<Plan> {
    let version = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    if version != 1 && version != 2 {
        return Err(invalid("Unsupported stored execution plan version"));
    }
    let raw_digest = if version == 2 {
        Some(digest_value(value.clone())?)
    } else {
        None
    };
    if let Some(raw) = &raw_digest
        && value.get("hash").and_then(Value::as_str) != Some(raw.as_str())
    {
        return Err(invalid("Stored raw semantic plan hash does not match"));
    }
    let plan: Plan = serde_json::from_value(value)
        .map_err(|_| invalid("Stored execution plan shape is invalid"))?;
    if digest(&plan)? != raw_digest.as_deref().unwrap_or(&plan.hash) {
        return Err(invalid(if version == 1 {
            "Stored legacy plan hash does not match"
        } else {
            "Stored semantic fields cannot be represented without loss"
        }));
    }
    Ok(plan)
}

#[cfg(test)]
#[path = "plans/cover_edit_roundtrip.rs"]
mod cover_edit_roundtrip;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mux::{CleanAction, CleanResolution, Preservation},
        records::{Asset, MediaProbe},
    };
    fn fixture() -> Plan {
        let identity = FileIdentity {
            path: "/media/source.mkv".into(),
            bytes: "17".into(),
            sha256: "ab".repeat(32),
        };
        let output = "/exports/output.mkv".to_owned();
        let mut plan = Plan {
            cover_add: None,
            cover_edit: None,
            video_signaling: None,
            video_sample_aspect_ratio: None,
            audio_normalization: Vec::new(),
            packet_cut: None,
            subtitle_burn: None,
            audio_edit: None,
            media_join: None,
            video_retime: None,
            avc_export: None,
            nvidia_binding: None,
            added_tracks: Vec::new(),
            execution_limits: None,
            file_times: None,
            schema_version: 2,
            required_rights: Some(RequiredRights::native(identity.clone(), output.clone())),
            creation_audit: Some(CreationAudit {
                principal: "alice".into(),
                policy_revision: 7,
            }),
            id: "first-plan".into(),
            creator: "alice".into(),
            hash: String::new(),
            source: Asset {
                source_object: None,
                id: "first-asset".into(),
                creator: "alice".into(),
                display_name: "A label".into(),
                identity: identity.clone(),
                probe: MediaProbe {
                    probe_timeout: None,
                    streams: vec![],
                    stream_details: Default::default(),
                    format: "matroska".into(),
                    container_duration: None,
                    global_tags: Default::default(),
                    chapters: serde_json::json!([]),
                    verification_scope: "bounded probe".into(),
                },
            },
            output,
            ffmpeg: identity.clone(),
            ffprobe: identity,
            resolution: CleanResolution {
                action: CleanAction::CopyUnchanged,
                streams: vec![],
                outcomes: vec![],
                reasons: vec![],
                warnings: vec![],
                preservation: Preservation::default(),
                metadata_patch: None,
                chapter_import: None,
            },
            argv_template: vec![],
            created_at: "100".into(),
            expires_at: "1900".into(),
            verification_scope: "full byte identity".into(),
        };
        plan.hash = digest(&plan).unwrap();
        plan
    }
    #[test]
    fn equivalent_native_requirements_have_one_hash_across_creators_and_reviews() {
        let first = fixture();
        let mut second = first.clone();
        second.id = "another-review".into();
        second.creator = "bob".into();
        second.source.id = "another-registration".into();
        second.source.creator = "bob".into();
        second.source.display_name = "Different label".into();
        second.created_at = "200".into();
        second.expires_at = "2000".into();
        second.creation_audit = Some(CreationAudit {
            principal: "bob".into(),
            policy_revision: 99,
        });
        assert_eq!(digest(&first).unwrap(), digest(&second).unwrap());
        assert_eq!(
            decode(serde_json::to_value(second).unwrap()).unwrap().hash,
            first.hash
        );

        let mut source = first.source;
        let details = serde_json::json!({"codec_name":"subrip"});
        source.probe.stream_details.insert(7, details.clone());
        let subtitle = crate::subtitle_burn::SubtitleSource::External {
            source: Box::new(source),
        };
        let wire = serde_json::to_value(&subtitle).unwrap();
        let read: crate::subtitle_burn::SubtitleSource =
            serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(read.external().unwrap().probe.stream_details[&7], details);
        assert_eq!(serde_json::to_value(read).unwrap(), wire);
        cover_edit_roundtrip::check(fixture());
    }
    #[test]
    fn media_and_required_purposes_are_semantic_but_policy_revisions_are_not() {
        let first = fixture();
        let mut changed = first.clone();
        changed.required_rights.as_mut().unwrap().data_root = "other-root".into();
        assert_ne!(digest(&changed).unwrap(), first.hash);
        changed = first.clone();
        changed
            .required_rights
            .as_mut()
            .unwrap()
            .source_read
            .purpose = SourcePurpose::CreatorBoundManaged {
            principal: "alice".into(),
        };
        assert_ne!(digest(&changed).unwrap(), first.hash);
        changed = first.clone();
        changed.output = "/exports/other.mkv".into();
        assert!(digest(&changed).is_err());
        changed.required_rights.as_mut().unwrap().output_create.path = changed.output.clone();
        assert_ne!(digest(&changed).unwrap(), first.hash);
        changed = first.clone();
        changed.source.identity.sha256 = "cd".repeat(32);
        assert!(digest(&changed).is_err());
        changed
            .required_rights
            .as_mut()
            .unwrap()
            .source_read
            .identity = changed.source.identity.clone();
        assert_ne!(digest(&changed).unwrap(), first.hash);
    }
    #[test]
    fn original_native_object_is_a_frozen_semantic_requirement() {
        let mut plan = fixture();
        let before = plan.hash.clone();
        plan.source.source_object = Some(crate::records::NativeObjectIdentity {
            schema_version: 1,
            kind: crate::records::NativeObjectKind::UnixDeviceInode,
            volume: "10".into(),
            object: "20".into(),
            created_ns: Some("30".into()),
        });
        assert!(digest(&plan).is_err());
        plan.required_rights.as_mut().unwrap().source_read.object =
            plan.source.source_object.clone();
        plan.hash = digest(&plan).unwrap();
        assert_ne!(plan.hash, before);
        assert!(decode(serde_json::to_value(&plan).unwrap()).is_ok());
        let mut raw = serde_json::to_value(&plan).unwrap();
        raw["source"]["source_object"]["future_generation"] = 7.into();
        raw["hash"] = digest_value(raw.clone()).unwrap().into();
        assert!(decode(raw).is_err());
    }
    #[test]
    fn reviewed_output_parent_is_semantic_and_missing_historical_fields_stay_missing() {
        let mut plan = fixture();
        let before = plan.hash.clone();
        let raw = serde_json::to_value(&plan).unwrap();
        assert!(
            raw["required_rights"]["output_create"]
                .get("parent_object")
                .is_none()
        );
        plan.required_rights
            .as_mut()
            .unwrap()
            .output_create
            .parent_object = Some(crate::records::NativeObjectIdentity {
            schema_version: 1,
            kind: crate::records::NativeObjectKind::UnixDeviceInode,
            volume: "10".into(),
            object: "40".into(),
            created_ns: Some("50".into()),
        });
        plan.hash = digest(&plan).unwrap();
        assert_ne!(plan.hash, before);
        let mut raw = serde_json::to_value(&plan).unwrap();
        raw["required_rights"]["output_create"]["parent_object"]["future_rules"] = true.into();
        raw["hash"] = digest_value(raw.clone()).unwrap().into();
        assert!(decode(raw).is_err());
    }
    #[test]
    fn file_time_policy_and_reviewed_values_are_semantic_without_upgrading_history() {
        let mut plan = fixture();
        let original = plan.hash.clone();
        assert!(
            serde_json::to_value(&plan)
                .unwrap()
                .get("file_times")
                .is_none()
        );
        plan.file_times = Some(crate::file_times::FileTimePlan::PreserveBestEffort);
        assert_ne!(digest(&plan).unwrap(), original);
        plan.file_times = Some(crate::file_times::FileTimePlan::RequireReviewed {
            times: crate::file_times::FileTimesSnapshot {
                accessed_ns: "100".into(),
                modified_ns: "200".into(),
            },
        });
        plan.hash = digest(&plan).unwrap();
        let before = plan.hash.clone();
        if let Some(crate::file_times::FileTimePlan::RequireReviewed { times }) =
            &mut plan.file_times
        {
            times.modified_ns = "300".into();
        }
        assert_ne!(digest(&plan).unwrap(), before);
        plan.hash = digest(&plan).unwrap();
        let mut raw = serde_json::to_value(&plan).unwrap();
        raw["file_times"]["future_time_rule"] = true.into();
        raw["hash"] = digest_value(raw.clone()).unwrap().into();
        assert!(decode(raw).is_err());
    }
    #[test]
    fn explicit_execution_limits_are_frozen_and_old_hashes_remain_unchanged() {
        let mut plan = fixture();
        let historical = plan.hash.clone();
        assert!(
            serde_json::to_value(&plan)
                .unwrap()
                .get("execution_limits")
                .is_none()
        );
        plan.execution_limits = Some(crate::execution::CleanupLimits::default());
        assert_ne!(digest(&plan).unwrap(), historical);
        plan.hash = digest(&plan).unwrap();
        let first = plan.hash.clone();
        plan.execution_limits.as_mut().unwrap().operation =
            crate::execution::DeadlinePolicy::Disabled;
        assert_ne!(digest(&plan).unwrap(), first);
        plan.hash = digest(&plan).unwrap();
        assert!(decode(serde_json::to_value(&plan).unwrap()).is_ok());
        plan.execution_limits.as_mut().unwrap().operation =
            crate::execution::DeadlinePolicy::Finite { seconds: 0 };
        assert!(digest(&plan).is_err());
    }
    #[test]
    fn completed_source_probe_timeout_is_audit_without_changing_execution_identity() {
        let mut plan = fixture();
        let before = plan.hash.clone();
        assert!(
            serde_json::to_value(&plan.source.probe)
                .unwrap()
                .get("probe_timeout")
                .is_none()
        );
        plan.source.probe.probe_timeout =
            Some(crate::execution::DeadlinePolicy::Finite { seconds: 30 });
        assert_eq!(digest(&plan).unwrap(), before);
        plan.hash = digest(&plan).unwrap();
        assert!(decode(serde_json::to_value(&plan).unwrap()).is_ok());
        plan.source.probe.probe_timeout =
            Some(crate::execution::DeadlinePolicy::Finite { seconds: 0 });
        assert!(digest(&plan).is_err());
    }
    #[test]
    fn raw_unknown_semantics_cannot_disappear_during_typed_decoding() {
        let plan = fixture();
        let mut unversioned = serde_json::to_value(&plan).unwrap();
        unversioned
            .as_object_mut()
            .unwrap()
            .remove("schema_version");
        assert_eq!(decode(unversioned).unwrap_err().code, "INVALID_PLAN");
        let mut raw = serde_json::to_value(&plan).unwrap();
        raw["future_processing"] = serde_json::json!({"enabled":true});
        assert_eq!(decode(raw.clone()).unwrap_err().code, "INVALID_PLAN");
        raw["hash"] = digest_value(raw.clone()).unwrap().into();
        assert_eq!(decode(raw).unwrap_err().code, "INVALID_PLAN");
        let mut raw = serde_json::to_value(&plan).unwrap();
        raw["source"]["probe"]["future_clock"] = "different".into();
        raw["hash"] = digest_value(raw.clone()).unwrap().into();
        assert!(decode(raw).is_err());
    }
    #[test]
    fn legacy_hash_and_serialized_shape_are_not_upgraded() {
        let mut plan = fixture();
        plan.schema_version = 1;
        plan.required_rights = None;
        plan.creation_audit = None;
        plan.hash = digest(&plan).unwrap();
        let raw = serde_json::to_value(&plan).unwrap();
        assert!(raw.get("schema_version").is_none());
        assert!(raw.get("required_rights").is_none());
        assert!(raw["source"].get("source_object").is_none());
        assert!(raw.get("file_times").is_none());
        let legacy = decode(raw.clone()).unwrap();
        let mut changed = raw;
        changed["hash"] = "0".repeat(64).into();
        assert_eq!(decode(changed).unwrap_err().code, "INVALID_PLAN");
        assert_eq!(legacy.schema_version, 1);
        assert_eq!(digest(&legacy).unwrap(), plan.hash);
        assert!(validate_requirements(&legacy).is_err());
        plan.schema_version = 3;
        assert!(digest(&plan).is_err());
    }
}
