//! Parse bounded human stderr observations from a retained compatibility owner.
use super::owner_process::Captured;
use super::startup_frame::OwnerStartupCode;
use super::*;

// Source-scoped human stderr observations, never startup/recovery authority.
// Exact-looking standalone lines are not authenticated by this projection.
// PrimaryFormatter sorts fields and escape_debug-escapes them. The pinned
// tracing-core Option<Value> records Some's value and omits None entirely.
const OWNER_STDERR_LINE_LIMIT: usize = 4096;
const OWNER_STDERR_ERROR_LIMIT: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ApplicationStartStage {
    OpenApplicationService,
    ResolveProtectedRootPath,
    AttachAndRecoverSelectedStore,
    AcquireRootOwnershipAndSelectGeneration,
    PrepareCompatibleGenesisProfiles,
    CreateAndPublishCompatibleGenesis,
    OpenSelectedGeneration,
    RecoverCompatibleGenesisPrefix,
    RecoverAcceptedLegacyMigration,
    RecoverAcceptedMediaEnablement,
    RecoverAcceptedMediaRestoration,
    CheckDefaultProfileAvailability,
    InitializeEngineComponents,
    ConstructOwnerRuntimeState,
    RecoverDurableDispatcher,
    CheckCompatibleGenesisEligibility,
    IssueCanonicalGenesisReplayScope,
    ReviewCanonicalMediaInitialization,
    AcceptCanonicalMediaInitialization,
    ConfirmInitializationIsNoLongerPending,
}
impl ApplicationStartStage {
    // Only literal Service StageTiming::start sites in runtime.rs and its
    // runtime/startup.rs initialization path at SOURCEGO.
    fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "Open application service" => Self::OpenApplicationService,
            "Resolve protected root path" => Self::ResolveProtectedRootPath,
            "Attach and recover selected store" => Self::AttachAndRecoverSelectedStore,
            "Acquire root ownership and select generation" => {
                Self::AcquireRootOwnershipAndSelectGeneration
            }
            "Prepare compatible genesis profiles" => Self::PrepareCompatibleGenesisProfiles,
            "Create and publish compatible genesis" => Self::CreateAndPublishCompatibleGenesis,
            "Open selected generation" => Self::OpenSelectedGeneration,
            "Recover compatible genesis prefix" => Self::RecoverCompatibleGenesisPrefix,
            "Recover accepted legacy migration" => Self::RecoverAcceptedLegacyMigration,
            "Recover accepted media enablement" => Self::RecoverAcceptedMediaEnablement,
            "Recover accepted media restoration" => Self::RecoverAcceptedMediaRestoration,
            "Check default profile availability" => Self::CheckDefaultProfileAvailability,
            "Initialize engine components" => Self::InitializeEngineComponents,
            "Construct owner runtime state" => Self::ConstructOwnerRuntimeState,
            "Recover durable dispatcher" => Self::RecoverDurableDispatcher,
            "Check compatible genesis eligibility" => Self::CheckCompatibleGenesisEligibility,
            "Issue canonical genesis replay scope" => Self::IssueCanonicalGenesisReplayScope,
            "Review canonical media initialization" => Self::ReviewCanonicalMediaInitialization,
            "Accept canonical media initialization" => Self::AcceptCanonicalMediaInitialization,
            "Confirm initialization is no longer pending" => {
                Self::ConfirmInitializationIsNoLongerPending
            }
            _ => return None,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum FilesystemOperation {
    SourcePathMetadata,
    SourcePathCanonicalize,
    RegularFileOpen,
    RegularFileMetadata,
    IdentitySeek,
    IdentityMetadataBefore,
    IdentityRead,
    IdentityMetadataAfter,
    PrivateDirectoryExists,
    PrivateDirectoryCreate,
    PrivateDirectoryMetadata,
    PrivateDirectoryCanonicalize,
    PrivateWriteCreate,
    PrivateWriteWrite,
    PrivateWriteSync,
    PrivateWritePersist,
    AclTokenOpen,
    AclTokenRead,
    AclSidText,
    AclSidDecode,
    AclObjectOpen,
    AclObjectMetadata,
    AclDescriptorCreate,
    AclCreateAbsolute,
    AclCreateExists,
    AclCreateParent,
    AclDirectoryCreate,
    AclDaclRead,
    AclDaclText,
    AclDaclDecode,
    AclDirectoryMetadata,
}
impl FilesystemOperation {
    // All static diagnostic_io_error and Windows wrapper arguments in the
    // pinned files.rs, security.rs and security/windows.rs, with no fallback.
    fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "source_path.metadata" => Self::SourcePathMetadata,
            "source_path.canonicalize" => Self::SourcePathCanonicalize,
            "regular_file.open" => Self::RegularFileOpen,
            "regular_file.metadata" => Self::RegularFileMetadata,
            "identity.seek" => Self::IdentitySeek,
            "identity.metadata_before" => Self::IdentityMetadataBefore,
            "identity.read" => Self::IdentityRead,
            "identity.metadata_after" => Self::IdentityMetadataAfter,
            "private_directory.exists" => Self::PrivateDirectoryExists,
            "private_directory.create" => Self::PrivateDirectoryCreate,
            "private_directory.metadata" => Self::PrivateDirectoryMetadata,
            "private_directory.canonicalize" => Self::PrivateDirectoryCanonicalize,
            "private_write.create" => Self::PrivateWriteCreate,
            "private_write.write" => Self::PrivateWriteWrite,
            "private_write.sync" => Self::PrivateWriteSync,
            "private_write.persist" => Self::PrivateWritePersist,
            "acl.token_open" => Self::AclTokenOpen,
            "acl.token_read" => Self::AclTokenRead,
            "acl.sid_text" => Self::AclSidText,
            "acl.sid_decode" => Self::AclSidDecode,
            "acl.object_open" => Self::AclObjectOpen,
            "acl.object_metadata" => Self::AclObjectMetadata,
            "acl.descriptor_create" => Self::AclDescriptorCreate,
            "acl.create_absolute" => Self::AclCreateAbsolute,
            "acl.create_exists" => Self::AclCreateExists,
            "acl.create_parent" => Self::AclCreateParent,
            "acl.directory_create" => Self::AclDirectoryCreate,
            "acl.dacl_read" => Self::AclDaclRead,
            "acl.dacl_text" => Self::AclDaclText,
            "acl.dacl_decode" => Self::AclDaclDecode,
            "acl.directory_metadata" => Self::AclDirectoryMetadata,
            _ => return None,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum OwnerFailureStage {
    ExecutableIdentity,
    RuntimeDirectory,
    OwnerRecordPublish,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "record_class", rename_all = "snake_case")]
enum OwnerStderrError {
    Filesystem {
        operation: FilesystemOperation,
        os_error_present: bool,
        os_error: Option<i32>,
    },
    OwnerStartup {
        stage: OwnerFailureStage,
        code: OwnerStartupCode,
    },
    LogHandoff {
        resources_closed: bool,
        writer_healthy: bool,
        confirmed_in_time: bool,
    },
}
enum OwnerStderrRecord {
    Started(ApplicationStartStage),
    Error(OwnerStderrError),
}
#[derive(Clone, Copy)]
enum OwnerStderrFault {
    Malformed,
    Unrecognized,
    Oversized,
}
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum OwnerStderrStatus {
    Missing,
    Observed,
    Incomplete,
    Rejected,
    InvalidUtf8,
    CountMismatch,
    NotReaped,
}
#[derive(Debug, Serialize)]
pub(super) struct OwnerStderrDiagnostic {
    schema_version: u8,
    observation: OwnerStderrStatus,
    // A recognized start only: neither the failed stage nor completion proof.
    last_started_application_stage: Option<ApplicationStartStage>,
    error_observations: Vec<OwnerStderrError>,
    recognized_records: u32,
    error_observations_seen: u32,
    malformed_candidates: u32,
    unrecognized_candidates: u32,
    oversized_candidates: u32,
    retained_prefix_truncated: bool,
    partial_final_line: bool,
}
// UTC millisecond shape emitted by PrimaryFormatter, including calendar bounds.
// Timestamps are discarded; they authenticate nothing and never order evidence.
fn owner_stderr_timestamp(timestamp: &str) -> bool {
    let bytes = timestamp.as_bytes();
    if bytes.len() != 24
        || !bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 | 16 => *byte == b':',
            19 => *byte == b'.',
            23 => *byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
    {
        return false;
    }
    let pair = |at| (bytes[at] - b'0') as u32 * 10 + (bytes[at + 1] - b'0') as u32;
    let year = pair(0) * 100 + pair(2);
    let month = pair(5);
    let days = match month {
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    (1..=days).contains(&pair(8)) && pair(11) < 24 && pair(14) < 60 && pair(17) < 60
}
fn owner_stderr_record(line: &str) -> Result<Option<OwnerStderrRecord>, OwnerStderrFault> {
    use OwnerStderrFault::{Malformed, Oversized, Unrecognized};
    let Some((timestamp, rest)) = line
        .strip_prefix('[')
        .and_then(|line| line.split_once("] ["))
    else {
        return Ok(None);
    };
    let Some((level, body)) = rest.split_once("] ") else {
        return Ok(None);
    };
    let candidate = [
        "Application startup stage started",
        "Filesystem operation failed",
        "Owner startup stage failed",
        "Protected owner log handoff failed",
    ]
    .into_iter()
    .find(|message| {
        body.strip_prefix(*message)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with(' '))
    });
    let Some(message) = candidate else {
        return Ok(None);
    };
    // The caller removed LF; include that framing byte in the candidate cap.
    if line.len().saturating_add(1) > OWNER_STDERR_LINE_LIMIT {
        return Err(Oversized);
    }
    if !owner_stderr_timestamp(timestamp)
        || !line.bytes().all(|byte| (b' '..=b'~').contains(&byte))
        || level
            != if message == "Application startup stage started" {
                "INFO"
            } else {
                "ERROR"
            }
    {
        return Err(Malformed);
    }
    let fields = body.strip_prefix(message).ok_or(Malformed)?;
    if message == "Application startup stage started" {
        let label = fields.strip_prefix(" stage=").ok_or(Malformed)?;
        return ApplicationStartStage::from_label(label)
            .map(|stage| Some(OwnerStderrRecord::Started(stage)))
            .ok_or(Unrecognized);
    }
    if message == "Protected owner log handoff failed" {
        let (confirmed_in_time, fields) = fields
            .strip_prefix(" confirmed_in_time=")
            .and_then(|fields| fields.split_once(" resources_closed="))
            .ok_or(Malformed)?;
        let (resources_closed, writer_healthy) =
            fields.split_once(" writer_healthy=").ok_or(Malformed)?;
        return Ok(Some(OwnerStderrRecord::Error(
            OwnerStderrError::LogHandoff {
                resources_closed: resources_closed.parse().map_err(|_| Malformed)?,
                writer_healthy: writer_healthy.parse().map_err(|_| Malformed)?,
                confirmed_in_time: confirmed_in_time.parse().map_err(|_| Malformed)?,
            },
        )));
    }
    if message == "Filesystem operation failed" {
        let fields = fields.strip_prefix(" operation=").ok_or(Malformed)?;
        let (operation, fields) = fields.split_once(' ').ok_or(Malformed)?;
        let operation = FilesystemOperation::from_label(operation).ok_or(Unrecognized)?;
        let os_error = if fields == "os_error_present=false" {
            None
        } else {
            let integer = fields
                .strip_prefix("os_error=")
                .and_then(|fields| fields.strip_suffix(" os_error_present=true"))
                .ok_or(Malformed)?;
            let digits = integer.strip_prefix('-').unwrap_or(integer);
            if digits.is_empty()
                || !digits.bytes().all(|byte| byte.is_ascii_digit())
                || (digits.len() > 1 && digits.starts_with('0'))
                || integer == "-0"
            {
                return Err(Malformed);
            }
            Some(integer.parse::<i32>().map_err(|_| Malformed)?)
        };
        return Ok(Some(OwnerStderrRecord::Error(
            OwnerStderrError::Filesystem {
                operation,
                os_error_present: os_error.is_some(),
                os_error,
            },
        )));
    }
    let fields = fields.strip_prefix(" code=").ok_or(Malformed)?;
    let (code, stage) = fields.split_once(" stage=").ok_or(Malformed)?;
    let code = match code {
        "OWNER_BUSY" => OwnerStartupCode::OwnerBusy,
        "LOG_FILE_UNOWNED" => OwnerStartupCode::LogFileUnowned,
        "OWNER_IDENTITY_CONFLICT" => OwnerStartupCode::OwnerIdentityConflict,
        "FILESYSTEM_ERROR" => OwnerStartupCode::FilesystemError,
        "LOG_STORAGE_ERROR" => OwnerStartupCode::LogStorageError,
        "INSECURE_DATA_ROOT" => OwnerStartupCode::InsecureDataRoot,
        "OTHER_DOMAIN" => OwnerStartupCode::OtherDomain,
        "ADAPTER_ERROR" => OwnerStartupCode::AdapterError,
        _ => return Err(Unrecognized),
    };
    let stage = match stage {
        "executable_identity" => OwnerFailureStage::ExecutableIdentity,
        "runtime_directory" => OwnerFailureStage::RuntimeDirectory,
        "owner_record_publish" => OwnerFailureStage::OwnerRecordPublish,
        _ => return Err(Unrecognized),
    };
    Ok(Some(OwnerStderrRecord::Error(
        OwnerStderrError::OwnerStartup { stage, code },
    )))
}
// Pure projection of the existing bounded capture, called after the existing
// failure drain. No IO, wait, parser text, raw label or new failure is returned.
pub(super) fn owner_stderr_diagnostic(captured: &Captured, reaped: bool) -> OwnerStderrDiagnostic {
    let mut diagnostic = OwnerStderrDiagnostic {
        schema_version: 1,
        observation: OwnerStderrStatus::Missing,
        last_started_application_stage: None,
        error_observations: Vec::with_capacity(OWNER_STDERR_ERROR_LIMIT),
        recognized_records: 0,
        error_observations_seen: 0,
        malformed_candidates: 0,
        unrecognized_candidates: 0,
        oversized_candidates: 0,
        retained_prefix_truncated: captured.total > captured.bytes.len() as u64,
        partial_final_line: !captured.bytes.is_empty() && !captured.bytes.ends_with(b"\n"),
    };
    if !reaped {
        diagnostic.observation = OwnerStderrStatus::NotReaped;
        return diagnostic;
    }
    if captured.total < captured.bytes.len() as u64 || captured.bytes.len() > MAX_BODY {
        diagnostic.observation = OwnerStderrStatus::CountMismatch;
        return diagnostic;
    }
    let Ok(text) = std::str::from_utf8(&captured.bytes) else {
        diagnostic.observation = OwnerStderrStatus::InvalidUtf8;
        return diagnostic;
    };
    // split_inclusive preserves whether the final line actually reached LF.
    // Even an apparently complete record in a partial final line is not parsed.
    for line in text.split_inclusive('\n') {
        let Some(line) = line.strip_suffix('\n') else {
            break;
        };
        match owner_stderr_record(line) {
            Ok(Some(record)) => {
                diagnostic.recognized_records = diagnostic.recognized_records.saturating_add(1);
                match record {
                    OwnerStderrRecord::Started(stage) => {
                        diagnostic.last_started_application_stage = Some(stage);
                    }
                    OwnerStderrRecord::Error(error) => {
                        diagnostic.error_observations_seen =
                            diagnostic.error_observations_seen.saturating_add(1);
                        if diagnostic.error_observations.len() == OWNER_STDERR_ERROR_LIMIT {
                            diagnostic.error_observations.remove(0);
                        }
                        diagnostic.error_observations.push(error);
                    }
                }
            }
            Ok(None) => {}
            Err(OwnerStderrFault::Malformed) => {
                diagnostic.malformed_candidates = diagnostic.malformed_candidates.saturating_add(1);
            }
            Err(OwnerStderrFault::Unrecognized) => {
                diagnostic.unrecognized_candidates =
                    diagnostic.unrecognized_candidates.saturating_add(1);
            }
            Err(OwnerStderrFault::Oversized) => {
                diagnostic.oversized_candidates = diagnostic.oversized_candidates.saturating_add(1);
            }
        }
    }
    diagnostic.observation = if diagnostic.malformed_candidates != 0
        || diagnostic.unrecognized_candidates != 0
        || diagnostic.oversized_candidates != 0
    {
        diagnostic.last_started_application_stage = None;
        diagnostic.error_observations.clear();
        OwnerStderrStatus::Rejected
    } else if diagnostic.retained_prefix_truncated || diagnostic.partial_final_line {
        OwnerStderrStatus::Incomplete
    } else if diagnostic.recognized_records != 0 {
        OwnerStderrStatus::Observed
    } else {
        OwnerStderrStatus::Missing
    };
    // Every serialized member is a fixed enum/scalar, and the sole variable
    // collection holds <=4 fixed-size records: even pretty JSON is <4096 bytes.
    diagnostic
}

pub(super) fn legacy_owner_filesystem_error(diagnostics: &str) -> Option<u32> {
    diagnostics.split_inclusive('\n').find_map(|line| {
        let line = line.strip_suffix('\n')?.trim_end_matches('\r');
        if line.len() > OWNER_STDERR_LINE_LIMIT
            || !line.contains("[ERROR] Operation failed code=FILESYSTEM_ERROR ")
        {
            return None;
        }
        let (_, suffix) = line.rsplit_once("(os error ")?;
        let code = suffix.strip_suffix(')')?;
        code.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then_some(code)?
            .parse()
            .ok()
    })
}

#[path = "stderr_capture/cases.rs"]
mod cases;

pub(super) fn owner_stderr_diagnostic_cases() {
    cases::owner_stderr_diagnostic_cases();
}
