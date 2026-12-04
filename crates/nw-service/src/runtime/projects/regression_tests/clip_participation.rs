//! Observe the authored clip flag, captured frame and exact history at each revision.
use super::*;
use nw_domain::{
    media::capture_mixed,
    projects::clip_participation::COMMAND,
    time::{Rational, TimeRange},
};
use std::collections::BTreeSet;

pub(super) async fn cases() {
    let f = Fixture::new().await;
    let [first, second, independent, outside] =
        [&f.clips[0], &f.clips[2], &f.clips[1], &f.clips[3]];
    let clip: Clip = f.entity(first).payload("clip").unwrap();
    let companion: Clip = f.entity(second).payload("clip").unwrap();
    let set = |key: &str, selected: &[&EntityId], enabled: Value| {
        f.request(
            COMMAND,
            key,
            json!({
                "clip_ids":selected, "enabled":enabled, "link_policy":"expand"
            }),
        )
    };
    f.accept(set("initial-disable", &[second], json!(false)))
        .await;
    f.accept(f.request(
        "clips.link",
        "enablement-link",
        json!({
            "clip_ids":[first,second],"link_policy":"expand"
        }),
    ))
    .await;

    let selected = [first, first, independent];
    let toggle = |key| set(key, &selected, json!("toggle_each"));
    f.reject_unchanged(
        set("invalid-enabled", &[first], json!("toggle")),
        "VALIDATION_ERROR",
    )
    .await;
    f.reject_unchanged(
        set("foreign-sequence", &[first, outside], json!(true)),
        "VALIDATION_ERROR",
    )
    .await;
    for locked in [true, false] {
        f.accept(f.request(
            "tracks.set_locked",
            &format!("enablement-track-lock-{locked}"),
            json!({
                "track_id":companion.track_id,"locked":locked
            }),
        ))
        .await;
        if locked {
            f.reject_unchanged(toggle("locked-linked-track"), "ENTITY_LOCKED")
                .await;
        }
    }
    for locked in [true, false] {
        f.accept(f.request(
            "clips.set_locked",
            &format!("enablement-clip-lock-{locked}"),
            json!({
                "clip_ids":[second],"locked":locked,"link_policy":"expand"
            }),
        ))
        .await;
        if locked {
            f.reject_unchanged(toggle("locked-linked-clip"), "ENTITY_LOCKED")
                .await;
        }
    }

    let observed = [first, second, independent];
    let before_entities = observed.map(|id| f.entity(id));
    let before = observed.map(|id| f.raw(id));
    assert_eq!(
        before_entities.each_ref().map(|entity| entity.enabled),
        [true, false, true]
    );
    let untouched = [outside, &f.sources[0], &f.sources[1], &f.sources[2]];
    let original = untouched.map(|id| f.raw(id));
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(5, 1).unwrap(),
    };
    let visible = || {
        let read = f.service.store.project_read(f.project.as_str()).unwrap();
        let capture =
            capture_mixed(&read, &clip.sequence_id, read.header().revision, range).unwrap();
        capture
            .tracks
            .into_iter()
            .flat_map(|track| track.clips)
            .map(|clip| clip.id)
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(
        visible(),
        BTreeSet::from([first.clone(), independent.clone()])
    );

    let accepted_request = toggle("toggle-exact");
    let mut stale = toggle("toggle-stale");
    stale.project.as_mut().unwrap().expected_revision = Some("0".into());
    f.reject_unchanged(stale, "STALE_REVISION").await;
    let accepted = f
        .service
        .dispatch(f.context.clone(), accepted_request.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let result = accepted.result.as_ref().unwrap();
    let changes: Vec<EntityId> = serde_json::from_value(result["changed_ids"].clone()).unwrap();
    assert_eq!(changes.len(), observed.len());
    assert_eq!(
        changes.into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from(observed.map(Clone::clone))
    );
    let expected = before_entities.map(|mut entity| {
        entity.enabled = !entity.enabled;
        entity.bytes().unwrap()
    });
    assert_eq!(observed.map(|id| f.raw(id)), expected);
    assert_eq!(visible(), BTreeSet::from([second.clone()]));
    assert_eq!(untouched.map(|id| f.raw(id)), original);

    let noop_history = f.history_hash();
    let noop = f
        .accept(set("already-disabled", &[independent], json!(false)))
        .await;
    assert_eq!(noop["no_change"], true);
    assert_eq!(f.history_hash(), noop_history);
    f.accept(f.request("history.undo", "undo-enable-toggle", json!({})))
        .await;
    assert_eq!(observed.map(|id| f.raw(id)), before);
    assert_eq!(
        visible(),
        BTreeSet::from([first.clone(), independent.clone()])
    );
    f.accept(f.request("history.redo", "redo-enable-toggle", json!({})))
        .await;
    assert_eq!(observed.map(|id| f.raw(id)), expected);
    let current_revision = || {
        f.service
            .store
            .project_read(f.project.as_str())
            .unwrap()
            .header()
            .revision
    };
    let revision_before_replay = current_revision();
    let history_before_replay = f.history_hash();
    let replay = f
        .service
        .dispatch(f.context.clone(), accepted_request)
        .await;
    assert!(replay.ok, "{:?}", replay.error);
    assert_eq!(replay.receipt_id, accepted.receipt_id);
    assert_eq!(replay.result, accepted.result);
    assert_eq!(current_revision(), revision_before_replay);
    assert_eq!(f.history_hash(), history_before_replay);
    assert_eq!(visible(), BTreeSet::from([second.clone()]));
}
