//! Check an observed discovery result against the pinned FilmCraft boundary.
use serde_json::{Value, json};

pub(super) const DEREVERB: &str = "nw.audio.cleanup.dereverb";

pub(super) fn observe(catalog: &Value) -> Value {
    let unavailable = &catalog["documented_unavailable_effects"];
    assert_eq!(
        unavailable,
        &json!([{
            "capability_id": DEREVERB,
            "label": "DeReverb",
            "category": "unsupported_semantics",
            "boundary": "Late-reverberation suppression using a delayed spectral reverberation model.",
            "reason": "No admitted route for the specifically identified semantic function in the pinned FFmpeg profile.",
            "runnable": false,
        }]),
        "Discovery must report the exact pinned unavailable processor"
    );
    let commands = catalog["commands"].as_array().expect("Active command list");
    assert!(
        commands.iter().all(|command| command["id"] != DEREVERB),
        "DeReverb appeared as a runnable command"
    );
    for supported in ["effects.add", "effects.update", "effects.remove"] {
        assert!(
            commands.iter().any(|command| command["id"] == supported),
            "The supported effect editor lost {supported}"
        );
    }
    unavailable.clone()
}
