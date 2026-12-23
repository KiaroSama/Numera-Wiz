//! Exact filesystem timestamp policy, separate from media-byte preservation.
use crate::{DomainError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileTimeRequest {
    New,
    #[default]
    PreserveBestEffort,
    RequireReviewed,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FileTimesSnapshot {
    pub accessed_ns: String,
    pub modified_ns: String,
}
impl FileTimesSnapshot {
    pub fn validate(&self) -> Result<()> {
        for value in [&self.accessed_ns, &self.modified_ns] {
            let number = value.parse::<i128>().map_err(|_| invalid())?;
            if number.to_string() != *value {
                return Err(invalid());
            }
        }
        Ok(())
    }
}
fn invalid() -> DomainError {
    DomainError::new(
        "INVALID_PLAN",
        "File times require canonical signed decimal nanoseconds",
    )
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum FileTimePlan {
    New,
    PreserveBestEffort,
    RequireReviewed { times: FileTimesSnapshot },
}
const PREPARED_STAGE: &str = "rust:preserve-file-times";

impl FileTimePlan {
    /// Describe the metadata operation recorded after the media verification stages.
    pub fn prepared_stage(
        &self,
        staging: &str,
    ) -> std::result::Result<Option<[String; 3]>, serde_json::Error> {
        if matches!(self, Self::New) {
            return Ok(None);
        }
        Ok(Some([
            PREPARED_STAGE.into(),
            staging.into(),
            serde_json::to_string(self)?,
        ]))
    }

    pub fn validate(&self) -> Result<()> {
        if let Self::RequireReviewed { times } = self {
            times.validate()?;
        }
        Ok(())
    }
    pub fn request(&self) -> FileTimeRequest {
        match self {
            Self::New => FileTimeRequest::New,
            Self::PreserveBestEffort => FileTimeRequest::PreserveBestEffort,
            Self::RequireReviewed { .. } => FileTimeRequest::RequireReviewed,
        }
    }
}
/// Keep the verification prefix after authenticating any recorded metadata operation.
pub fn strip_verified_metadata_stage<'a>(
    stages: &'a [Vec<String>],
    policy: Option<&FileTimePlan>,
    owned_payload: Option<&str>,
) -> Option<&'a [Vec<String>]> {
    let Some(index) = stages.iter().position(|args| {
        args.first()
            .is_some_and(|program| program == PREPARED_STAGE)
    }) else {
        return Some(stages);
    };
    let (before, tail) = stages.split_at(index);
    let [actual] = tail else {
        return None;
    };
    let expected = policy?.prepared_stage(owned_payload?).ok().flatten()?;
    (actual.as_slice() == expected.as_slice()).then_some(before)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileTimeOutcome {
    pub policy: FileTimeRequest,
    pub desired: Option<FileTimesSnapshot>,
    pub observed: Option<FileTimesSnapshot>,
    pub preserved: Option<bool>,
    pub warnings: Vec<DomainError>,
    pub scope: String,
}
pub const SCOPE: &str = "Access and modification times checked on owned staging after media verification, before publication; later reads can change access time. New artifacts retain their own creation time and private staging permissions; source ACLs and extended attributes are not copied.";
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshots_reject_noncanonical_and_nonfinite_values() {
        for value in ["NaN", "inf", "1.0", "+1", "01", "-0"] {
            assert!(
                FileTimesSnapshot {
                    accessed_ns: value.into(),
                    modified_ns: "0".into()
                }
                .validate()
                .is_err()
            );
        }
        FileTimesSnapshot {
            accessed_ns: "-1".into(),
            modified_ns: "1700000000123456700".into(),
        }
        .validate()
        .unwrap();
        metadata_stage_receipts();
    }

    fn metadata_stage_receipts() {
        let policy = FileTimePlan::PreserveBestEffort;
        let path = "C:/work/.numera-job-ffc3e887-de6f-4487-9e22-3e55d7fda7f6/payload.mkv";
        let probe = vec!["ffprobe.exe".into(), path.into()];
        let stage: Vec<String> = policy.prepared_stage(path).unwrap().unwrap().into();
        assert_eq!(
            stage.as_slice(),
            [PREPARED_STAGE, path, r#"{"mode":"preserve_best_effort"}"#]
                .map(String::from)
                .as_slice(),
        );
        assert!(FileTimePlan::New.prepared_stage(path).unwrap().is_none());
        let accepted = [probe.clone(), probe.clone(), stage.clone()];
        assert_eq!(
            strip_verified_metadata_stage(&accepted, Some(&policy), Some(path)),
            Some(&accepted[..2]),
        );
        assert_eq!(
            strip_verified_metadata_stage(&accepted[..2], None, None),
            Some(&accepted[..2]),
        );
        for (review, payload) in [
            (None, Some(path)),
            (Some(&policy), None),
            (Some(&FileTimePlan::New), Some(path)),
            (Some(&policy), Some("C:/work/output.mkv")),
        ] {
            assert!(strip_verified_metadata_stage(&accepted, review, payload).is_none());
        }
        let mut changed_policy = stage.clone();
        changed_policy[2] = r#"{"mode":"new"}"#.into();
        let mut extra_argument = stage.clone();
        extra_argument.push("unexpected extra".into());
        for stages in [
            vec![stage.clone(), probe.clone()],
            vec![probe.clone(), stage.clone(), stage],
            vec![probe.clone(), changed_policy],
            vec![probe, extra_argument],
        ] {
            assert!(strip_verified_metadata_stage(&stages, Some(&policy), Some(path)).is_none());
        }
    }
}
