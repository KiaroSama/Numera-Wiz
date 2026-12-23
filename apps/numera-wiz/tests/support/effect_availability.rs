//! Check a live discovery result against the pinned Annex B boundary.
use serde_json::Value;
use sha2::{Digest, Sha256};

const EXPECTED_COUNT: usize = 20;
// Ordered [ID, label, category, boundary, reason, runnable] field projection
// of the unsupported rows in the pinned Annex B donor coverage CSV.
const EXPECTED_SHA256: &str = "9fb874cdece9de6544543bc5fc6a956d89fc549d5231d74700d156ebf0e3b989";

pub(super) fn observe(catalog: &Value) -> Value {
    let unavailable = &catalog["documented_unavailable_effects"];
    let rows = unavailable.as_array().expect("Unavailable effect records");
    let commands = catalog["commands"].as_array().expect("Active command list");
    assert_eq!(rows.len(), EXPECTED_COUNT);
    let observed: Vec<_> = rows
        .iter()
        .map(|row| {
            assert_eq!(row.as_object().expect("Effect record").len(), 6);
            assert_eq!(row["runnable"], false);
            let id = row["capability_id"].as_str().expect("Effect capability ID");
            assert!(
                commands.iter().all(|command| command["id"] != id),
                "{id} appeared as a runnable command"
            );
            [
                &row["capability_id"],
                &row["label"],
                &row["category"],
                &row["boundary"],
                &row["reason"],
                &row["runnable"],
            ]
        })
        .collect();
    let observed_sha256 = hex::encode(Sha256::digest(serde_json::to_vec(&observed).unwrap()));
    assert_eq!(
        observed_sha256, EXPECTED_SHA256,
        "Discovery must report the exact pinned unavailable processor records"
    );
    for supported in ["effects.add", "effects.update", "effects.remove"] {
        assert!(
            commands.iter().any(|command| command["id"] == supported),
            "The supported effect editor lost {supported}"
        );
    }
    unavailable.clone()
}
