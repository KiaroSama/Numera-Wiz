//! Exercise the typed Add Edit on every actual topology transport.
use super::editing::Journey;
use super::{Invocation, args, text};
use nw_domain::projects::add_edit::COMMAND;
use serde_json::json;

pub(super) async fn selected(
    journey: &Journey<'_, '_>,
    project: &str,
    sequence: &str,
    video_id: &str,
    audio_id: &str,
) {
    let request = |suffix: &str, command, params, cli, base| {
        Invocation::scoped_write(
            command,
            params,
            cli,
            &journey.scope,
            &format!("topology-{}-add-edit-{suffix}", journey.tag),
            Some((project, base)),
        )
    };
    // Restore the initial razor's video right half so both clips cross four seconds.
    let restore = request(
        "restore",
        "history.undo",
        json!({}),
        args(&["history", "undo"]),
        10,
    );
    let restored = journey.adapter.invoke(&restore).await;
    assert_eq!(restored["ok"], true, "{restored}");
    assert_eq!(restored["result"]["revision"], "11");
    let cut = request(
        "selected",
        COMMAND,
        json!({
            "sequence_id":sequence, "at_sequence":{"num":"4","den":"1"},
            "selected_clip_ids":[video_id,audio_id]
        }),
        args(&[
            "timeline",
            "add-edit",
            "--sequence",
            sequence,
            "--at",
            "4/1",
            "--clip",
            video_id,
            "--clip",
            audio_id,
        ]),
        11,
    );
    let result = journey.adapter.invoke(&cut).await;
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["result"]["revision"], "12");
    assert_eq!(result["result"]["created"]["no_change"], false);
    let ids = result["result"]["created"]["clip_ids"].as_array().unwrap();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    let changed = result["result"]["changed_ids"].as_array().unwrap();
    assert_eq!(changed.len(), 6);
    assert!(changed.contains(&json!(video_id)) && changed.contains(&json!(audio_id)));
    assert_eq!(journey.adapter.invoke(&cut).await, result);
    let undo = request(
        "undo",
        "history.undo",
        json!({}),
        args(&["history", "undo"]),
        12,
    );
    let undone = journey.adapter.invoke(&undo).await;
    assert_eq!(undone["ok"], true, "{undone}");
    assert_eq!(undone["result"]["revision"], "13");
    assert_eq!(
        undone["result"]["changed_ids"],
        result["result"]["changed_ids"]
    );
    assert_ne!(text(&result, "receipt_id"), text(&undone, "receipt_id"));
}
