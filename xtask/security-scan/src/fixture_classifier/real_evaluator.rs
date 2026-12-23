//! Exercise the existing evaluator against the protected test evidence.
use super::*;

pub(super) fn real_evaluator(fixture: &Fixture, repository: &Path) -> Result<()> {
    // These rows are evaluator inputs, never claimed as scanner or history evidence.
    let commit = fixture.revision(repository, "HEAD")?;
    let tree = fixture.revision(repository, "HEAD^{tree}")?;
    fixture.git(
        repository,
        &["tag", "-a", "-m", "Evaluator tag", "evaluator-tag"],
    )?;
    let tag = fixture.revision(repository, "refs/tags/evaluator-tag")?;
    let report_root = fixture.root.join("evaluator-all-rows");
    private::directory(&report_root)?;
    let context = protocol::Context::prepare(
        &report_root,
        &repository.join(".git"),
        &fixture.git,
        fixture
            .release
            .as_ref()
            .ok_or(ScanFailure("SECURITY_FIXTURE_ASSETS"))?,
        &Scope::All,
        fixture.deadline,
    )?;
    let mut session = Session::admit(&context, fixture.deadline)?;
    let mut rows = vec![row(&commit, 0); 201];
    rows[200]["RuleID"] = json!("unreviewed-after-display-limit");
    let bytes = serde_json::to_vec(&rows).private("SECURITY_FIXTURE_IO")?;
    let counts = mock_plan(&bytes, fixture.deadline)?.evaluate(&mut session)?;
    require(
        counts.total == 201
            && counts.reviewed == 200
            && counts.unreviewed == 1
            && counts.disposition == Disposition::UnreviewedFindings
            && session.stats().resolutions == 1
            && session.stats().blob_reads == 1,
        "SECURITY_MOCK_ROW201_EVALUATION_FAILED",
    )?;
    diagnostic("INFO", "SECURITY_MOCK_ROW201_ACTUAL_GIT_EVALUATION_PASS");
    evaluator(fixture, repository, "evaluator-positive", |session| {
        require(
            session.resolve(&commit, 0)?
                && session.resolve(&commit, 1)?
                && !session.resolve(&tree, 0)?
                && !session.resolve(&tag, 0)?,
            "SECURITY_MOCK_REAL_GIT_TYPE_FAILED",
        )
    })?;
    evaluator(fixture, repository, "evaluator-proof-faults", |session| {
        require(
            session.resolve(&commit, 0)?,
            "SECURITY_MOCK_PROOF_CONTROL_FAILED",
        )?;
        session.verify()?;
        let directory = fixture.root.join("evaluator-proof-faults/review-proof");
        let files = protocol::proof_files(&directory)?;
        let stem = |name: &str| -> Result<u128> {
            let (stem, _) = name
                .split_once('.')
                .ok_or(ScanFailure("SECURITY_MOCK_RENAME_ORDER_SETUP_FAILED"))?;
            u128::from_str_radix(stem, 16).private("SECURITY_MOCK_RENAME_ORDER_SETUP_FAILED")
        };
        let first_stem = stem(
            files
                .first_key_value()
                .ok_or(ScanFailure("SECURITY_MOCK_RENAME_ORDER_SETUP_FAILED"))?
                .0,
        )?;
        let last_stem = stem(
            files
                .last_key_value()
                .ok_or(ScanFailure("SECURITY_MOCK_RENAME_ORDER_SETUP_FAILED"))?
                .0,
        )?;
        let before = format!(
            "{:032x}.done",
            first_stem
                .checked_sub(1)
                .ok_or(ScanFailure("SECURITY_MOCK_RENAME_ORDER_SETUP_FAILED"))?
        );
        let after = format!(
            "{:032x}.done",
            last_stem
                .checked_add(1)
                .ok_or(ScanFailure("SECURITY_MOCK_RENAME_ORDER_SETUP_FAILED"))?
        );
        require(
            files
                .keys()
                .all(|name| before.as_str() < name.as_str() && name.as_str() < after.as_str()),
            "SECURITY_MOCK_RENAME_ORDER_SETUP_FAILED",
        )?;
        let mut done = files
            .into_iter()
            .filter(|(name, _)| name.ends_with(".done"));
        let (name, first) = done.next().ok_or(ScanFailure("SECURITY_FIXTURE_IO"))?;
        let (_, second) = done.next().ok_or(ScanFailure("SECURITY_FIXTURE_IO"))?;
        let original = private::read_bounded(&first, private::RECORD_LIMIT, fixture.deadline)?;
        let other = private::read_bounded(&second, private::RECORD_LIMIT, fixture.deadline)?;
        // A later unexpected name previously allowed a missing old completion to
        // reach the private-read error first. Exercise both lexical orders.
        for name in [&before, &after] {
            session.verify()?;
            let renamed = directory.join(name);
            fs::rename(&first, &renamed).private("SECURITY_FIXTURE_IO")?;
            require(
                failed_at(&session.verify(), "SECURITY_CLASSIFIER_PROOF_INVALID"),
                "SECURITY_MOCK_RENAMED_CLASSIFIER_PROOF_FAILED",
            )?;
            fs::rename(&renamed, &first).private("SECURITY_FIXTURE_IO")?;
            session.verify()?;
        }
        diagnostic("INFO", "SECURITY_MOCK_CLASSIFIER_RENAME_ORDER_PASS");
        let renamed = directory.join(&after);
        private::write_bounded(&renamed, &original, fixture.deadline)?;
        require(
            failed_at(&session.verify(), "SECURITY_CLASSIFIER_PROOF_INVALID"),
            "SECURITY_MOCK_COPIED_CLASSIFIER_PROOF_FAILED",
        )?;
        fs::remove_file(&renamed).private("SECURITY_FIXTURE_IO")?;
        session.verify()?;
        fs::write(&first, &other).private("SECURITY_FIXTURE_IO")?;
        require(
            failed_at(&session.verify(), "SECURITY_CLASSIFIER_PROOF_INVALID"),
            "SECURITY_MOCK_MIXED_CLASSIFIER_PROOF_FAILED",
        )?;
        fs::write(&first, &original).private("SECURITY_FIXTURE_IO")?;
        session.verify()?;
        fs::remove_file(directory.join(&name)).private("SECURITY_FIXTURE_IO")?;
        require(
            failed_at(&session.verify(), "SECURITY_CLASSIFIER_PROOF_INVALID"),
            "SECURITY_MOCK_INCOMPLETE_CLASSIFIER_PROOF_FAILED",
        )?;
        private::write_bounded(&first, &original, fixture.deadline)?;
        session.verify()?;
        // Unrelated missing-context I/O must keep its own category, never count
        // as a successful filename-set rejection. Restore before continuing.
        let context = fixture.root.join("evaluator-proof-faults/context.json");
        let held_context = fixture
            .root
            .join("evaluator-proof-faults/held-context.json");
        fs::rename(&context, &held_context).private("SECURITY_FIXTURE_IO")?;
        require(
            failed_at(&session.verify(), "SECURITY_PRIVATE_IO_FAILED"),
            "SECURITY_MOCK_CLASSIFIER_UNRELATED_IO_STAGE_FAILED",
        )?;
        fs::rename(&held_context, &context).private("SECURITY_FIXTURE_IO")?;
        session.verify()
    })?;
    diagnostic("INFO", "SECURITY_MOCK_CLASSIFIER_NONCE_PROOF_FAULTS_PASS");
    let clean = fixture.repository("evaluator-types")?;
    let clean_commit = fixture.revision(&clean, "HEAD")?;
    evaluator(fixture, &clean, "evaluator-missing", |session| {
        require(
            !session.resolve(&clean_commit, 0)?,
            "SECURITY_MOCK_REAL_GIT_MISSING_PATH_FAILED",
        )
    })?;
    let path = clean.join(DOCUMENTS[0].path);
    fs::create_dir_all(path.parent().ok_or(ScanFailure("SECURITY_FIXTURE_IO"))?)
        .private("SECURITY_FIXTURE_IO")?;
    std::os::unix::fs::symlink("untrusted-target", &path).private("SECURITY_FIXTURE_IO")?;
    fixture.git(&clean, &["add", "."])?;
    fixture.git(&clean, &["commit", "--quiet", "-m", "Symlink evaluator"])?;
    let link_commit = fixture.revision(&clean, "HEAD")?;
    evaluator(fixture, &clean, "evaluator-link", |session| {
        require(
            !session.resolve(&link_commit, 0)?,
            "SECURITY_MOCK_SYMLINK_FAILED",
        )
    })?;
    fixture.git(&clean, &["rm", "--quiet", "--", DOCUMENTS[0].path])?;
    fixture.git(
        &clean,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &clean_commit,
            DOCUMENTS[0].path,
        ],
    )?;
    fixture.git(&clean, &["commit", "--quiet", "-m", "Gitlink evaluator"])?;
    let gitlink = fixture.revision(&clean, "HEAD")?;
    evaluator(fixture, &clean, "evaluator-gitlink", |session| {
        require(
            !session.resolve(&gitlink, 0)?,
            "SECURITY_MOCK_GITLINK_FAILED",
        )
    })?;
    fixture.git(
        &clean,
        &["rm", "--cached", "--quiet", "--", DOCUMENTS[0].path],
    )?;
    fs::create_dir_all(&path).private("SECURITY_FIXTURE_IO")?;
    private::write_bounded(&path.join("child.txt"), b"Tree entry\n", fixture.deadline)?;
    fixture.git(&clean, &["add", "."])?;
    fixture.git(&clean, &["commit", "--quiet", "-m", "Tree evaluator"])?;
    let directory = fixture.revision(&clean, "HEAD")?;
    evaluator(fixture, &clean, "evaluator-tree", |session| {
        require(
            !session.resolve(&directory, 0)?,
            "SECURITY_MOCK_TREE_FAILED",
        )
    })?;
    let missing = "0".repeat(40);
    require(
        fixture
            .git_result(&clean, &["cat-file", "-t", &missing])?
            .completed_nonzero(),
        "SECURITY_MOCK_MISSING_OBJECT_SETUP_FAILED",
    )?;
    let result = evaluator(fixture, &clean, "evaluator-missing-object", |session| {
        session.resolve(&missing, 0).map(|_| ())
    });
    require(
        failed_at(&result, "SECURITY_CLASSIFIER_COMMIT_READ_FAILED"),
        "SECURITY_MOCK_MISSING_OBJECT_STAGE_FAILED",
    )?;
    // Prove a real loose blob exists, remove it, then require the exact read stage.
    let damaged = fixture.public_repository("evaluator-damaged", "Evaluator damaged object")?;
    let revision = fixture.revision(&damaged, "HEAD")?;
    let oid = fixture.revision(&damaged, &format!("HEAD:{}", DOCUMENTS[0].path))?;
    require(
        fixture.git(&damaged, &["cat-file", "-t", &oid])? == "blob\n",
        "SECURITY_MOCK_REMOVED_OBJECT_SETUP_FAILED",
    )?;
    fs::remove_file(damaged.join(".git/objects").join(&oid[..2]).join(&oid[2..]))
        .private("SECURITY_FIXTURE_IO")?;
    require(
        fixture
            .git_result(&damaged, &["cat-file", "-t", &oid])?
            .completed_nonzero(),
        "SECURITY_MOCK_REMOVED_OBJECT_FAILURE_NOT_PROVEN",
    )?;
    let result = evaluator(fixture, &damaged, "evaluator-removed-object", |session| {
        session.resolve(&revision, 0).map(|_| ())
    });
    require(
        failed_at(&result, "SECURITY_CLASSIFIER_BLOB_TYPE_READ_FAILED"),
        "SECURITY_MOCK_REMOVED_OBJECT_STAGE_FAILED",
    )?;
    for bytes in [
        b"bad".as_slice(),
        b"100644 blob x\twrong\0",
        b"100644 blob 0000000000000000000000000000000000000000\twrong\0",
    ] {
        require(
            failed_at(
                &classifier_git::tree_entry(bytes, 0),
                "SECURITY_CLASSIFIER_TREE_INVALID",
            ),
            "SECURITY_MOCK_TREE_GRAMMAR_FAILED",
        )?;
    }
    diagnostic("INFO", "SECURITY_MOCK_METADATA_ACTUAL_GIT_RESOLUTION_PASS");
    Ok(())
}
