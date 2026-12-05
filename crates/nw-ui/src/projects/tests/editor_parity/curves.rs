use super::*;
use crate::projects::widgets::effects::{EffectEdit, exercise_curves_draft};
use nw_domain::projects::{EntityId, effects::ClipEffect};

pub(super) fn exercise() {
    let clip = selected_clip_id(0);
    let (mut app, port, ctx) = group_selection_ready(2);
    app.project_edit_effect(EffectEdit::AddCurves, &ctx);
    let (add, _) = port.pop();
    let identity = json!([{"input_code":0,"output_code":0},{"input_code":255,"output_code":255}]);
    assert_eq!(add.command.id, "effects.add");
    assert_eq!(
        add.params,
        json!({"clip_id":clip,"effect":{"capability_id":"nw.video.color.curves",
            "signal_domain":"rgb8","bypass":false,"settings":{"interpolation":"pchip",
                "master":identity,"red":identity,"green":identity,"blue":identity}}})
    );
    assert_eq!(add.project.unwrap().expected_revision.as_deref(), Some("1"));
    assert!(app.projects.stale && port.empty());

    let effect = ClipEffect {
        id: EntityId::parse("36f09254-96be-4da5-9ccb-9c1525e35919").unwrap(),
        effect: serde_json::from_value(add.params["effect"].clone()).unwrap(),
    };
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.picture_effects = vec![effect.clone()];
    let edited = exercise_curves_draft(group, &clip, &effect);
    let key = &edited.effect.enable_keys()[0];
    app.project_edit_effect(
        EffectEdit::Update {
            item: edited.clone(),
            index: Some(0),
        },
        &ctx,
    );
    let (update, _) = port.pop();
    assert_eq!(update.command.id, "effects.update");
    assert_eq!(
        update.params,
        json!({"clip_id":clip,"effect_id":effect.id,"index":0,
            "effect":{"capability_id":"nw.video.color.curves","signal_domain":"rgb8","bypass":true,
                "enable_keys":[{"id":key.id,"source_time":{"num":"1","den":"4"},"enabled":false}],
                "settings":{"interpolation":"pchip","master":[{"input_code":0,"output_code":0},
                    {"input_code":127,"output_code":175},{"input_code":255,"output_code":255}],
                    "red":[{"input_code":0,"output_code":255},{"input_code":255,"output_code":0}],
                    "green":identity,"blue":identity}}})
    );
    assert_eq!(
        update.project.unwrap().expected_revision.as_deref(),
        Some("1")
    );
    assert_eq!(update.idempotency_key, Some(update.request_id));
    assert_eq!(
        app.projects.group.as_ref().unwrap().picture_effects,
        vec![effect]
    );

    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.clip.as_mut().unwrap().locked = true;
    app.project_edit_effect(
        EffectEdit::Update {
            item: edited,
            index: None,
        },
        &ctx,
    );
    assert!(port.empty());
}
