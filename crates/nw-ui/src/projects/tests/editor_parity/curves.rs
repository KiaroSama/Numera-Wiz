use super::*;
use crate::projects::widgets::effects::{EFFECT_DRAFT_CLOSED, EffectEdit, exercise_curves_draft};
use nw_domain::projects::{
    CompositionPolicy, EntityId,
    effects::{ClipEffect, PictureEffect},
};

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
    let edited = exercise_curves_draft(group, &clip, &effect, None)
        .item()
        .unwrap();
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
        vec![effect.clone()]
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
    refresh_draft(&clip, &effect);
    generated_alpha(&clip, effect);
}

fn generated_alpha(clip: &str, effect: ClipEffect) {
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.picture_effects = vec![effect.clone()];
    group.sequence.as_mut().unwrap().settings.composition =
        Some(CompositionPolicy::EncodedRgb8StraightSourceOverV1);
    let root = group.summary["root_bin_id"].clone();
    let source = group.source.as_mut().unwrap();
    source["owner_id"] = root;
    source["enabled"] = json!(true);
    source["semantic_scope"] = json!("entity");
    source["envelope_version"] = json!(1);
    source["kind_version"] = json!(1);
    source["compatibility"] = json!("supported_or_optional_annotation");
    let edited = exercise_curves_draft(group, clip, &effect, Some(&ctx))
        .item()
        .unwrap();
    let accepted = app.projects.group.as_ref().unwrap().clone();
    type RejectedEdit = (&'static str, fn(&mut Group));
    let refused: [RejectedEdit; 11] = [
        ("unbound source", |group| group.source = None),
        ("registered source", |group| {
            group.source.as_mut().unwrap()["source_kind"] = json!("registered")
        }),
        ("different source ID", |group| {
            group.source.as_mut().unwrap()["id"] = json!(SELECT_TRACK)
        }),
        ("different root", |group| {
            group.source.as_mut().unwrap()["owner_id"] = json!(SELECT_SEQUENCE)
        }),
        ("disabled source", |group| {
            group.source.as_mut().unwrap()["enabled"] = json!(false)
        }),
        ("unsupported source", |group| {
            group.source.as_mut().unwrap()["compatibility"] = json!("read_only_affected_scope")
        }),
        ("opaque sequence", |group| {
            group.sequence.as_mut().unwrap().settings.composition = None
        }),
        ("another effect", |group| {
            let mut next = group.picture_effects[0].clone();
            next.id = EntityId::parse("123cc4bf-aa5c-485a-b529-a4a4674d3388").unwrap();
            group.picture_effects.push(next);
        }),
        ("disabled clip", |group| group.clip_enabled = false),
        ("read-only project", |group| {
            group.summary["read_only"] = json!(true)
        }),
        ("locked clip", |group| {
            group.clip.as_mut().unwrap().locked = true
        }),
    ];
    for (reason, replace) in refused {
        app.projects.group = Some(accepted.clone());
        replace(Arc::make_mut(app.projects.group.as_mut().unwrap()));
        app.project_edit_effect(
            EffectEdit::Update {
                item: edited.clone(),
                index: None,
            },
            &ctx,
        );
        assert!(port.empty(), "Alpha update sent for {reason}");
    }
    app.projects.group = Some(accepted);
    app.projects.stale = true;
    app.project_edit_effect(
        EffectEdit::Update {
            item: edited.clone(),
            index: None,
        },
        &ctx,
    );
    assert!(port.empty(), "Alpha update sent from a stale capture");
    app.projects.stale = false;
    app.project_edit_effect(
        EffectEdit::Update {
            item: edited,
            index: None,
        },
        &ctx,
    );
    let (update, _) = port.pop();
    assert_eq!(update.command.id, "effects.update");
    assert_eq!(update.params["clip_id"], clip);
    assert_eq!(update.params["effect_id"], effect.id.as_str());
    assert_eq!(
        update.project.unwrap().expected_revision.as_deref(),
        Some("1")
    );
    assert_eq!(update.idempotency_key, Some(update.request_id));
    assert_eq!(
        update.params["effect"]["settings"]["alpha"],
        json!([
            {"input_code":0,"output_code":255}, {"input_code":127,"output_code":64},
            {"input_code":255,"output_code":0},
        ])
    );
    assert_eq!(
        update.params["effect"]["enable_keys"][0]["source_time"],
        json!({"num":"1","den":"50"})
    );
    assert_eq!(update.params["effect"]["enable_keys"][0]["enabled"], false);
    assert_eq!(
        app.projects.group.as_ref().unwrap().picture_effects,
        vec![effect]
    );
}

fn refresh_draft(clip: &str, effect: &ClipEffect) {
    let (mut app, port, ctx) = group_selection_ready(2);
    let unrelated = ClipEffect {
        id: EntityId::parse("abf2069e-36a9-4ef2-9cdf-7f005759cca2").unwrap(),
        effect: PictureEffect::FlipHorizontal {
            bypass: false,
            enable_keys: Vec::new(),
        },
    };
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.picture_effects = vec![effect.clone(), unrelated.clone()];
    let generation = group.key.generation;
    let draft = exercise_curves_draft(group, clip, effect, None);
    let proposed = draft.item().unwrap();
    app.projects.effect_draft = Some(draft);

    app.project_refresh(&ctx);
    publish_effects(
        &mut app,
        &port,
        &ctx,
        "2",
        &[unrelated.clone(), effect.clone()],
    );
    assert_ne!(
        app.projects.group.as_ref().unwrap().key.generation,
        generation
    );
    assert_eq!(
        app.projects.effect_draft.as_ref().unwrap().item().unwrap(),
        proposed
    );

    app.project_edit_effect(
        EffectEdit::Update {
            item: proposed.clone(),
            index: None,
        },
        &ctx,
    );
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, "effects.update");
    assert_eq!(
        request
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("2")
    );
    assert_eq!(request.params["effect"], json!(proposed.effect));
    let mut accepted = nw_domain::commands::Response::success(
        &request.request_id,
        json!({"project_id":PROJECT,"revision":"3"}),
    );
    accepted.receipt_id = Some("fixture-receipt".into());
    reply(Ok(accepted));
    app.receive(&ctx);
    publish_effects(
        &mut app,
        &port,
        &ctx,
        "3",
        &[unrelated.clone(), proposed.clone()],
    );
    assert_eq!(
        app.projects.effect_draft.as_ref().unwrap().item().unwrap(),
        proposed
    );
    assert_ne!(app.status, EFFECT_DRAFT_CLOSED);

    app.project_refresh(&ctx);
    publish_effects(
        &mut app,
        &port,
        &ctx,
        "4",
        &[unrelated.clone(), effect.clone()],
    );
    assert!(app.projects.effect_draft.is_none() && port.empty());
    assert_eq!(app.status, EFFECT_DRAFT_CLOSED);

    let group = app.projects.group.as_ref().unwrap();
    app.projects.effect_draft = Some(exercise_curves_draft(group, clip, effect, None));
    app.project_refresh(&ctx);
    publish_effects(&mut app, &port, &ctx, "5", &[unrelated]);
    assert!(app.projects.effect_draft.is_none() && port.empty());
    assert_eq!(app.status, EFFECT_DRAFT_CLOSED);
}

fn publish_effects(
    app: &mut WizApp,
    port: &MockJsonClient,
    ctx: &egui::Context,
    revision: &str,
    effects: &[ClipEffect],
) {
    let ticket = format!("80000000-0000-4000-8000-00000000010{revision}");
    selected_prefix(app, port, ctx, &ticket, revision, &[SELECT_SEQUENCE], false);
    selected_tracks(app, port, ctx, &ticket, revision, 2);
    port.complete(selected_page(&ticket, revision, 0, 2, None));
    app.receive(ctx);
    let mut detail = selected_clip(&ticket, revision, 0);
    detail["entity"]["picture_effects"] = json!(effects);
    assert_eq!(
        port.complete(detail).params["entity_id"],
        selected_clip_id(0)
    );
    app.receive(ctx);
    assert!(app.projects.effect_draft.is_some());
    let source = json!({"entity":{"id":SELECT_SOURCE,"kind":"source_binding",
        "source_kind":"solid_color","rgba":[0.2,0.4,0.8,1],"duration":{"num":"4","den":"1"}}});
    assert_eq!(
        port.complete(projection(&ticket, revision, "entity", source))
            .params["entity_id"],
        SELECT_SOURCE
    );
    app.receive(ctx);
    assert!(app.project_ready() && port.empty());
}
