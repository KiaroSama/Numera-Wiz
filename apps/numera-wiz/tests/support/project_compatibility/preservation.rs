//! Run the ordered seven-owner preservation and adoption journey.
use super::frozen_plans::{frozen_plans, insert_storage_fixtures};
use super::*;

pub(super) async fn scenario(evidence: &Evidence) -> Result<()> {
    let configuration = configuration(evidence)?;
    let temporary = tempfile::tempdir()?;
    let root = security::private_directory(&temporary.path().join("compatibility-root"))?;
    let root = fs::canonicalize(root)?;
    ensure!(
        !root.starts_with(
            configuration
                .old
                .path
                .parent()
                .context("Prior executable parent")?
        ) && !root.starts_with(
            configuration
                .new
                .path
                .parent()
                .context("Current executable parent")?
        ),
        "Fixture root must be outside executable directories"
    );
    let requests = security::private_directory(&root.join("requests"))?;
    let mut epochs = BTreeSet::new();
    let mut root_id = None;

    evidence.record(json!({"phase":"prior-born-profile"}))?;
    let mut owner = Owner::start(
        &configuration.old,
        &root,
        &mut epochs,
        &mut root_id,
        evidence,
    )
    .await?;
    let old_registry = owner.record.registry.clone();
    let issued = owner
        .command(&query("access.replay_scope.create", json!({})), evidence)
        .await?;
    let scope = text(&issued["result"], "replay_scope")?;
    let original = durable(
        &scope,
        "compat-old-profile",
        "access.profiles.create",
        json!({"name":"compat-legacy","read_roots":[],"write_roots":[]}),
        None,
    );
    retain_request(&requests, &original)?;
    let accepted = owner.command(&original, evidence).await?;
    retain_response(&requests, &accepted)?;
    same_receipt(&accepted, &owner.command(&original, evidence).await?)?;
    owner.stop(evidence).await?;
    let prior = closed(&root, "prior-before-fixtures", evidence)?;
    ensure!(
        prior.facts.store_version == 2
            && prior.rows.contains_key("profile/compat-legacy")
            && prior.rows.keys().any(|key| key.starts_with("receipt/")),
        "Prior executable did not create schema2 profile/receipt facts"
    );
    insert_storage_fixtures(&root, evidence)?;
    let original_raw = closed(&root, "O-before-any-current-startup", evidence)?;
    preserved(&prior, &original_raw, legacy_key)?;
    for (id, raw, _, _, _) in frozen_plans() {
        ensure!(
            original_raw
                .rows
                .get(&format!("plan/{id}"))
                .is_some_and(|bytes| bytes == raw.as_bytes()),
            "Original frozen fixture bytes differ"
        );
    }
    evidence.record(json!({"phase":"original-coverage","old_receipts":original_raw.rows.keys().filter(|key| key.starts_with("receipt/")).count(),"plans":original_raw.rows.keys().filter(|key| key.starts_with("plan/")).count(),"batch_plans":original_raw.rows.keys().filter(|key| key.starts_with("batch-plan/")).count(),"batch_plan_decoder_exercised":false}))?;

    evidence.record(json!({"phase":"current-actual-project"}))?;
    let mut owner = Owner::start(
        &configuration.new,
        &root,
        &mut epochs,
        &mut root_id,
        evidence,
    )
    .await?;
    ensure!(
        owner.record.registry != old_registry,
        "Current project registry must differ from prior binary registry"
    );
    legacy_reads(&mut owner, &original, &accepted, evidence).await?;
    let mut project = create_project(&mut owner, &scope, &requests, evidence).await?;
    ensure!(
        project
            .accepted
            .iter()
            .all(|(_, response)| response["receipt_id"] != accepted["receipt_id"]),
        "Project mutation reused prior profile receipt ID"
    );
    let semantic_a = semantic_project(&mut owner, &project, 5, evidence).await?;
    let (linked_project, linked_semantic_a) =
        linked::LinkedProject::create(&mut owner, &scope, &requests, evidence).await?;
    linked_project.distinct(&project, &semantic_a)?;
    linked_project.receipts(&project, &[&accepted])?;
    owner.stop(evidence).await?;
    let a = closed(&root, "A-current-project-schema2", evidence)?;
    ensure!(
        a.facts.store_version == 2,
        "Current startup silently changed legacy schema"
    );
    preserved(&original_raw, &a, legacy_key)?;
    for namespace in POPULATED_PROJECT_NAMESPACES {
        ensure!(
            a.facts
                .namespaces
                .get(*namespace)
                .is_some_and(|count| *count > 0),
            "Actual project fixture did not populate {namespace}"
        );
    }
    linked_project.dependencies(&project, &a, "A", evidence)?;
    ensure!(
        a.rows
            .keys()
            .filter(|key| key.starts_with("receipt/"))
            .count()
            >= 7,
        "Project durable receipts missing from closed A"
    );

    evidence.record(json!({"phase":"prior-reads-with-current-project"}))?;
    let mut owner = Owner::start(
        &configuration.old,
        &root,
        &mut epochs,
        &mut root_id,
        evidence,
    )
    .await?;
    ensure!(
        owner.record.registry == old_registry,
        "Prior registry changed across restarts"
    );
    legacy_reads(&mut owner, &original, &accepted, evidence).await?;
    let (_, conflict_code, conflict_stderr) = cli(
        &mut owner,
        &configuration.new,
        &root,
        &["commands", "list"],
        evidence,
        "commands list (deliberate cross-build attachment)",
    )
    .await?;
    ensure!(
        conflict_code == 4
            && String::from_utf8_lossy(&conflict_stderr.bytes).contains("OWNER_VERSION_CONFLICT"),
        "Cross-build owner attachment did not fail with OWNER_VERSION_CONFLICT/4"
    );
    owner.health_unchanged().await?;
    let still_owned: OwnerRecord = serde_json::from_slice(&security::read_private(
        &root.join("runtime/owner.json"),
        16384,
    )?)?;
    ensure!(
        still_owned.epoch == owner.record.epoch
            && still_owned.build == owner.record.build
            && still_owned.root_id == owner.record.root_id,
        "Conflicting client replaced private owner identity"
    );
    owner.stop(evidence).await?;
    let b = closed(&root, "B-prior-read-preservation", evidence)?;
    preserved(&original_raw, &b, legacy_key)?;
    projects_identical(&a, &b)?;
    linked_project.dependencies(&project, &b, "B", evidence)?;

    evidence.record(json!({"phase":"actual-prior-migration"}))?;
    let mut owner = Owner::start(
        &configuration.old,
        &root,
        &mut epochs,
        &mut root_id,
        evidence,
    )
    .await?;
    // Scope issuance changes clock/quota metadata, so it MUST precede review.
    let issued = owner
        .command(&query("access.replay_scope.create", json!({})), evidence)
        .await?;
    let migration_scope = text(&issued["result"], "replay_scope")?;
    let (reviewed, code, _) = cli(
        &mut owner,
        &configuration.old,
        &root,
        &["maintenance", "plan"],
        evidence,
        "maintenance plan (schema2 prior copy)",
    )
    .await?;
    ensure!(
        code == 0 && reviewed["ok"] == true,
        "Actual prior migration review failed"
    );
    let plan = reviewed["result"].clone();
    ensure!(
        plan["application_build"] == configuration.old.hash()?
            && plan["source_store_version"] == 2
            && plan["target_store_version"] == 3
            && plan["root_id"].as_str() == root_id.as_deref(),
        "Prior migration plan identities/versions differ"
    );
    let plan_file = requests.join("compat-old-migration-plan.json");
    security::write_private(&plan_file, &serde_json::to_vec(&plan)?, false)?;
    let migration_request = durable(
        &migration_scope,
        "compat-old-copy",
        "maintenance.migrate",
        json!({"plan":plan}),
        None,
    );
    retain_request(&requests, &migration_request)?;
    let migration_accepted = migration_cli(
        &mut owner,
        &configuration.old,
        &root,
        &plan_file,
        &migration_scope,
        evidence,
    )
    .await?;
    retain_response(&requests, &migration_accepted)?;
    ensure!(
        migration_accepted["receipt_id"] != accepted["receipt_id"]
            && project
                .accepted
                .iter()
                .all(|(_, response)| response["receipt_id"] != migration_accepted["receipt_id"]),
        "Fresh migration reused an existing business receipt ID"
    );
    ensure!(
        migration_accepted["result"]["state"] == "accepted",
        "Migration submit did not acknowledge acceptance"
    );
    linked_project.receipts(&project, &[&accepted, &migration_accepted])?;
    let migration_id = text(&migration_accepted["result"], "migration_id")?;
    ensure!(
        plan["id"] == migration_id,
        "Accepted migration changed reviewed identity"
    );
    same_receipt(
        &migration_accepted,
        &migration_cli(
            &mut owner,
            &configuration.old,
            &root,
            &plan_file,
            &migration_scope,
            evidence,
        )
        .await?,
    )?;
    let (inspected, code, _) = cli(
        &mut owner,
        &configuration.old,
        &root,
        &["maintenance", "inspect", &migration_id],
        evidence,
        "maintenance inspect",
    )
    .await?;
    ensure!(
        code == 0
            && inspected["ok"] == true
            && inspected["result"]["phase"] == "succeeded"
            && inspected["receipt_id"].is_null(),
        "Migration inspect must separately prove completion without inventing a receipt"
    );
    owner.stop(evidence).await?;
    let c = closed(&root, "C-prior-migrated-selected-target", evidence)?;
    ensure!(
        c.facts.store_version == 3 && c.activation.is_some(),
        "Prior migration did not select schema3 target"
    );
    preserved(&original_raw, &c, legacy_key)?;
    projects_identical(&a, &c)?;
    linked_project.dependencies(&project, &c, "C", evidence)?;
    guard(&c, &migration_id, "0")?;
    let rollback_c = rollback(&root, &plan, &original_raw, &a, "C-rollback", evidence)?;

    evidence.record(json!({"phase":"current-schema3-replay-and-adoption"}))?;
    let mut owner = Owner::start(
        &configuration.new,
        &root,
        &mut epochs,
        &mut root_id,
        evidence,
    )
    .await?;
    legacy_reads(&mut owner, &original, &accepted, evidence).await?;
    replay_project(&mut owner, &project, evidence).await?;
    linked_project.replay(&mut owner, evidence).await?;
    same_receipt(
        &migration_accepted,
        &owner.command(&migration_request, evidence).await?,
    )?;
    same_receipt(
        &migration_accepted,
        &migration_cli(
            &mut owner,
            &configuration.new,
            &root,
            &plan_file,
            &migration_scope,
            evidence,
        )
        .await?,
    )?;
    let reopened = semantic_project(&mut owner, &project, 5, evidence).await?;
    ensure!(
        reopened == semantic_a,
        "Current schema3 reopen changed project entities/history"
    );
    ensure!(
        linked_project.semantic(&mut owner, evidence).await? == linked_semantic_a,
        "Current schema3 reopen changed linked revision-7 entities/history/redo"
    );
    let edit = durable(
        &scope,
        "compat-adoption-move",
        "clips.move",
        json!({"clip_ids":[project.left,project.right],"delta":{"num":"1","den":"1"},"collision":"reject","link_policy":"expand"}),
        Some((&project.id, 5)),
    );
    project_write(
        &mut owner,
        edit,
        6,
        &requests,
        evidence,
        &mut project.accepted,
    )
    .await?;
    let moved = &project.accepted.last().context("Adoption receipt")?.1;
    ensure!(
        moved["receipt_id"] != migration_accepted["receipt_id"]
            && moved["receipt_id"] != accepted["receipt_id"],
        "Fresh adoption edit reused an old receipt ID"
    );
    linked_project.receipts(&project, &[&accepted, &migration_accepted])?;
    let semantic_d = semantic_project(&mut owner, &project, 6, evidence).await?;
    owner.stop(evidence).await?;
    let d = closed(&root, "D-current-business-adoption", evidence)?;
    linked_project.dependencies(&project, &d, "D", evidence)?;
    linked_project.preserved(&a, &d)?;
    preserved(&original_raw, &d, legacy_key)?;
    preserved(&c, &d, |key| key.starts_with("receipt/"))?;
    let guard_d = guard(&d, &migration_id, "1")?;
    let rollback_d = rollback(&root, &plan, &original_raw, &a, "D-rollback", evidence)?;
    same_rollback(&rollback_c, &rollback_d)?;

    evidence.record(json!({"phase":"prior-schema3-reader-and-replay"}))?;
    let mut owner = Owner::start(
        &configuration.old,
        &root,
        &mut epochs,
        &mut root_id,
        evidence,
    )
    .await?;
    legacy_reads(&mut owner, &original, &accepted, evidence).await?;
    same_receipt(
        &migration_accepted,
        &migration_cli(
            &mut owner,
            &configuration.old,
            &root,
            &plan_file,
            &migration_scope,
            evidence,
        )
        .await?,
    )?;
    let (not_required, code, _) = cli(
        &mut owner,
        &configuration.old,
        &root,
        &["maintenance", "plan"],
        evidence,
        "maintenance plan (schema3 no-migration)",
    )
    .await?;
    ensure!(
        code == 3
            && not_required["ok"] == false
            && not_required["error"]["code"] == "MIGRATION_NOT_REQUIRED",
        "Actual prior schema3 maintenance result differs"
    );
    owner.stop(evidence).await?;
    let e = closed(&root, "E-prior-schema3-preservation", evidence)?;
    preserved(&original_raw, &e, legacy_key)?;
    projects_identical(&d, &e)?;
    linked_project.dependencies(&project, &e, "E", evidence)?;
    ensure!(
        guard(&e, &migration_id, "1")? == guard_d,
        "Prior reader/replay changed adoption bytes"
    );
    let rollback_e = rollback(&root, &plan, &original_raw, &a, "E-rollback", evidence)?;
    same_rollback(&rollback_c, &rollback_e)?;

    evidence.record(json!({"phase":"final-current-reopen"}))?;
    let mut owner = Owner::start(
        &configuration.new,
        &root,
        &mut epochs,
        &mut root_id,
        evidence,
    )
    .await?;
    legacy_reads(&mut owner, &original, &accepted, evidence).await?;
    replay_project(&mut owner, &project, evidence).await?;
    linked_project.replay(&mut owner, evidence).await?;
    same_receipt(
        &migration_accepted,
        &owner.command(&migration_request, evidence).await?,
    )?;
    ensure!(
        semantic_project(&mut owner, &project, 6, evidence).await? == semantic_d,
        "Final current semantic project differs after prior schema3 reader"
    );
    ensure!(
        linked_project.semantic(&mut owner, evidence).await? == linked_semantic_a,
        "Final linked revision-7 semantics/history/redo differ after prior schema3 reader"
    );
    owner.stop(evidence).await?;
    let final_raw = closed(&root, "final-current-replay-preservation", evidence)?;
    linked_project.dependencies(&project, &final_raw, "final", evidence)?;
    preserved(&original_raw, &final_raw, legacy_key)?;
    projects_identical(&d, &final_raw)?;
    ensure!(
        guard(&final_raw, &migration_id, "1")? == guard_d,
        "Final replay/reopen changed adoption bytes"
    );
    let rollback_final = rollback(&root, &plan, &original_raw, &a, "final-rollback", evidence)?;
    same_rollback(&rollback_c, &rollback_final)?;
    ensure!(
        epochs.len() == 7,
        "Every controlled owner must establish a new epoch"
    );
    evidence.record(json!({"phase":"complete","status":"passed","mode":"additive-preservation","owner_epochs":epochs.len(),"root_id":root_id,"project_id":project.id,"final_revision":"6","migration_id":migration_id,"fixture_version":2,"variant":"public-group-only","linked_fixture":linked_project.completion(),"base_project_namespaces_required_nonempty":POPULATED_PROJECT_NAMESPACES,"project_namespaces_required_nonempty":linked::combined_namespaces(),"project_dependency_rows":final_raw.facts.namespaces.get("project-dependency").copied().unwrap_or(0),"unlinked_project_dependency_rows":0,"linked_project_dependency_rows":2,"nonempty_group_dependency_preservation":"passed","mixed_av_preservation":"unqualified","semantic_input_dependency_preservation":"unqualified","legacy_v1":"shape/echo plus independently frozen digest and exact raw preservation","legacy_v2":"actual decoder acceptance plus independently frozen semantic digest and exact raw preservation","registered_media":false}))?;
    evidence.record(json!({"phase":"media-package-started","status":"running",
        "original_seven_epoch_assertions_completed":true,"same_600_second_aggregate":true}))?;
    media_lifecycle::run(media_lifecycle::Journey {
        configuration: &configuration,
        root: &root,
        epochs: &mut epochs,
        root_id: &mut root_id,
        evidence,
        scope: &scope,
        old_profile: (&original, &accepted),
        migration: (&migration_request, &migration_accepted),
        before: &final_raw,
        project: &project,
        linked_project: &linked_project,
    })
    .await?;
    Ok(())
}
