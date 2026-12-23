//! Exercise the literal stderr and owner-record boundary cases.
use super::super::owner_process::{owner_record_replaced, owner_record_stamp};
use super::*;

// Independent literal formatter records exercise the same pure helper used by
// Owner::start. These are part of the existing package entry, never new tests.
pub(super) fn owner_stderr_diagnostic_cases() {
    let temporary = tempfile::tempdir().unwrap();
    let record = temporary.path().join("owner.json");
    let none = owner_record_stamp(&record);
    assert!(none.is_none());
    fs::write(&record, b"fixture-first").unwrap();
    let first = owner_record_stamp(&record).expect("Fixture record stamp");
    assert!(!owner_record_replaced(&record, Some(first)));
    let changed_time = first.1 + Duration::from_secs(2);
    fs::OpenOptions::new()
        .write(true)
        .open(&record)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(changed_time))
        .unwrap();
    assert!(owner_record_replaced(&record, Some(first)));
    assert_eq!(
        legacy_owner_filesystem_error(
            "[2026-11-19T00:00:00.000Z] [ERROR] Operation failed code=FILESYSTEM_ERROR error=FILESYSTEM_ERROR: Synthetic I/O failure (os error 32)\r\n"
        ),
        Some(32)
    );
    assert_eq!(
        legacy_owner_filesystem_error(
            "[2026-11-19T00:00:00.000Z] [WARN] Other message (os error 32)\n"
        ),
        None
    );
    let project = |bytes: &[u8]| {
        owner_stderr_diagnostic(
            &Captured {
                bytes: bytes.to_vec(),
                total: bytes.len() as u64,
            },
            true,
        )
    };
    let stages = project(b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=Open application service\n[2026-11-13T16:44:01.008Z] [INFO] Application startup stage started stage=Acquire root ownership and select generation\n[2026-11-13T16:44:01.009Z] [INFO] Application startup stage ended elapsed_ms=1 stage=Acquire root ownership and select generation\n[2026-11-13T16:44:01.010Z] [INFO] Application startup stage started stage=Recover accepted media restoration\n[2026-11-13T16:44:01.011Z] [INFO] Application startup stage ended elapsed_ms=2 stage=Open application service\n");
    assert_eq!(stages.observation, OwnerStderrStatus::Observed);
    assert_eq!(stages.recognized_records, 3);
    assert_eq!(
        stages.last_started_application_stage,
        Some(ApplicationStartStage::RecoverAcceptedMediaRestoration)
    );
    assert!(stages.error_observations.is_empty());
    let handoff = project(b"[2026-11-18T13:16:44.443Z] [ERROR] Protected owner log handoff failed confirmed_in_time=false resources_closed=true writer_healthy=true\n");
    assert_eq!(handoff.observation, OwnerStderrStatus::Observed);
    assert_eq!(
        handoff.error_observations,
        vec![OwnerStderrError::LogHandoff {
            resources_closed: true,
            writer_healthy: true,
            confirmed_in_time: false,
        }]
    );
    let initialization: &[(&[u8], ApplicationStartStage)] = &[
        (
            b"[2026-11-13T16:44:01.001Z] [INFO] Application startup stage started stage=Check compatible genesis eligibility\n",
            ApplicationStartStage::CheckCompatibleGenesisEligibility,
        ),
        (
            b"[2026-11-13T16:44:01.002Z] [INFO] Application startup stage started stage=Issue canonical genesis replay scope\n",
            ApplicationStartStage::IssueCanonicalGenesisReplayScope,
        ),
        (
            b"[2026-11-13T16:44:01.003Z] [INFO] Application startup stage started stage=Review canonical media initialization\n",
            ApplicationStartStage::ReviewCanonicalMediaInitialization,
        ),
        (
            b"[2026-11-13T16:44:01.004Z] [INFO] Application startup stage started stage=Accept canonical media initialization\n",
            ApplicationStartStage::AcceptCanonicalMediaInitialization,
        ),
        (
            b"[2026-11-13T16:44:01.005Z] [INFO] Application startup stage started stage=Confirm initialization is no longer pending\n",
            ApplicationStartStage::ConfirmInitializationIsNoLongerPending,
        ),
    ];
    for &(bytes, stage) in initialization {
        let diagnostic = project(bytes);
        assert_eq!(diagnostic.observation, OwnerStderrStatus::Observed);
        assert_eq!(diagnostic.last_started_application_stage, Some(stage));
        assert_eq!(diagnostic.recognized_records, 1);
        assert_eq!(diagnostic.unrecognized_candidates, 0);
        assert!(diagnostic.error_observations.is_empty());
    }
    let initialization_sequence = initialization
        .iter()
        .flat_map(|(bytes, _)| bytes.iter().copied())
        .collect::<Vec<_>>();
    let initialization_sequence = project(
        &[
            initialization_sequence.as_slice(),
            b"[2026-11-13T16:44:01.006Z] [INFO] Application startup stage ended elapsed_ms=1 stage=Confirm initialization is no longer pending\n",
        ]
        .concat(),
    );
    assert_eq!(
        initialization_sequence.observation,
        OwnerStderrStatus::Observed
    );
    assert_eq!(initialization_sequence.recognized_records, 5);
    assert_eq!(
        initialization_sequence.last_started_application_stage,
        Some(ApplicationStartStage::ConfirmInitializationIsNoLongerPending)
    );
    assert!(initialization_sequence.error_observations.is_empty());
    let eligibility_then_error = project(b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=Check compatible genesis eligibility\n[2026-11-13T16:44:01.008Z] [INFO] Application startup stage ended elapsed_ms=1 stage=Check compatible genesis eligibility\n[2026-11-13T16:44:01.009Z] [ERROR] Filesystem operation failed operation=private_write.persist os_error=5 os_error_present=true\n");
    assert_eq!(
        eligibility_then_error.observation,
        OwnerStderrStatus::Observed
    );
    assert_eq!(eligibility_then_error.recognized_records, 2);
    assert_eq!(eligibility_then_error.unrecognized_candidates, 0);
    assert_eq!(
        eligibility_then_error.last_started_application_stage,
        Some(ApplicationStartStage::CheckCompatibleGenesisEligibility)
    );
    assert_eq!(
        eligibility_then_error.error_observations,
        vec![OwnerStderrError::Filesystem {
            operation: FilesystemOperation::PrivateWritePersist,
            os_error_present: true,
            os_error: Some(5),
        }]
    );
    let filesystem: &[(&[u8], FilesystemOperation, Option<i32>)] = &[
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=0 os_error_present=true\n",
            FilesystemOperation::IdentityRead,
            Some(0),
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=private_write.sync os_error=-1 os_error_present=true\n",
            FilesystemOperation::PrivateWriteSync,
            Some(-1),
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=acl.dacl_read os_error=-2147483648 os_error_present=true\n",
            FilesystemOperation::AclDaclRead,
            Some(i32::MIN),
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=regular_file.open os_error=2147483647 os_error_present=true\n",
            FilesystemOperation::RegularFileOpen,
            Some(i32::MAX),
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=acl.sid_decode os_error_present=false\n",
            FilesystemOperation::AclSidDecode,
            None,
        ),
    ];
    for &(bytes, operation, os_error) in filesystem {
        let diagnostic = project(bytes);
        assert_eq!(diagnostic.observation, OwnerStderrStatus::Observed);
        assert_eq!(
            diagnostic.error_observations,
            vec![OwnerStderrError::Filesystem {
                operation,
                os_error_present: os_error.is_some(),
                os_error,
            }]
        );
    }
    let owner: &[(&[u8], OwnerFailureStage, OwnerStartupCode)] = &[
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OWNER_BUSY stage=executable_identity\n",
            OwnerFailureStage::ExecutableIdentity,
            OwnerStartupCode::OwnerBusy,
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=LOG_FILE_UNOWNED stage=runtime_directory\n",
            OwnerFailureStage::RuntimeDirectory,
            OwnerStartupCode::LogFileUnowned,
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OWNER_IDENTITY_CONFLICT stage=owner_record_publish\n",
            OwnerFailureStage::OwnerRecordPublish,
            OwnerStartupCode::OwnerIdentityConflict,
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=FILESYSTEM_ERROR stage=runtime_directory\n",
            OwnerFailureStage::RuntimeDirectory,
            OwnerStartupCode::FilesystemError,
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=LOG_STORAGE_ERROR stage=runtime_directory\n",
            OwnerFailureStage::RuntimeDirectory,
            OwnerStartupCode::LogStorageError,
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=INSECURE_DATA_ROOT stage=runtime_directory\n",
            OwnerFailureStage::RuntimeDirectory,
            OwnerStartupCode::InsecureDataRoot,
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OTHER_DOMAIN stage=runtime_directory\n",
            OwnerFailureStage::RuntimeDirectory,
            OwnerStartupCode::OtherDomain,
        ),
        (
            b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=ADAPTER_ERROR stage=runtime_directory\n",
            OwnerFailureStage::RuntimeDirectory,
            OwnerStartupCode::AdapterError,
        ),
    ];
    for &(bytes, stage, code) in owner {
        assert_eq!(
            project(bytes).error_observations,
            vec![OwnerStderrError::OwnerStartup { stage, code }]
        );
    }
    let last_four = project(
        &filesystem
            .iter()
            .flat_map(|(bytes, _, _)| bytes.iter().copied())
            .collect::<Vec<_>>(),
    );
    assert_eq!(last_four.error_observations_seen, 5);
    assert_eq!(
        last_four.error_observations,
        vec![
            OwnerStderrError::Filesystem {
                operation: FilesystemOperation::PrivateWriteSync,
                os_error_present: true,
                os_error: Some(-1),
            },
            OwnerStderrError::Filesystem {
                operation: FilesystemOperation::AclDaclRead,
                os_error_present: true,
                os_error: Some(i32::MIN),
            },
            OwnerStderrError::Filesystem {
                operation: FilesystemOperation::RegularFileOpen,
                os_error_present: true,
                os_error: Some(i32::MAX),
            },
            OwnerStderrError::Filesystem {
                operation: FilesystemOperation::AclSidDecode,
                os_error_present: false,
                os_error: None,
            },
        ]
    );
    let repeated = project(&[owner[0].0, owner[0].0].concat());
    assert_eq!(repeated.error_observations_seen, 2);
    assert_eq!(repeated.error_observations.len(), 2);
    let mixed = project(
        &[
            filesystem[0].0,
            owner[0].0,
            filesystem[1].0,
            owner[1].0,
            filesystem[2].0,
        ]
        .concat(),
    );
    assert_eq!(mixed.error_observations_seen, 5);
    assert_eq!(
        mixed.error_observations,
        vec![
            OwnerStderrError::OwnerStartup {
                stage: OwnerFailureStage::ExecutableIdentity,
                code: OwnerStartupCode::OwnerBusy,
            },
            OwnerStderrError::Filesystem {
                operation: FilesystemOperation::PrivateWriteSync,
                os_error_present: true,
                os_error: Some(-1),
            },
            OwnerStderrError::OwnerStartup {
                stage: OwnerFailureStage::RuntimeDirectory,
                code: OwnerStartupCode::LogFileUnowned,
            },
            OwnerStderrError::Filesystem {
                operation: FilesystemOperation::AclDaclRead,
                os_error_present: true,
                os_error: Some(i32::MIN),
            },
        ]
    );
    let unrelated = project(b"[2026-11-13T16:44:01.007Z] [ERROR] Other message path=C:\\private\\fixture bearer=private-token error=private-error\n[2026-11-13T16:44:01.007Z] [INFO] Other message request=\\n[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=5 os_error_present=true\n");
    assert_eq!(unrelated.observation, OwnerStderrStatus::Missing);
    let serialized =
        serde_json::to_string(&unrelated).expect("Serialize finite stderr observation");
    for private in [
        "C:",
        "private",
        "bearer",
        "token",
        "request",
        "identity.read",
    ] {
        assert!(!serialized.contains(private));
    }
    assert_eq!(project(b"").observation, OwnerStderrStatus::Missing);
    assert_eq!(
        project(b"\xff\n").observation,
        OwnerStderrStatus::InvalidUtf8
    );
    let invalid_utf8 = project(&[filesystem[0].0, b"\xff\n"].concat());
    assert_eq!(invalid_utf8.observation, OwnerStderrStatus::InvalidUtf8);
    assert!(invalid_utf8.error_observations.is_empty());
    let partial = project(b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=0 os_error_present=true");
    assert_eq!(partial.observation, OwnerStderrStatus::Incomplete);
    assert!(partial.partial_final_line);
    assert!(partial.error_observations.is_empty());
    let bytes = filesystem[0].0;
    let prefix = owner_stderr_diagnostic(
        &Captured {
            bytes: bytes.to_vec(),
            total: bytes.len() as u64 + 1,
        },
        true,
    );
    assert_eq!(prefix.observation, OwnerStderrStatus::Incomplete);
    assert!(prefix.retained_prefix_truncated);
    assert_eq!(prefix.error_observations_seen, 1);
    let truncated_partial = owner_stderr_diagnostic(
        &Captured {
            bytes: bytes[..bytes.len() - 1].to_vec(),
            total: u64::MAX,
        },
        true,
    );
    assert_eq!(truncated_partial.observation, OwnerStderrStatus::Incomplete);
    assert!(truncated_partial.retained_prefix_truncated && truncated_partial.partial_final_line);
    assert!(truncated_partial.error_observations.is_empty());
    let not_reaped = owner_stderr_diagnostic(
        &Captured {
            bytes: bytes.to_vec(),
            total: bytes.len() as u64,
        },
        false,
    );
    assert_eq!(not_reaped.observation, OwnerStderrStatus::NotReaped);
    assert!(not_reaped.error_observations.is_empty());
    assert_eq!(
        owner_stderr_diagnostic(
            &Captured {
                bytes: bytes.to_vec(),
                total: 0,
            },
            true,
        )
        .observation,
        OwnerStderrStatus::CountMismatch
    );
    let rejected: &[&[u8]] = &[
        b"[2026-11-13T16:44:01.007Z] [INFO] Filesystem operation failed operation=identity.read os_error=5 os_error_present=true\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Application startup stage started stage=Open application service\n",
        b"[2026-11-13T16:44:01.007Z] [INFO] Owner startup stage failed code=OWNER_BUSY stage=runtime_directory\n",
        b"[2026-13-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\n",
        b"[2026-02-29T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\n",
        b"[2026-11-13T24:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\n",
        b"[2026-11-13T16:44:01.007+00:00] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\n",
        b"[2026-11-13 16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read operation=identity.read os_error_present=false\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=unknown os_error_present=false\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=2147483648 os_error_present=true\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=-2147483649 os_error_present=true\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=+5 os_error_present=true\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=05 os_error_present=true\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=-0 os_error_present=true\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=Some(5) os_error_present=true\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=None os_error_present=false\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=true\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error=5 os_error_present=false\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=False\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false os_error_present=false\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed os_error_present=false\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false extra=private-error\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed os_error_present=false operation=identity.read\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\r\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\0\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\t\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\x7f\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=false\\n[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OWNER_BUSY stage=runtime_directory\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read\n[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OWNER_BUSY stage=runtime_directory\n",
        b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=unknown\n",
        b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=Check unknown genesis eligibility\n",
        b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=Open application service stage=Open application service\n",
        b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=Open application service\\q\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=unknown stage=runtime_directory\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed stage=runtime_directory\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OWNER_BUSY\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OWNER_BUSY stage=unknown\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OWNER_BUSY code=OWNER_BUSY stage=runtime_directory\n",
        b"[2026-11-13T16:44:01.007Z] [ERROR] Owner startup stage failed code=OWNER_BUSY stage=runtime_directory extra=private-error\n",
    ];
    for &bytes in rejected {
        let diagnostic = project(&[filesystem[0].0, bytes].concat());
        assert_eq!(diagnostic.observation, OwnerStderrStatus::Rejected);
        assert!(diagnostic.last_started_application_stage.is_none());
        assert!(diagnostic.error_observations.is_empty());
        let serialized = serde_json::to_string(&diagnostic).expect("Serialize finite rejection");
        assert!(!serialized.contains("private-error") && !serialized.contains("unknown"));
    }
    let faults = project(b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=unknown\n[2026-11-13T16:44:01.007Z] [ERROR] Filesystem operation failed operation=identity.read os_error_present=true\n");
    assert_eq!(faults.unrecognized_candidates, 1);
    assert_eq!(faults.malformed_candidates, 1);
    let mut oversized =
        b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=".to_vec();
    oversized.resize(OWNER_STDERR_LINE_LIMIT, b'x');
    oversized.push(b'\n');
    let oversized = project(&oversized);
    assert_eq!(oversized.observation, OwnerStderrStatus::Rejected);
    assert_eq!(oversized.oversized_candidates, 1);
    let mut boundary =
        b"[2026-11-13T16:44:01.007Z] [INFO] Application startup stage started stage=".to_vec();
    boundary.resize(OWNER_STDERR_LINE_LIMIT - 1, b'x');
    boundary.push(b'\n');
    let boundary = project(&boundary);
    assert_eq!(boundary.observation, OwnerStderrStatus::Rejected);
    assert_eq!(boundary.oversized_candidates, 0);
    assert_eq!(boundary.unrecognized_candidates, 1);
    assert!(owner_stderr_timestamp("2024-02-29T23:59:59.999Z"));
    assert!(!owner_stderr_timestamp("2100-02-29T23:59:59.999Z"));
    let mut maximum = project(&[filesystem[2].0; OWNER_STDERR_ERROR_LIMIT].concat());
    maximum.last_started_application_stage =
        Some(ApplicationStartStage::AcquireRootOwnershipAndSelectGeneration);
    maximum.error_observations = vec![
        OwnerStderrError::Filesystem {
            operation: FilesystemOperation::PrivateDirectoryCanonicalize,
            os_error_present: true,
            os_error: Some(i32::MIN),
        };
        OWNER_STDERR_ERROR_LIMIT
    ];
    maximum.recognized_records = u32::MAX;
    maximum.error_observations_seen = u32::MAX;
    maximum.malformed_candidates = u32::MAX;
    maximum.unrecognized_candidates = u32::MAX;
    maximum.oversized_candidates = u32::MAX;
    assert!(
        serde_json::to_vec_pretty(&maximum)
            .expect("Serialize bounded typed stderr shape")
            .len()
            <= 4096
    );
}
