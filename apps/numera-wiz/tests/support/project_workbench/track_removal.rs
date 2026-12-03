//! Physical input and accepted owner edits for removal and Undo of an empty track.
use super::{
    Driver, Graph, PAGE, activate, entity, id,
    painted_gaps::{sidebar_label, toolbar_label},
    read, select_track,
};
use nw_domain::projects::track_remove::COMMAND;
use serde_json::{Value, json};

const AUDIO_LABEL: &str = "Audio C Audio";

async fn track_page<D: Driver>(driver: &mut D, graph: &Graph) -> Vec<Value> {
    let page = read(
        driver,
        "sequences.inspect",
        json!({"projection":"track_page","sequence_id":graph.sequence,"limit":PAGE,"revision":graph.revision}),
        Some(&graph.project),
    )
    .await;
    assert_eq!(page["project_revision"], graph.revision);
    assert_eq!(page["count_accuracy"], "exact");
    assert!(page["next_cursor"].is_null());
    page["items"]
        .as_array()
        .expect("Current track rows")
        .clone()
}

async fn surviving_clip<D: Driver>(driver: &mut D, graph: &Graph, clip: &Value, source: &Value) {
    assert_eq!(&entity(driver, graph, &graph.left).await, clip);
    assert_eq!(
        &entity(driver, graph, &id(&clip["source_id"])).await,
        source
    );
}

pub(super) async fn verify<D: Driver>(
    driver: &mut D,
    graph: &mut Graph,
    clip: &Value,
    source: &Value,
) {
    let before = track_page(driver, graph).await;
    assert_eq!(before.len(), 3);
    assert_eq!(before[0]["id"], graph.solid_track);
    assert_eq!(before[0]["clip_count"], 1);
    assert_eq!(before[1]["id"], graph.source_track);
    assert_eq!(before[1]["name"], "Source C");
    assert_eq!(before[1]["clip_count"], 0);
    assert!(matches!(
        before[1].get("locked"),
        None | Some(Value::Bool(false))
    ));
    assert_eq!(before[2]["name"], "Audio C");

    // The first solid clip is already present. The sidebar still has room for confirmation.
    select_track(driver, 0, 1, 6, "track-remove-selection").await;
    let audio_before =
        sidebar_label(driver, "track-remove-three-tracks", AUDIO_LABEL, 475..=550).await;
    let disclosure =
        sidebar_label(driver, "track-remove-disclosure", "Remove track", 550..=670).await;
    driver.click(disclosure.0, disclosure.1).await;
    let confirm = sidebar_label(
        driver,
        "track-remove-confirm",
        "Remove empty track",
        550..=705,
    )
    .await;
    let remove = activate(driver, confirm.0, confirm.1, COMMAND, 8).await;
    assert_eq!(
        remove.expected_revision.as_deref(),
        Some(graph.revision.as_str())
    );
    graph.accept(&remove);

    let removed = track_page(driver, graph).await;
    assert_eq!(removed, vec![before[0].clone(), before[2].clone()]);
    surviving_clip(driver, graph, clip, source).await;
    let audio_after = sidebar_label(
        driver,
        "track-remove-two-tracks",
        AUDIO_LABEL,
        audio_before.1 - 54..=audio_before.1 - 34,
    )
    .await;

    let undo_pointer = toolbar_label(driver, "track-remove-before-undo", "Undo").await;
    let undo = activate(driver, undo_pointer.0, undo_pointer.1, "history.undo", 8).await;
    assert_eq!(
        undo.expected_revision.as_deref(),
        Some(graph.revision.as_str())
    );
    assert_ne!(undo.request_id, remove.request_id);
    assert_ne!(undo.receipt, remove.receipt);
    graph.accept(&undo);

    let restored = track_page(driver, graph).await;
    assert_eq!(restored, before);
    surviving_clip(driver, graph, clip, source).await;
    let audio_restored = sidebar_label(
        driver,
        "track-remove-restored",
        AUDIO_LABEL,
        audio_before.1 - 10..=audio_before.1 + 10,
    )
    .await;
    driver.write(
        "track-removal",
        &json!({
            "schema_version":1, "identity":driver.metadata(),
            "project":graph.project, "sequence":graph.sequence,
            "removed_track":before[1]["id"], "surviving_clip":clip["id"], "surviving_source":source["id"],
            "remove":remove.evidence(COMMAND), "undo":undo.evidence("history.undo"),
            "original_tracks":before, "after_remove_tracks":removed, "after_undo_tracks":restored,
            "painted":{"disclosure":disclosure, "confirm":confirm, "undo":undo_pointer,
                "audio_before":audio_before, "audio_after":audio_after, "audio_restored":audio_restored},
        }),
    );
}
