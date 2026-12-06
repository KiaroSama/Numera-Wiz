//! Hosted conformance checks over the pinned source corpus and synthetic claims.
use super::{
    EFFECTS, EffectOutcome, Scope, effect_subjects, load, obligation_report, read_pinned,
    verify_claims,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

pub(super) fn run(root: &Path) -> Result<()> {
    let requirements = load(root)?;
    ensure!(
        requirements.len() == 1861,
        "Expected the exact revision 7 obligation inventory"
    );
    let report = obligation_report(&requirements);
    let entries = report["obligations"]
        .as_array()
        .context("Source scope report obligations")?;
    ensure!(
        entries.len() == 1861,
        "The producer dropped source obligations"
    );

    specialized_evidence_policy(&requirements, entries)?;

    let commands = ["C:filmcraft:clip.rename", "C:filmcraft:clip.enable"];
    let mut selected = BTreeMap::new();
    for obligation in commands {
        selected.insert(obligation.to_owned(), requirements[obligation].clone());
    }
    let representative = &selected[commands[0]];
    let subject = &representative.subjects[0];
    let variant = &representative.variant;
    let mut claims: Vec<Value> = representative.surfaces.iter().map(|surface| {
        json!({
            "key": {"subject_id": subject, "variant": variant, "surface": surface, "platform": "linux-x64"},
            "required_outcome": "pass", "source_obligations": commands,
        })
    }).collect();
    ensure!(
        claims.len() == 5,
        "The canonical clip route requires all five command surfaces"
    );
    verify_claims(&selected, &json!({"cases": claims}))
        .context("Aliases with one canonical operation must be able to share each surface case")?;

    let good = claims.clone();
    claims.pop();
    ensure!(
        verify_claims(&selected, &json!({"cases": claims})).is_err(),
        "One missing surface must block source obligation closure"
    );
    let mut dropped = good.clone();
    for case in &mut dropped {
        case["source_obligations"] = json!([commands[0]]);
    }
    ensure!(
        verify_claims(&selected, &json!({"cases": dropped})).is_err(),
        "One erased donor input cannot disappear inside a covered canonical alias"
    );

    let mut relabeled = good;
    relabeled[0]["key"]["variant"] = json!("ui.selection.set");
    ensure!(
        verify_claims(&selected, &json!({"cases": relabeled})).is_err(),
        "A different canonical action cannot qualify the selected source obligations"
    );

    let conditional = "B:effectcraft:ec.color.leavecolor:nw.video.color.hue_isolation";
    let primary = "B:effectcraft:ec.color.leavecolor:nw.video.color.rgb_isolation";
    ensure!(
        requirements[conditional].variant != requirements[primary].variant,
        "The conditional hue semantic must survive the RGB alias"
    );
    for (id, variant) in [
        ("A:F01-A", "F01-A"),
        ("A:config:input_path", "F02-A"),
        ("A:correction:D22", "D22"),
        ("D:MUX-M01:MX7-J12", "MX7-J12"),
        ("scenario:D6-J06", "D6-J06"),
    ] {
        ensure!(
            requirements[id].variant == variant,
            "Source route changed: {id}"
        );
    }
    effect_ledger_policy(root, &requirements)
}

fn specialized_evidence_policy(scope: &Scope, report: &[Value]) -> Result<()> {
    let targets = [
        "C:filmcraft:timeline.toggleTargetV1",
        "C:filmcraft:timeline.toggleTargetV8",
    ];
    let entry_at = |id: &str| {
        report
            .iter()
            .find(|row| row["id"] == id)
            .context("Missing pinned source obligation")
    };
    for (id, ordinal) in targets.into_iter().zip([1, 8]) {
        let row = entry_at(id)?;
        let binding = format!("visible_track_ordinal={ordinal}");
        ensure!(
            row["canonical_parameters"]
                .as_str()
                .is_some_and(|parameters| {
                    parameters
                        .split(';')
                        .any(|parameter| parameter.trim() == binding)
                })
                && row["required_source_proof"]["kind"] == "observed_command_bindings"
                && row["required_source_proof"]["canonical_assignments"]
                    .as_array()
                    .is_some_and(|bindings| bindings.contains(&json!(binding))),
            "The fixed numbered targeting binding was dropped"
        );
    }
    let target_scope = targets
        .into_iter()
        .map(|id| (id.to_owned(), scope[id].clone()))
        .collect();
    let rule = &scope[targets[0]];
    let cases: Vec<_> = rule.surfaces.iter().map(|surface| json!({
        "key":{"subject_id":rule.subjects[0],"variant":rule.variant,"surface":surface,"platform":"linux-x64"},
        "required_outcome":"pass","source_obligations":targets,
        "observed_command_parameters":{"visible_track_ordinal":1},
    })).collect();
    ensure!(
        verify_claims(&target_scope, &json!({"cases":cases})).is_err_and(|error| {
            error
                .to_string()
                .contains("authenticated command-parameter execution")
        }),
        "Generic surface assertions accepted fixed command bindings without an authenticated producer"
    );

    let parity = "D:MUX-M05:MX7-J11";
    let parity_rule = &scope[parity];
    let parity_report = &entry_at(parity)?["required_source_proof"];
    ensure!(
        parity_report["kind"] == "observed_cleanup_surface_parity"
            && parity_report["direct_http_ports"] == json!(["default", "nondefault"])
            && parity_report["compare_generated_plan_or_job_ids"] == false
            && parity_report["verify_same_scope_retry_receipt"] == true,
        "The pinned cleanup parity proof requirements were dropped"
    );
    let parity_scope = BTreeMap::from([(parity.into(), parity_rule.clone())]);
    let cases: Vec<_> = parity_rule
        .surfaces
        .iter()
        .enumerate()
        .map(|(index, surface)| {
            json!({
                "key":{"subject_id":parity_rule.subjects[0],"variant":"MX7-J11","surface":surface,
                    "platform":"linux-x64","input_sha256":format!("{index:064x}")},
                "required_outcome":"pass","source_obligations":[parity],
                "claimed_parity":{"http_ports":["default"],"normalized":true},
            })
        })
        .collect();
    ensure!(
        verify_claims(&parity_scope, &json!({"cases":cases})).is_err_and(|error| {
            error
                .to_string()
                .contains("authenticated normalized cleanup parity")
        }),
        "Separate surface cases or a self-declared parity field closed the cleanup obligation"
    );
    Ok(())
}

fn effect_ledger_policy(root: &Path, scope: &Scope) -> Result<()> {
    const SUBJECT: &str = "nw.audio.cleanup.dereverb";
    const UNAVAILABLE: &str = "B:filmcraft:dereverb:nw.audio.cleanup.dereverb";
    const SUPPORTED_ALIAS: &str = "synthetic:supported-alias";
    const BOUNDARY: &str =
        "Late-reverberation suppression using a delayed spectral reverberation model.";
    let declarations = effect_subjects(scope);
    ensure!(
        declarations.len() == 481
            && declarations
                .iter()
                .filter(|row| row["required_qualification_status"] == "unavailable")
                .count()
                == 20,
        "Pinned effect subjects or unavailable boundaries changed"
    );
    let unavailable = json!({"category":"unsupported_semantics", "boundary":BOUNDARY});
    ensure!(
        declarations.iter().any(|row| row["subject_id"] == SUBJECT
            && row["subject_kind"] == "capability"
            && row["permitted_unavailability"] == json!([unavailable])),
        "Expected the exact pinned unsupported effect boundary"
    );
    ensure!(
        read_pinned(
            &root.join("docs/research-pack"),
            (EFFECTS.0, &"0".repeat(64))
        )
        .is_err(),
        "An incorrect source digest cannot declare an unavailable effect"
    );

    let unsupported = scope[UNAVAILABLE].clone();
    let mut supported = unsupported.clone();
    supported.effect_outcome = Some(EffectOutcome::Pass);
    let routes = BTreeMap::from([
        (UNAVAILABLE.into(), unsupported),
        (SUPPORTED_ALIAS.into(), supported),
    ]);
    let tracked = effect_subjects(&routes);
    ensure!(
        tracked.len() == 1 && tracked[0]["required_qualification_status"] == "qualified",
        "An admitted alias makes that capability require qualification"
    );

    let candidate = "a".repeat(64);
    let input = "b".repeat(64);
    let artifact = "c".repeat(64);
    let run = "https://github.com/KiaroSama/Numera-Wiz/actions/runs/42";
    let make_case = |source, surface, variant, outcome| {
        json!({
            "key": {"subject_id":SUBJECT,"variant":variant,"platform":"linux-x64","browser":"none",
                "backend":"software","surface":surface,"suite":"synthetic-policy-check","fixture":"fixture",
                "input_sha256":input},
            "required_outcome": outcome, "source_obligations":[source]
        })
    };
    let mut cases = Vec::new();
    for &surface in scope[UNAVAILABLE].surfaces {
        let mut rejected = make_case(UNAVAILABLE, surface, SUBJECT, "documented_unavailable");
        rejected["unavailability"] = unavailable.clone();
        cases.push(rejected);
        cases.push(make_case(
            SUPPORTED_ALIAS,
            surface,
            "nw.audio.cleanup.dereverb/supported",
            "pass",
        ));
    }
    let required = json!({"schema_version":1, "candidate_sha256":candidate, "cases":cases});
    verify_claims(&routes, &required)?;

    let mut conflicting = required.clone();
    conflicting["cases"][0]["source_obligations"] = json!([UNAVAILABLE, SUPPORTED_ALIAS]);
    ensure!(
        verify_claims(&routes, &conflicting).is_err(),
        "A refusal cannot qualify an admitted alias"
    );
    let mut undeclared = required.clone();
    undeclared["cases"][0]["unavailability"]["boundary"] = json!("Any audio cleanup");
    ensure!(
        verify_claims(&routes, &undeclared).is_err(),
        "An unpinned semantic boundary cannot qualify"
    );
    let mut spoofed = required.clone();
    spoofed["cases"][0]["key"]["subject_id"] = json!("nw.audio.cleanup.untracked");
    ensure!(
        verify_claims(&routes, &spoofed).is_err(),
        "An effect obligation cannot move to a different subject"
    );
    let mut incomplete = required.clone();
    incomplete["cases"]
        .as_array_mut()
        .context("Effect required cases")?
        .remove(1);
    ensure!(
        verify_claims(&routes, &incomplete).is_err(),
        "An admitted alias must retain every source surface"
    );

    let rows = required["cases"].as_array().context("Effect required cases")?.iter().map(|case| {
        let mut actual = json!({"key":case["key"],"source_obligations":case["source_obligations"],"status":"pass",
            "outcome":case["required_outcome"],"artifact_sha256":artifact,"ci_run_url":run,
            "runner_version":"synthetic-policy-check","assertions":["synthetic assertion"],"evidence_location":"self-check"});
        if let Some(boundary) = case.get("unavailability") {
            actual["unavailability"] = boundary.clone();
        }
        actual
    }).collect::<Vec<_>>();
    let observed = json!({"schema_version":1,"candidate_sha256":candidate,"cases":rows});
    let ledger = json!({"schema_version":1,"candidate_sha256":candidate,"records":[{
        "subject_id":SUBJECT,"subject_kind":"capability","status":"qualified",
        "evidence":[
            {"artifact_sha256":artifact,"ci_run_url":run,"asserted_domain":SUBJECT,
                "observed_outcome":"documented_unavailable"},
            {"artifact_sha256":artifact,"ci_run_url":run,"asserted_domain":"nw.audio.cleanup.dereverb/supported",
                "observed_outcome":"pass"}
        ]
    }]});
    let validate = super::super::validate_documents;
    validate(&required, &observed, &tracked, &ledger)?;
    let derived = super::super::ledger::derive(&required, &observed, &tracked)?;
    ensure!(
        derived["records"][0]["status"] == "qualified"
            && derived["records"][0]["evidence"]
                .as_array()
                .is_some_and(|entries| entries.len() == 2),
        "A qualified capability must keep both its supported and permitted refusal evidence"
    );
    let mut incomplete = observed.clone();
    incomplete["cases"]
        .as_array_mut()
        .context("Effect observed cases")?
        .pop();
    ensure!(
        validate(&required, &incomplete, &tracked, &ledger).is_err(),
        "A declared effect requires actual observations"
    );
    ensure!(
        super::super::ledger::derive(&required, &incomplete, &tracked).is_err(),
        "An unobserved source case cannot produce a complete ledger"
    );
    let mut wrong_status = ledger.clone();
    wrong_status["records"][0]["status"] = json!("unavailable");
    ensure!(
        validate(&required, &observed, &tracked, &wrong_status).is_err(),
        "An admitted alias rules out an unavailable ledger status"
    );
    let mut wrong_subject = ledger;
    wrong_subject["records"][0]["subject_id"] = json!("nw.audio.cleanup.untracked");
    ensure!(
        validate(&required, &observed, &tracked, &wrong_subject).is_err(),
        "Runtime evidence cannot declare an effect subject"
    );
    Ok(())
}
