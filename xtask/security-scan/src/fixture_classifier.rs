//! Qualification only: actual scanner cases and explicitly fabricated evaluator rows.
#[path = "fixture_classifier/real_evaluator.rs"]
mod real_evaluator;
use super::*;
use nw_security_scan::{
    classifier::{self, Counts, DOCUMENTS, Disposition, Plan},
    classifier_git::{self, Session},
    report,
};
use real_evaluator::real_evaluator;
use serde_json::json;
use std::cell::Cell;

fn reviewed(result: &VerifiedScan, total: usize) -> Result<()> {
    require(
        result.finding_count == total
            && result.reviewed_public_data_count == total
            && result.unreviewed_count == 0
            && result.disposition == Disposition::ReviewedPublicData
            && result.scanner_status == 2
            && result.successful_history_invocations > 0,
        "SECURITY_REVIEWED_POLICY_POSITIVE_FAILED",
    )
}
fn row(commit: &str, path: usize) -> serde_json::Value {
    json!({"RuleID": if path == 3 { "sourcegraph-access-token" } else { "generic-api-key" },
        "File": DOCUMENTS[path].path, "StartLine": ([111,254,301,2,6][path]), "Commit": commit})
}
fn mock_plan(bytes: &[u8], deadline: Deadline) -> Result<Plan> {
    let parsed = report::parse(bytes, deadline)?;
    Plan::from_report(bytes, parsed.count, deadline)
}
fn pure(deadline: Deadline) -> Result<()> {
    let commit = "1".repeat(40);
    let mut rows = vec![row(&commit, 0); 201];
    rows[200]["RuleID"] = json!("unapproved-rule");
    let bytes = serde_json::to_vec(&rows).private("SECURITY_FIXTURE_IO")?;
    let plan = mock_plan(&bytes, deadline)?;
    require(
        plan.total() == 201 && plan.unknown() == 1 && plan.resolutions() == 1,
        "SECURITY_MOCK_ALL_ROW_CLASSIFICATION_FAILED",
    )?;
    rows[200]["Unknown"] = json!({"nested": ["valid Unicode \u{1f642}"]});
    let mut invalid = serde_json::to_vec(&rows).private("SECURITY_FIXTURE_IO")?;
    invalid.pop();
    require(
        failed_at(&mock_plan(&invalid, deadline), "SECURITY_REPORT_INVALID"),
        "SECURITY_MOCK_CLASSIFIER_EOF_FAILED",
    )?;
    for (field, value) in [
        ("Commit", "not-a-commit"),
        ("File", "elsewhere"),
        ("RuleID", "unknown"),
    ] {
        let mut unknown = row(&commit, 0);
        unknown[field] = json!(value);
        let bytes = serde_json::to_vec(&[unknown]).private("SECURITY_FIXTURE_IO")?;
        require(
            mock_plan(&bytes, deadline)?.unknown() == 1,
            "SECURITY_MOCK_LOCATION_FAILED",
        )?;
    }
    let lock_rows = [
        row(&commit, 4),
        json!({"RuleID":"generic-api-key","File":DOCUMENTS[4].path,"StartLine":7,"Commit":commit}),
        json!({"RuleID":"generic-api-key","File":DOCUMENTS[4].path,"StartLine":8,"Commit":commit}),
    ];
    let lock_report = serde_json::to_vec(&lock_rows).private("SECURITY_FIXTURE_IO")?;
    let lock_plan = mock_plan(&lock_report, deadline)?;
    require(
        lock_plan.total() == 3 && lock_plan.unknown() == 1 && lock_plan.resolutions() == 1,
        "SECURITY_PUBLIC_COMPONENT_LOCATION_FAILED",
    )?;
    let many: Vec<_> = (0..257).map(|n| row(&format!("{n:040x}"), 0)).collect();
    require(
        failed_at(
            &mock_plan(
                &serde_json::to_vec(&many).private("SECURITY_FIXTURE_IO")?,
                deadline,
            ),
            "SECURITY_CLASSIFIER_RESOLUTION_LIMIT",
        ),
        "SECURITY_MOCK_RESOLUTION_BOUND_FAILED",
    )?;
    require(
        failed_at(
            &classifier::positive_cache_room(DOCUMENTS.len()),
            "SECURITY_CLASSIFIER_CACHE_LIMIT",
        ) && classifier::positive_cache_room(DOCUMENTS.len() - 1).is_ok(),
        "SECURITY_MOCK_CACHE_BOUND_FAILED",
    )?;
    require(
        failed_at(
            &mock_plan(&bytes, deadline.cap_window(Duration::ZERO)?),
            "SECURITY_DEADLINE",
        ),
        "SECURITY_MOCK_CLASSIFIER_DEADLINE_FAILED",
    )?;
    require(
        failed_at(&classifier::active(deadline, true), "SECURITY_DEADLINE"),
        "SECURITY_MOCK_CLASSIFIER_CANCEL_FAILED",
    )?;
    let parsed = report::parse(&bytes, deadline)?;
    for (status, history, quiet) in [
        (Some(0), 1, true),
        (Some(2), 0, true),
        (Some(2), 1, false),
        (Some(1), 1, true),
    ] {
        require(
            failed_at(
                &report::agreement(status, &parsed, history, quiet),
                "SECURITY_RESULT_DISAGREEMENT",
            ),
            "SECURITY_MOCK_CLASSIFIER_AGREEMENT_FAILED",
        )?;
    }
    require(
        Counts::checked(5, 5, 0)?.disposition == Disposition::ReviewedPublicData
            && Counts::checked(6, 5, 1)?.disposition == Disposition::UnreviewedFindings
            && Counts::checked(0, 0, 0)?.disposition == Disposition::Clean
            && Counts::checked(5, 5, 1).is_err(),
        "SECURITY_MOCK_CLASSIFIER_COUNTS_FAILED",
    )?;
    let text =
        report::classified_summary(&parsed, false, &Counts::checked(201, 200, 1)?, deadline)?;
    require(
        text.contains("Total: **201**")
            && text.contains("Reviewed public data: **200**")
            && text.contains("Unreviewed: **1**")
            && text.contains("Showing 200 of 201"),
        "SECURITY_MOCK_CLASSIFIER_SUMMARY_FAILED",
    )?;
    diagnostic(
        "INFO",
        "SECURITY_MOCK_CLASSIFIER_ALL_ROWS_COUNTS_LIMITS_PASS",
    );
    Ok(())
}

fn cli(fixture: &Fixture, repository: &Path, reviewed_only: bool) -> Result<()> {
    let current = fs::canonicalize(env::current_exe().private("SECURITY_FIXTURE_IO")?)
        .private("SECURITY_FIXTURE_IO")?;
    let parent = current.parent().ok_or(ScanFailure("SECURITY_FIXTURE_IO"))?;
    let executable = parent.join("nw-security-scan");
    require(
        fs::canonicalize(&executable).private("SECURITY_FIXTURE_CLI_IDENTITY")? == executable,
        "SECURITY_FIXTURE_CLI_IDENTITY",
    )?;
    let identity = private::executable_hash_bounded(&executable, fixture.deadline)?;
    let summary = fixture.root.join(if reviewed_only {
        "cli-reviewed.md"
    } else {
        "cli-unreviewed.md"
    });
    let (cli_root, export) = bootstrap_cases::copy_export(
        fixture,
        &executable,
        if reviewed_only {
            "reviewed"
        } else {
            "unreviewed"
        },
    )?;
    let mut command = Command::new(&executable);
    private::controlled(&mut command, &fixture.root);
    command
        .current_dir(&fixture.root)
        .args(["scan"])
        .arg(repository)
        .env("GITHUB_ACTIONS", "true")
        .env("GITHUB_EVENT_NAME", "workflow_dispatch")
        .env("GITHUB_STEP_SUMMARY", &summary)
        .env("NW_SECURITY_DEADLINE_UNIX_MS", export);
    fixture.stage.configure(&mut command, &cli_root);
    let outcome = process::run(
        &mut command,
        Options::command(Duration::from_secs(930), fixture.deadline),
        || Ok(()),
    )?;
    require(
        private::executable_hash_bounded(&executable, fixture.deadline)? == identity
            && outcome.completed()
            && outcome.status == Some(if reviewed_only { 0 } else { 1 })
            && outcome.stdout.quiet()
            && contains(
                &outcome.stderr.bytes,
                if reviewed_only {
                    b"SECURITY_SCAN_REVIEWED_PUBLIC_DATA"
                } else {
                    b"SECURITY_SCAN_UNREVIEWED_FINDINGS"
                },
            )
            && !contains(&outcome.stderr.bytes, b"SECURITY_SCAN_CLEAN"),
        "SECURITY_ACTUAL_CLASSIFIER_CLI_FAILED",
    )?;
    fixture.stage.verify_fixture_consumed(&cli_root)?;
    let bytes = private::read_bounded(&summary, private::MIB, fixture.deadline)?;
    require(
        contains(&bytes, b"Reviewed public data: **5**")
            && contains(
                &bytes,
                if reviewed_only {
                    b"Unreviewed: **0**"
                } else {
                    b"Unreviewed findings require review"
                },
            ),
        "SECURITY_ACTUAL_CLASSIFIER_CLI_SUMMARY_FAILED",
    )?;
    diagnostic(
        "INFO",
        if reviewed_only {
            "SECURITY_ACTUAL_REVIEWED_CLI_PASS"
        } else {
            "SECURITY_ACTUAL_UNREVIEWED_CLI_PASS"
        },
    );
    Ok(())
}

fn evaluator(
    fixture: &Fixture,
    repository: &Path,
    name: &str,
    action: impl FnOnce(&mut Session<'_>) -> Result<()>,
) -> Result<()> {
    evaluator_observed(fixture, repository, name, action, None)
}

#[derive(Clone, Copy, Debug)]
enum PackedPhase {
    Entry,
    ContextPreparation,
    SessionAdmission,
    Evaluation,
}
#[derive(Debug)]
enum PackedResult {
    ExpectedRefsUnsafe,
    Deadline,
    ChildTimeout,
    Clock,
    Cancelled,
    OtherError,
    UnexpectedOk,
}
impl PackedResult {
    fn classify<T>(result: &Result<T>) -> Self {
        match result {
            Ok(_) => Self::UnexpectedOk,
            Err(error) => match error.0 {
                "SECURITY_CLASSIFIER_REFS_UNSAFE" => Self::ExpectedRefsUnsafe,
                "SECURITY_DEADLINE" => Self::Deadline,
                "SECURITY_CHILD_TIMEOUT" => Self::ChildTimeout,
                "SECURITY_CLOCK_INVALID" => Self::Clock,
                "SECURITY_CANCELLED" => Self::Cancelled,
                _ => Self::OtherError,
            },
        }
    }
}
struct PackedDiagnostic {
    start: Option<u64>,
    deadline: Deadline,
    phase: Cell<PackedPhase>,
}
impl PackedDiagnostic {
    fn new(deadline: Deadline) -> Self {
        let diagnostic = Self {
            start: nw_security_scan::bootstrap::boot_ns().ok(),
            deadline,
            phase: Cell::new(PackedPhase::Entry),
        };
        diagnostic.emit(None, false, false);
        diagnostic
    }
    fn completed<T>(&self, result: &Result<T>) {
        self.emit(
            result
                .as_ref()
                .err()
                .map(|_| PackedResult::classify(result)),
            result.is_ok(),
            false,
        );
    }
    fn finish<T>(&self, result: &Result<T>) {
        self.emit(Some(PackedResult::classify(result)), result.is_ok(), true);
    }
    fn emit(&self, result: Option<PackedResult>, phase_ok: bool, final_result: bool) {
        // These observations never replace the original Result or supply a work
        // deadline. Invalid/out-of-range measurements have a false validity flag.
        let elapsed = self
            .start
            .and_then(|start| {
                nw_security_scan::bootstrap::boot_ns()
                    .ok()?
                    .checked_sub(start)
            })
            .map(|nanos| nanos / 1_000_000)
            .filter(|millis| *millis <= 300_000);
        let remaining = self
            .deadline
            .remaining()
            .ok()
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
            .filter(|millis| *millis <= 300_000);
        let full = self.deadline.check();
        let work = self.deadline.reserve(process::GRACE);
        let full_valid = matches!(full, Ok(()) | Err(ScanFailure("SECURITY_DEADLINE")));
        let work_valid = matches!(work, Ok(_) | Err(ScanFailure("SECURITY_DEADLINE")));
        let timestamp = protocol::unix_millis();
        let _ = writeln!(
            std::io::stderr(),
            "{} [INFO] SECURITY_MOCK_PACKED_REPLACE_DIAGNOSTIC phase={:?} phase_ok={phase_ok} final_result={final_result} result_available={} result={result:?} elapsed_ms={} elapsed_valid={} remaining_ms={} remaining_valid={} full_deadline_active={} full_check_valid={full_valid} work_reserve_active={} work_check_valid={work_valid} timestamp_valid={}",
            timestamp.unwrap_or(0),
            self.phase.get(),
            result.is_some(),
            elapsed.unwrap_or(0),
            elapsed.is_some(),
            remaining.unwrap_or(0),
            remaining.is_some(),
            full.is_ok(),
            work.is_ok(),
            timestamp.is_ok(),
        );
    }
}

fn evaluator_observed(
    fixture: &Fixture,
    repository: &Path,
    name: &str,
    action: impl FnOnce(&mut Session<'_>) -> Result<()>,
    diagnostic: Option<&PackedDiagnostic>,
) -> Result<()> {
    if let Some(diagnostic) = diagnostic {
        diagnostic.phase.set(PackedPhase::ContextPreparation);
    }
    let root = fixture.root.join(name);
    private::directory(&root)?;
    let context = protocol::Context::prepare(
        &root,
        &repository.join(".git"),
        &fixture.git,
        fixture
            .release
            .as_ref()
            .ok_or(ScanFailure("SECURITY_FIXTURE_ASSETS"))?,
        &Scope::All,
        fixture.deadline,
    );
    if let Some(diagnostic) = diagnostic {
        diagnostic.completed(&context);
    }
    let context = context?;
    if let Some(diagnostic) = diagnostic {
        diagnostic.phase.set(PackedPhase::SessionAdmission);
    }
    let session = Session::admit(&context, fixture.deadline);
    if let Some(diagnostic) = diagnostic {
        diagnostic.completed(&session);
    }
    let mut session = session?;
    if let Some(diagnostic) = diagnostic {
        diagnostic.phase.set(PackedPhase::Evaluation);
    }
    session.bind_report(&private::hash_bounded(
        b"explicitly fabricated evaluator input",
        fixture.deadline,
    )?)?;
    action(&mut session)?;
    session.verify()
}

fn variants(fixture: &Fixture) -> Result<()> {
    let changed = fixture.public_repository("public-changed", "Temporary verified introduction")?;
    fixture.git(&changed, &["reset", "--soft", "HEAD~1"])?;
    let path = changed.join(DOCUMENTS[0].path);
    let mut bytes = private::read_bounded(&path, private::MIB, fixture.deadline)?;
    let original = private::hash_bounded(&bytes, fixture.deadline)?;
    let position = bytes
        .iter()
        .position(|b| *b == b' ')
        .ok_or(ScanFailure("SECURITY_FIXTURE_IO"))?;
    bytes[position] = b'.';
    require(
        bytes.len() as u64 == DOCUMENTS[0].length
            && private::hash_bounded(&bytes, fixture.deadline)? != original,
        "SECURITY_ACTUAL_CHANGED_SETUP_FAILED",
    )?;
    fs::write(&path, &bytes).private("SECURITY_FIXTURE_IO")?;
    private::write_bounded(
        &changed.join("runtime.txt"),
        format!("token={}\n", synthetic_secret()?).as_bytes(),
        fixture.deadline,
    )?;
    fixture.git(&changed, &["add", "."])?;
    fixture.git(
        &changed,
        &[
            "commit",
            "--quiet",
            "-m",
            "Changed full bytes with same approved location",
        ],
    )?;
    let result = fixture.scan(
        &changed,
        &Scope::All,
        &fixture.root.join("changed-summary.md"),
    )?;
    require(
        result.reviewed_public_data_count == 4
            && result.unreviewed_count >= 2
            && result.disposition == Disposition::UnreviewedFindings,
        "SECURITY_ACTUAL_CHANGED_FULL_HASH_FAILED",
    )?;
    diagnostic(
        "INFO",
        "SECURITY_ACTUAL_CHANGED_SAME_LENGTH_AND_SECRET_PASS",
    );
    let moved = fixture.public_repository("public-moved", "Temporary verified locations")?;
    fixture.git(&moved, &["reset", "--soft", "HEAD~1"])?;
    fs::rename(moved.join(DOCUMENTS[0].path), moved.join("moved-public.md"))
        .private("SECURITY_FIXTURE_IO")?;
    let path = moved.join(DOCUMENTS[1].path);
    let mut shifted = vec![b'\n'];
    shifted.extend(private::read_bounded(
        &path,
        private::MIB,
        fixture.deadline,
    )?);
    fs::write(path, shifted).private("SECURITY_FIXTURE_IO")?;
    fixture.git(&moved, &["add", "-A"])?;
    fixture.git(
        &moved,
        &["commit", "--quiet", "-m", "Moved path and shifted line"],
    )?;
    let result = fixture.scan(&moved, &Scope::All, &fixture.root.join("moved-summary.md"))?;
    require(
        result.finding_count == 5
            && result.reviewed_public_data_count == 3
            && result.unreviewed_count == 2,
        "SECURITY_ACTUAL_MOVED_LOCATIONS_FAILED",
    )?;
    diagnostic("INFO", "SECURITY_ACTUAL_MOVED_PATH_LINE_PASS");
    let repeated = fixture.public_repository("public-repeated", "Left public introduction")?;
    let base = fixture.revision(&repeated, "HEAD~1")?;
    fixture.git(&repeated, &["checkout", "--quiet", "-b", "right", &base])?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for document in DOCUMENTS {
        let bytes =
            private::read_bounded(&source.join(document.path), private::MIB, fixture.deadline)?;
        require(
            bytes.len() as u64 == document.length
                && private::hash_bounded(&bytes, fixture.deadline)? == document.sha256,
            "SECURITY_PUBLIC_DOCUMENT_IDENTITY_FAILED",
        )?;
        let target = repeated.join(document.path);
        fs::create_dir_all(target.parent().ok_or(ScanFailure("SECURITY_FIXTURE_IO"))?)
            .private("SECURITY_FIXTURE_IO")?;
        private::write_bounded(&target, &bytes, fixture.deadline)?;
    }
    private::write_bounded(
        &repeated.join("right.txt"),
        b"Right side of a real merge.\n",
        fixture.deadline,
    )?;
    fixture.git(&repeated, &["add", "."])?;
    fixture.git(
        &repeated,
        &["commit", "--quiet", "-m", "Right public introduction"],
    )?;
    fixture.git(&repeated, &["checkout", "--quiet", "main"])?;
    fixture.git(
        &repeated,
        &["merge", "--quiet", "--no-ff", "--no-edit", "right"],
    )?;
    require(
        fixture
            .git(&repeated, &["rev-list", "--parents", "-n", "1", "HEAD"])?
            .split_whitespace()
            .count()
            == 3,
        "SECURITY_ACTUAL_REPEATED_MERGE_SETUP_FAILED",
    )?;
    let result = fixture.scan(
        &repeated,
        &Scope::All,
        &fixture.root.join("repeat-summary.md"),
    )?;
    reviewed(&result, result.finding_count)?;
    require(
        result.finding_count >= 12
            && result.classifier_resolutions >= 9
            && result.classifier_blob_reads == DOCUMENTS.len()
            && result.classifier_cache_hits >= 4,
        "SECURITY_ACTUAL_REPEATED_MERGE_CACHE_FAILED",
    )?;
    diagnostic("INFO", "SECURITY_ACTUAL_REPEATED_MERGE_CACHE_PASS");
    Ok(())
}

#[derive(Debug)]
enum AdmissionCase {
    Shallow,
    Grafts,
    Alternates,
    HttpAlternates,
    CommonDirectory,
    LooseReplacement,
    Promisor,
    IncludedConfig,
    PackedReplacement,
    SymlinkDirectory,
    SharedLimits,
}
impl AdmissionCase {
    fn enter(&self) {
        let _ = writeln!(
            std::io::stderr(),
            "{} [INFO] SECURITY_MOCK_ADMISSION_CASE case={self:?}",
            protocol::unix_millis().unwrap_or(0)
        );
    }
}
fn admission(fixture: &Fixture) -> Result<()> {
    for (index, (case, forbidden)) in [
        (AdmissionCase::Shallow, "shallow"),
        (AdmissionCase::Grafts, "info/grafts"),
        (AdmissionCase::Alternates, "objects/info/alternates"),
        (
            AdmissionCase::HttpAlternates,
            "objects/info/http-alternates",
        ),
        (AdmissionCase::CommonDirectory, "commondir"),
        (AdmissionCase::LooseReplacement, "refs/replace"),
    ]
    .iter()
    .enumerate()
    {
        case.enter();
        let repo = fixture.repository(&format!("admission-forbidden-{index}"))?;
        let target = repo.join(".git").join(forbidden);
        fs::create_dir_all(target.parent().ok_or(ScanFailure("SECURITY_FIXTURE_IO"))?)
            .private("SECURITY_FIXTURE_IO")?;
        // Empty and dangling entries are still rejected; never interpreted as absence.
        if index == 5 {
            std::os::unix::fs::symlink("absent", &target).private("SECURITY_FIXTURE_IO")?;
        } else {
            private::write_bounded(&target, b"", fixture.deadline)?;
        }
        require(
            failed_at(
                &evaluator(fixture, &repo, &format!("admission-proof-{index}"), |_| {
                    Ok(())
                }),
                "SECURITY_CLASSIFIER_REPOSITORY_UNSAFE",
            ),
            "SECURITY_MOCK_ADMISSION_FORBIDDEN_FAILED",
        )?;
    }
    AdmissionCase::Promisor.enter();
    let repo = fixture.repository("admission-promisor")?;
    private::write_bounded(
        &repo.join(".git/objects/pack/marker.promisor"),
        b"",
        fixture.deadline,
    )?;
    require(
        failed_at(
            &evaluator(fixture, &repo, "admission-promisor-proof", |_| Ok(())),
            "SECURITY_CLASSIFIER_REPOSITORY_UNSAFE",
        ),
        "SECURITY_MOCK_PROMISOR_FAILED",
    )?;
    AdmissionCase::IncludedConfig.enter();
    let repo = fixture.repository("admission-include")?;
    private::write_bounded(
        &repo.join(".git/included-config"),
        b"[remote \"unused\"]\n promisor = false\n",
        fixture.deadline,
    )?;
    fixture.git(&repo, &["config", "include.path", "included-config"])?;
    require(
        failed_at(
            &evaluator(fixture, &repo, "admission-include-proof", |_| Ok(())),
            "SECURITY_CLASSIFIER_CONFIG_UNSAFE",
        ),
        "SECURITY_MOCK_INCLUDE_FAILED",
    )?;
    AdmissionCase::PackedReplacement.enter();
    let repo = fixture.repository("admission-replace")?;
    let revision = fixture.revision(&repo, "HEAD")?;
    fixture.git(
        &repo,
        &["update-ref", &format!("refs/replace/{revision}"), &revision],
    )?;
    let packed = fixture.git_success(
        &repo,
        &["--no-replace-objects", "pack-refs", "--all", "--prune"],
    )?;
    require(
        packed.completed() && packed.stdout.bytes.is_empty() && packed.stderr.bytes.is_empty(),
        "SECURITY_MOCK_PACKED_REPLACE_SETUP_FAILED",
    )?;
    let loose = repo.join(".git/refs/replace");
    if loose.exists() {
        fs::remove_dir(&loose).private("SECURITY_FIXTURE_IO")?;
    }
    require(
        matches!(fs::symlink_metadata(&loose), Err(error) if error.kind() == std::io::ErrorKind::NotFound),
        "SECURITY_MOCK_PACKED_REPLACE_SETUP_FAILED",
    )?;
    // One additional owned fixture child proves the real packed ref and value;
    // its private output is never published or substituted for admission proof.
    let present = fixture.git_success(
        &repo,
        &[
            "--no-replace-objects",
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/replace/",
        ],
    )?;
    require(
        present.completed()
            && present.stderr.bytes.is_empty()
            && present.stdout.bytes == format!("{revision} refs/replace/{revision}\n").as_bytes(),
        "SECURITY_MOCK_PACKED_REPLACE_SETUP_FAILED",
    )?;
    diagnostic("INFO", "SECURITY_MOCK_PACKED_REPLACE_SETUP_PASS");
    let observation = PackedDiagnostic::new(fixture.deadline);
    let evaluated = evaluator_observed(
        fixture,
        &repo,
        "admission-replace-proof",
        |_| Ok(()),
        Some(&observation),
    );
    observation.finish(&evaluated);
    require(
        failed_at(&evaluated, "SECURITY_CLASSIFIER_REFS_UNSAFE"),
        "SECURITY_MOCK_PACKED_REPLACE_FAILED",
    )?;
    AdmissionCase::SymlinkDirectory.enter();
    let repo = fixture.repository("admission-symlink")?;
    fs::rename(
        repo.join(".git/objects/info"),
        repo.join(".git/objects/real-info"),
    )
    .private("SECURITY_FIXTURE_IO")?;
    std::os::unix::fs::symlink("real-info", repo.join(".git/objects/info"))
        .private("SECURITY_FIXTURE_IO")?;
    require(
        failed_at(
            &evaluator(fixture, &repo, "admission-symlink-proof", |_| Ok(())),
            "SECURITY_CLASSIFIER_REPOSITORY_UNSAFE",
        ),
        "SECURITY_MOCK_ADMISSION_SYMLINK_FAILED",
    )?;
    // Shared aggregate boundary is exercised without running any child.
    AdmissionCase::SharedLimits.enter();
    let root = fixture.root.join("classifier-shared-cap");
    private::directory(&root)?;
    private::directory(&root.join("proof"))?;
    private::directory(&root.join("review-proof"))?;
    let payload = vec![b' '; private::RECORD_LIMIT as usize];
    for n in 0usize..256 {
        private::write_bounded(
            &root
                .join(if n.is_multiple_of(2) {
                    "proof"
                } else {
                    "review-proof"
                })
                .join(format!("{n}")),
            &payload,
            fixture.deadline,
        )?;
    }
    protocol::check_proof_budget(&root, 0, 0)?;
    require(
        failed_at(
            &protocol::check_proof_budget(&root, 1, 1),
            "SECURITY_PROOF_OVERFLOW",
        ),
        "SECURITY_MOCK_SHARED_PROOF_BYTES_FAILED",
    )?;
    protocol::check_proof_budget(&root, private::MAX_RECORDS - 256, 0)?;
    require(
        failed_at(
            &protocol::check_proof_budget(&root, private::MAX_RECORDS - 255, 0),
            "SECURITY_PROOF_OVERFLOW",
        ),
        "SECURITY_MOCK_SHARED_PROOF_FILES_FAILED",
    )?;
    private::write_bounded(
        &root.join("review-proof/oversize"),
        &vec![b' '; private::RECORD_LIMIT as usize + 1],
        fixture.deadline,
    )?;
    require(
        failed_at(
            &protocol::check_proof_budget(&root, 0, 0),
            "SECURITY_PROOF_INVALID",
        ),
        "SECURITY_MOCK_SHARED_RECORD_LIMIT_FAILED",
    )?;
    diagnostic(
        "INFO",
        "SECURITY_MOCK_ACTUAL_GIT_ADMISSION_AND_SHARED_LIMIT_PASS",
    );
    Ok(())
}

pub(super) fn qualify(fixture: &Fixture, repository: &Path, initial: &VerifiedScan) -> Result<()> {
    reviewed(initial, 5)?;
    require(
        initial.classifier_commands == 20 && initial.classifier_blob_reads == 4,
        "SECURITY_ACTUAL_CLASSIFIER_SHARED_READS_FAILED",
    )?;
    let summary = private::read_bounded(
        &fixture.root.join("public-documents-summary.md"),
        private::MIB,
        fixture.deadline,
    )?;
    require(
        contains(&summary, b"Total: **5**")
            && contains(&summary, b"Reviewed public data: **5**")
            && contains(&summary, b"Unreviewed: **0**")
            && !contains(&summary, b"No matching secrets"),
        "SECURITY_ACTUAL_REVIEWED_SUMMARY_FAILED",
    )?;
    diagnostic("INFO", "SECURITY_ACTUAL_REVIEWED_PUBLIC_DATA_PASS");
    pure(fixture.deadline)?;
    cli(fixture, repository, true)?;
    let other = fixture.public_repository(
        "public-different-commit",
        "Different introduced commit with identical public bytes",
    )?;
    require(
        fixture.revision(repository, "HEAD")? != fixture.revision(&other, "HEAD")?,
        "SECURITY_ACTUAL_NEW_COMMIT_NOT_DISTINCT",
    )?;
    reviewed(
        &fixture.scan(&other, &Scope::All, &fixture.root.join("other-summary.md"))?,
        5,
    )?;
    diagnostic("INFO", "SECURITY_ACTUAL_IDENTICAL_BLOB_NEW_COMMIT_PASS");
    let secret = synthetic_secret()?;
    private::write_bounded(
        &repository.join("runtime-secret.txt"),
        format!("token={secret}\n").as_bytes(),
        fixture.deadline,
    )?;
    fixture.git(repository, &["add", "."])?;
    fixture.git(
        repository,
        &["commit", "--quiet", "-m", "Private mixed fixture"],
    )?;
    let mixed = fixture.scan(
        repository,
        &Scope::All,
        &fixture.root.join("mixed-summary.md"),
    )?;
    require(
        mixed.reviewed_public_data_count == 5
            && mixed.unreviewed_count > 0
            && mixed.finding_count == mixed.reviewed_public_data_count + mixed.unreviewed_count
            && mixed.disposition == Disposition::UnreviewedFindings,
        "SECURITY_ACTUAL_MIXED_POLICY_FAILED",
    )?;
    require(
        !contains(
            &private::read_bounded(
                &fixture.root.join("mixed-summary.md"),
                private::MIB,
                fixture.deadline,
            )?,
            secret.as_bytes(),
        ),
        "SECURITY_ACTUAL_MIXED_PRIVACY_FAILED",
    )?;
    cli(fixture, repository, false)?;
    diagnostic("INFO", "SECURITY_ACTUAL_MIXED_POLICY_PASS");
    variants(fixture)?;
    real_evaluator(fixture, &other)?;
    admission(fixture)?;
    diagnostic("INFO", "SECURITY_CLASSIFIER_QUALIFICATION_PASS");
    Ok(())
}
