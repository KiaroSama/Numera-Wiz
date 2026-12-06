//! Selected picture attributes use captured project reads and ordinary edit history.
use super::*;
use nw_domain::projects::{
    clipboard::{APPLY_PICTURE_ATTRIBUTES, COPY},
    effects::PictureEffect,
    transitions,
};

async fn capture(fixture: &Fixture, clip: &EntityId) -> Value {
    let sequence = fixture
        .entity(clip)
        .payload::<Clip>("clip")
        .unwrap()
        .sequence_id;
    let mut request = fixture.request(
        COPY,
        "picture-attributes-copy",
        json!({"sequence_id":sequence,"clip_ids":[clip],"link_policy":"expand"}),
    );
    request.params["revision"] = json!(
        request
            .project
            .as_mut()
            .unwrap()
            .expected_revision
            .take()
            .unwrap()
    );
    request.idempotency_key = None;
    request.replay_scope = None;
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert!(
        response.ok && response.receipt_id.is_none(),
        "{:?}",
        response.error
    );
    response.result.unwrap()
}

pub(super) async fn append_selected_effects() {
    let fixture = Fixture::new().await;
    let (a, b, source, other) = (
        &fixture.clips[0],
        &fixture.clips[1],
        &fixture.clips[2],
        &fixture.clips[3],
    );
    fixture
        .accept(fixture.move_request(1, -12, "attributes-make-cut"))
        .await;
    fixture
        .accept(fixture.request(
            transitions::ADD,
            "attributes-transition",
            json!({"outgoing_clip":a,"incoming_clip":b,"frames_per_side":2}),
        ))
        .await;
    let effect = |channels: &str| {
        json!({
            "capability_id":"nw.video.color.invert_channels","channels":channels,"mix_basis_points":10000,"bypass":false
        })
    };
    let mut keyed = effect("green");
    keyed["enable_keys"] = json!([
        {"id":Uuid::new_v4().to_string(),"source_time":{"num":"0","den":"1"},"enabled":false}
    ]);
    for (clip, key, value) in [
        (source, "source-red", effect("red")),
        (source, "source-keyed", keyed),
        (source, "source-blue", effect("blue")),
        (b, "target-blue", effect("blue")),
    ] {
        fixture
            .accept(fixture.request("effects.add", key, json!({"clip_id":clip,"effect":value})))
            .await;
    }
    let source_capture = capture(&fixture, source).await;
    let source_old = fixture.raw(source);
    let source_stack = fixture.entity(source).clip_effects().unwrap();
    let target_old = fixture.raw(b);
    let previous = fixture.entity(b).clip_effects().unwrap();
    let selected = json!([source_stack[2].id, source_stack[0].id]);
    let params = json!({"source":source_capture,"target_clip_id":b,"effect_ids":selected});
    let apply = |key: &str, value: Value| fixture.request(APPLY_PICTURE_ATTRIBUTES, key, value);

    let mut tampered = params.clone();
    tampered["source"]["clipboard_digest"] = json!("0".repeat(64));
    fixture
        .reject_unchanged(apply("attributes-tampered", tampered), "CLIPBOARD_CONFLICT")
        .await;
    let mut mismatch = params.clone();
    mismatch["effect_ids"] = json!([source_stack[1].id]);
    fixture
        .reject_unchanged(
            apply("attributes-mismatched-clock", mismatch),
            "EFFECT_CLOCK_MISMATCH",
        )
        .await;
    let mut over = params.clone();
    over["effect_ids"] = json!([source_stack[0].id, source_stack[1].id, source_stack[2].id]);
    fixture
        .reject_unchanged(apply("attributes-over-limit", over), "RESOURCE_LIMIT")
        .await;
    let mut cross = params.clone();
    cross["target_clip_id"] = json!(other);
    fixture
        .reject_unchanged(
            apply("attributes-cross-sequence", cross),
            "VALIDATION_ERROR",
        )
        .await;
    let transition_source = capture(&fixture, b).await;
    let transition =
        json!({"source":transition_source,"target_clip_id":source,"effect_ids":[previous[1].id]});
    fixture
        .reject_unchanged(
            apply("attributes-transition-exclusion", transition),
            "VALIDATION_ERROR",
        )
        .await;

    let request = apply("attributes-apply", params.clone());
    let committed = fixture.accept(request.clone()).await;
    assert_eq!(fixture.accept(request).await, committed);
    assert_eq!(committed["changed_ids"], json!([b]));
    let new = fixture.entity(b).clip_effects().unwrap();
    assert_eq!(new.len(), 4);
    assert_eq!(new[0], previous[0]);
    assert_eq!(new[3], previous[1]);
    assert!(matches!(new[3].effect, PictureEffect::DipToBlack { .. }));
    assert_eq!(new[1].effect, source_stack[0].effect);
    assert_eq!(new[2].effect, source_stack[2].effect);
    assert_ne!(new[1].id, source_stack[0].id);
    assert_ne!(new[2].id, source_stack[2].id);
    assert_eq!(
        committed["created"]["effect_ids"],
        json!([new[1].id, new[2].id])
    );
    assert_eq!(fixture.raw(source), source_old);
    fixture
        .reject_unchanged(apply("attributes-stale-capture", params), "STALE_REVISION")
        .await;
    let target_committed = fixture.raw(b);
    fixture
        .accept(fixture.request("history.undo", "attributes-undo", json!({})))
        .await;
    assert_eq!(fixture.raw(b), target_old);
    fixture
        .accept(fixture.request("history.redo", "attributes-redo", json!({})))
        .await;
    assert_eq!(fixture.raw(b), target_committed);

    let source_clip: Clip = fixture.entity(source).payload("clip").unwrap();
    let duplicate = fixture.accept(fixture.request(nw_domain::projects::clipboard::DUPLICATE,
        "attributes-duplicate-same-clock", json!({"sequence_id":source_clip.sequence_id,
        "sequence_start":{"num":"2","den":"1"},"clip_ids":[source],"link_policy":"expand","collision":"reject"}))).await;
    let precise_target =
        EntityId::parse(duplicate["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
    let precise: Clip = fixture.entity(&precise_target).payload("clip").unwrap();
    assert_eq!(precise.source_id, source_clip.source_id);
    assert_eq!(precise.source_range, source_clip.source_range);
    let current = capture(&fixture, source).await;
    let keyed = fixture
        .accept(apply(
            "attributes-exact-key-clock",
            json!({"source":current,
        "target_clip_id":precise_target,"effect_ids":[source_stack[1].id]}),
        ))
        .await;
    let stack = fixture.entity(&precise_target).clip_effects().unwrap();
    let inserted = stack.last().unwrap();
    assert_eq!(keyed["created"]["effect_ids"], json!([inserted.id]));
    assert_ne!(inserted.id, source_stack[1].id);
    assert_eq!(
        inserted.effect.enable_keys(),
        source_stack[1].effect.enable_keys()
    );
}
