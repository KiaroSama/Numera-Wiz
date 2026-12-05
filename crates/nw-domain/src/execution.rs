//! Explicit cleanup budgets and bounded stage progress shared by every adapter.
pub mod wddm_probe;
use crate::{DomainError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const TERMINATION_GRACE_SECONDS: u64 = 5;
pub const COPY_BUFFER_BYTES: usize = 4 * 1024 * 1024;
pub const PROGRESS_INTERVAL_MS: u64 = 200;

/// An error that leaves the owned process lifetime unconfirmed.
pub fn process_lifetime_uncertain(error: &DomainError) -> bool {
    matches!(
        error.code.as_str(),
        "TREE_TERMINATION_UNCERTAIN"
            | "PROCESS_WAIT_FAILED"
            | "PROCESS_CAPTURE_FAILED"
            | "PROCESS_LAUNCH_FAILED"
            | "TREE_SETTLEMENT_UNCERTAIN"
            | "SESSION_SETTLEMENT_UNCERTAIN"
            | "GPU_RESERVATION_UNCERTAIN"
            | "RELAY_SETTLEMENT_UNCERTAIN"
    )
}

/// A recorded native Windows encode settlement after the same admitted Job's
/// output drains and coordinator joined and the durable reservation was released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeNvidiaClosure {
    pub job_id: String,
    pub plan_sha256: String,
    pub active_processes: u32,
    pub outputs_joined: bool,
    pub coordinator_joined: bool,
    pub reservation_released: bool,
    pub native_cancellation: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeadlinePolicy {
    Finite { seconds: u32 },
    Disabled,
}
#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum DeadlineWire {
    Finite { seconds: u32 },
    Disabled {},
}
impl<'de> Deserialize<'de> for DeadlinePolicy {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        Ok(match DeadlineWire::deserialize(deserializer)? {
            DeadlineWire::Finite { seconds } => Self::Finite { seconds },
            DeadlineWire::Disabled {} => Self::Disabled,
        })
    }
}
impl DeadlinePolicy {
    pub fn duration(self) -> Result<Option<Duration>> {
        match self {
            Self::Finite { seconds } if (1..=604800).contains(&seconds) => {
                Ok(Some(Duration::from_secs(u64::from(seconds))))
            }
            Self::Disabled => Ok(None),
            _ => Err(DomainError::new(
                "VALIDATION_ERROR",
                "Deadline seconds must be an integer from 1 through 604800",
            )),
        }
    }
    pub fn disabled(self) -> bool {
        matches!(self, Self::Disabled)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanupLimits {
    pub probe: DeadlinePolicy,
    pub operation: DeadlinePolicy,
}
impl Default for CleanupLimits {
    fn default() -> Self {
        Self {
            probe: DeadlinePolicy::Finite { seconds: 120 },
            operation: DeadlinePolicy::Finite { seconds: 10800 },
        }
    }
}
impl CleanupLimits {
    pub fn validate(&self) -> Result<()> {
        self.probe.duration()?;
        self.operation.duration()?;
        Ok(())
    }
    pub fn has_disabled(&self) -> bool {
        self.probe.disabled() || self.operation.disabled()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProgressStage {
    CopyBytes,
    VerifyStagingBytes,
    VerifySourceBytes,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StageProgress {
    pub stage: ProgressStage,
    pub completed_bytes: String,
    pub total_bytes: String,
    pub elapsed_ms: String,
    pub coalesced_updates: String,
}
impl StageProgress {
    pub fn validate(&self) -> Result<()> {
        let exact = |value: &str| -> Result<u64> {
            let parsed = value
                .parse::<u64>()
                .map_err(|_| DomainError::new("INVALID_PROGRESS", "Invalid progress counter"))?;
            if parsed.to_string() != value {
                return Err(DomainError::new(
                    "INVALID_PROGRESS",
                    "Progress counters must be canonical decimal strings",
                ));
            }
            Ok(parsed)
        };
        if exact(&self.completed_bytes)? > exact(&self.total_bytes)? {
            return Err(DomainError::new(
                "INVALID_PROGRESS",
                "Stage byte count exceeds its reviewed bound",
            ));
        }
        exact(&self.elapsed_ms)?;
        exact(&self.coalesced_updates)?;
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemuxProgress {
    /// FFmpeg's reported progress clock; not an absolute source or sequence time.
    pub reported_out_time_us: Option<String>,
    /// Actual byte count reported by the selected output muxer; unknown stays absent.
    pub output_bytes: Option<String>,
    /// FFmpeg's first video output counter; this is not a decoded-frame oracle.
    pub reported_frame_count: Option<String>,
    pub elapsed_ms: String,
    pub coalesced_updates: String,
    /// Ends the FFmpeg progress stream, never announces verified/published output.
    pub process_progress_ended: bool,
}
impl RemuxProgress {
    pub fn validate(&self) -> Result<()> {
        let invalid = || {
            DomainError::new(
                "INVALID_PROGRESS",
                "Invalid reported remux progress counter",
            )
        };
        if let Some(value) = &self.reported_out_time_us {
            let number = value.parse::<i64>().map_err(|_| invalid())?;
            if number.to_string() != *value {
                return Err(invalid());
            }
        }
        for value in [&self.output_bytes, &self.reported_frame_count]
            .into_iter()
            .flatten()
            .chain([&self.elapsed_ms, &self.coalesced_updates])
        {
            let number = value.parse::<u64>().map_err(|_| invalid())?;
            if number.to_string() != *value {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deadline_is_typed_and_nonfinite_or_ambiguous_values_are_rejected() {
        super::wddm_probe::framing_cases();
        for value in [
            r#"{"mode":"finite","seconds":-1}"#,
            r#"{"mode":"finite","seconds":1.5}"#,
            r#"{"mode":"finite","seconds":"NaN"}"#,
            r#"{"mode":"finite","seconds":1e999}"#,
            r#"{"mode":"disabled","seconds":0}"#,
            r#"{"mode":"disabled","seconds":null}"#,
            r#"{"mode":"finite","seconds":2,"extra":true}"#,
        ] {
            assert!(
                serde_json::from_str::<DeadlinePolicy>(value).is_err(),
                "{value}"
            );
        }
        assert!(DeadlinePolicy::Finite { seconds: 0 }.duration().is_err());
        assert!(
            DeadlinePolicy::Finite { seconds: 604801 }
                .duration()
                .is_err()
        );
        assert_eq!(DeadlinePolicy::Disabled.duration().unwrap(), None);
        assert_eq!(
            CleanupLimits::default().operation.duration().unwrap(),
            Some(Duration::from_secs(10800))
        );
        for raw in [
            r#"{"envelope_version":1}"#,
            r#"{"payload_kind":"media_job_v1"}"#,
            r#"{"envelope_version":2,"payload_kind":"media_job_v1"}"#,
            r#"{"envelope_version":1,"payload_kind":"future_job"}"#,
            r#"{"envelope_version":null,"payload_kind":null}"#,
        ] {
            let error = crate::media_execution::decode_job(raw.as_bytes()).unwrap_err();
            assert_eq!(error.code, "INVALID_RECORD");
            assert_eq!(error.message, "Unknown or partial job discriminator");
        }
        for (raw, key) in [
            (
                r#"{"envelope_version":2,"envelope_version":1,"payload_kind":"media_job_v1"}"#,
                "envelope_version",
            ),
            (
                r#"{"envelope_version":1,"payload_kind":"future_job","payload_kind":"media_job_v1"}"#,
                "payload_kind",
            ),
        ] {
            let error = crate::media_execution::decode_job(raw.as_bytes()).unwrap_err();
            assert_eq!(error.code, "INVALID_RECORD");
            assert!(error.message.contains(&format!("duplicate field `{key}`")));
        }
        assert!(crate::media_execution::decode_plan("{}").is_err());
        assert!(crate::media_execution::exact("00").is_err());
        assert_eq!(crate::media_execution::exact("0").unwrap(), 0);
        use crate::media_execution::{MediaJobState as State, MediaStage, finish_stages};
        for terminal in [State::Failed, State::Cancelled, State::Interrupted] {
            let mut stages = [
                MediaStage {
                    id: "render".into(),
                    state: State::Succeeded,
                    invocations: vec![],
                },
                MediaStage {
                    id: "verify".into(),
                    state: State::Verifying,
                    invocations: vec![],
                },
                MediaStage {
                    id: "publish".into(),
                    state: State::Queued,
                    invocations: vec![],
                },
            ];
            finish_stages(terminal, &mut stages);
            assert_eq!(stages[0].state, State::Succeeded);
            assert_eq!(stages[1].state, terminal);
            assert_eq!(
                stages[2].state,
                State::Queued,
                "Never-run publication cannot become success or imply output"
            );
        }
    }
}
