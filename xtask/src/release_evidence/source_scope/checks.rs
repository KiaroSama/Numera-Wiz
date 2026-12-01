//! Hosted conformance checks over the pinned source corpus and synthetic claims.
use super::{load, obligation_report, verify_claims};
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

    let commands = [
        "C:filmcraft:timeline.toggleTargetV1",
        "C:filmcraft:timeline.toggleTargetV8",
    ];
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
        "The approved target toggles require five actual command surfaces"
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
    Ok(())
}
