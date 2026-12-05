//! Picture effect and transition history cases on committed clips.
use super::*;

pub(super) async fn dip_to_black_keeps_both_clips_atomic() {
    use nw_domain::projects::transitions::{ADD, REMOVE};
    let fixture = Fixture::new().await;
    let left = &fixture.clips[0];
    let right = &fixture.clips[1];
    let params = json!({"outgoing_clip":left,"incoming_clip":right,"frames_per_side":2});
    fixture
        .reject_unchanged(
            fixture.request(ADD, "reject-gap", params.clone()),
            "VALIDATION_ERROR",
        )
        .await;
    fixture
        .accept(fixture.move_request(1, -12, "make-adjacent"))
        .await;
    let plain = (fixture.raw(left), fixture.raw(right));
    let add = fixture.request(ADD, "attach-dip", params);
    let placed = fixture.accept(add.clone()).await;
    assert_eq!(fixture.accept(add).await, placed);
    let id = placed["created"]["transition_id"].as_str().unwrap();
    for clip in [left, right] {
        assert_eq!(
            fixture.entity(clip).clip_effects().unwrap()[0].id.as_str(),
            id
        );
    }
    let attached = (fixture.raw(left), fixture.raw(right));
    fixture
        .reject_unchanged(
            fixture.request(
                nw_domain::projects::clip_participation::COMMAND,
                "reject-single-arm-disable",
                json!({"clip_ids":[left],"enabled":false,"link_policy":"expand"}),
            ),
            "TRANSITION_ATTACHED",
        )
        .await;
    fixture
        .reject_unchanged(
            fixture.move_request(1, 1, "reject-unpaired-move"),
            "TRANSITION_ATTACHED",
        )
        .await;
    fixture
        .reject_unchanged(
            fixture.request(
                "effects.remove",
                "reject-single-arm-removal",
                json!({"clip_id":right,"effect_id":id}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    assert_eq!((fixture.raw(left), fixture.raw(right)), attached);
    fixture
        .accept(fixture.request(
            REMOVE,
            "remove-pair-from-incoming",
            json!({"clip_id":right,"transition_id":id}),
        ))
        .await;
    assert_eq!((fixture.raw(left), fixture.raw(right)), plain);
    fixture
        .accept(fixture.request("history.undo", "restore-transition", json!({})))
        .await;
    assert_eq!((fixture.raw(left), fixture.raw(right)), attached);
}

pub(super) async fn clip_effects_preserve_history(
    conformance: &mut crate::schema_validation::Batch,
) {
    let fixture = Fixture::new().await;
    let clip = &fixture.clips[0];
    fixture.reject_unchanged(fixture.request(
        "effects.add", "reject-full-canvas-crop", json!({
            "clip_id":clip,
            "effect":{"capability_id":"nw.video.mask.crop","bypass":false,
                "margins":{"left_basis_points":4000,"top_basis_points":0,"right_basis_points":6000,"bottom_basis_points":0}},
        }),
    ), "VALIDATION_ERROR").await;
    let mut previous_clip = fixture.entity(clip);
    let keys = json!([
        {"id":Uuid::new_v4().to_string(),"source_time":{"num":"0","den":"1"},"enabled":false},
        {"id":Uuid::new_v4().to_string(),"source_time":{"num":"1","den":"2"},"enabled":true}
    ]);
    let effect = json!({
        "capability_id":"nw.video.color.invert_channels",
        "channels":"red", "mix_basis_points":10000, "bypass":false, "enable_keys":keys
    });
    let add = fixture.request(
        "effects.add",
        "add-invert",
        json!({"clip_id":clip,"effect":effect}),
    );
    let created = fixture.accept(add.clone()).await;
    let after_add = fixture.raw(clip);
    let effect_id = &created["created"]["effect_id"];
    assert_eq!(fixture.accept(add).await, created);
    let entity = fixture.entity(clip);
    assert_eq!(entity.kind_version, 2);
    let stack = entity.clip_effects().unwrap();
    assert_eq!(Some(stack[0].id.as_str()), effect_id.as_str());
    assert!(!stack[0].effect.enabled_at(nw_domain::time::Rational::ZERO));
    assert!(
        stack[0]
            .effect
            .enabled_at(nw_domain::time::Rational::new(1, 2).unwrap())
    );

    let same = fixture
        .accept(fixture.request(
            "effects.update",
            "unchanged-effect",
            json!({"clip_id":clip,"effect_id":effect_id,"effect":effect}),
        ))
        .await;
    assert_eq!(same["revision"], created["revision"]);
    assert_eq!(same["changed_ids"], json!([]));
    assert_eq!(same["no_change"], true);
    assert_eq!(same["created"]["effect_id"], *effect_id);
    assert_eq!(fixture.raw(clip), after_add);
    let descriptor = nw_domain::commands::descriptor("effects.update").unwrap();
    let result = descriptor.result_schema.unwrap();
    assert_eq!(
        result["oneOf"][0]["properties"]["changed_ids"]["minItems"],
        1
    );
    assert_eq!(
        result["oneOf"][1]["properties"]["changed_ids"]["maxItems"],
        0
    );
    assert_eq!(result["oneOf"][1]["properties"]["no_change"]["const"], true);

    let mut malformed = effect.clone();
    malformed["enable_keys"].as_array_mut().unwrap().reverse();
    fixture
        .reject_unchanged(
            fixture.request(
                "effects.update",
                "invalid-keys",
                json!({"clip_id":clip,"effect_id":effect_id,"effect":malformed}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    assert_eq!(fixture.raw(clip), after_add);
    let split = fixture
        .accept(fixture.request(
            "clips.split",
            "split-invert",
            json!({
                "clip_id":clip,"at_sequence":{"num":"1","den":"2"},"link_policy":"expand"
            }),
        ))
        .await;
    let right =
        EntityId::parse(split["created"]["clip_ids"][0].as_str().unwrap().to_owned()).unwrap();
    assert_eq!(fixture.entity(&right).clip_effects().unwrap(), stack);
    assert_eq!(fixture.entity(clip).clip_effects().unwrap(), stack);
    fixture
        .accept(fixture.request(
            "effects.remove",
            "right-unaffected",
            json!({"clip_id":right,"effect_id":effect_id}),
        ))
        .await;
    let join = json!({"left_id":clip,"right_id":right});
    fixture
        .reject_unchanged(
            fixture.request(
                "clips.join_through_edit",
                "avoid-different-stack",
                join.clone(),
            ),
            "THROUGH_EDIT_REQUIRED",
        )
        .await;
    fixture
        .accept(fixture.request("history.undo", "restore-right-stack", json!({})))
        .await;
    fixture
        .accept(fixture.request("clips.join_through_edit", "join-same-stack", join))
        .await;
    assert_eq!(fixture.entity(clip).clip_effects().unwrap(), stack);
    fixture
        .accept(fixture.request(
            "effects.remove",
            "remove-invert",
            json!({"clip_id":clip,"effect_id":effect_id}),
        ))
        .await;
    // Split and join overlay the typed clip fields in canonical key order.
    // Removing the final effect must restore the version 1 envelope and keep
    // the original timeline facts after that overlay.
    let original_payload: Clip = previous_clip.payload("clip").unwrap();
    previous_clip.update(&original_payload).unwrap();
    assert_eq!(fixture.raw(clip), previous_clip.bytes().unwrap());
    let before_undo = fixture.raw(clip);
    fixture
        .accept(fixture.request("history.undo", "restore-invert", json!({})))
        .await;
    assert_eq!(fixture.entity(clip).clip_effects().unwrap(), stack);
    fixture
        .accept(fixture.request("history.redo", "remove-invert-again", json!({})))
        .await;
    assert_eq!(fixture.raw(clip), before_undo);
    fixture
        .accept(fixture.request("history.undo", "keep-original-processor", json!({})))
        .await;
    let correction = json!({
        "capability_id":"nw.video.color.brightness_contrast", "signal_domain":"rgb8",
        "brightness_steps":75, "contrast_basis_points":15000, "bypass": false,
    });
    fixture
        .reject_unchanged(
            fixture.request(
                "effects.update",
                "preserve-invert-identity",
                json!({"clip_id":clip,"effect_id":effect_id,"effect":correction}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let mut out_of_range = correction.clone();
    out_of_range["brightness_steps"] = json!(256);
    fixture
        .reject_unchanged(
            fixture.request(
                "effects.add",
                "reject-excess-brightness",
                json!({"clip_id":clip,"effect":out_of_range}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let correction_id = fixture
        .accept(fixture.request(
            "effects.add",
            "add-color-correction",
            json!({"clip_id":clip,"effect":correction}),
        ))
        .await["created"]["effect_id"]
        .clone();
    let old_order = fixture.raw(clip);
    fixture
        .accept(fixture.request(
            "effects.update",
            "reorder-color-correction",
            json!({"clip_id":clip,"effect_id":correction_id,"effect":correction,"index":0}),
        ))
        .await;
    assert_eq!(
        Some(fixture.entity(clip).clip_effects().unwrap()[0].id.as_str()),
        correction_id.as_str()
    );
    fixture
        .accept(fixture.request("history.undo", "undo-reorder-color-correction", json!({})))
        .await;
    assert_eq!(fixture.raw(clip), old_order);
    picture_effect_contracts::exercise(&fixture, clip, conformance).await;
    translucent_effect_admission(&fixture).await;
}

async fn translucent_effect_admission(fixture: &Fixture) {
    let sequence = fixture
        .accept(fixture.request(
            "sequences.create",
            "straight-alpha-effects-sequence",
            json!({
                "name":"Straight alpha effects",
                "settings":{
                    "width":64,"height":48,"frame_rate":{"num":"4","den":"1"},
                    "sample_rate":48000,"audio_layout":"stereo",
                    "composition":"encoded_rgb8_straight_source_over_v1"
                },
                "tracks":[{"kind":"video","name":"Color"}]
            }),
        ))
        .await;
    let sequence = &sequence["created"];
    let invert = json!({
        "capability_id":"nw.video.color.invert_channels",
        "channels":"red","mix_basis_points":10000,"bypass":false
    });
    let curves = json!({
        "capability_id":"nw.video.color.curves","signal_domain":"rgb8","bypass":false,
        "settings":nw_domain::projects::effects::CurvesSettings::default()
    });
    for (key, opacity, start) in [("partial", 0.5, "0"), ("quantized-opaque", 0.999, "2")] {
        let placed = fixture
            .accept(fixture.request(
                "clips.place",
                &format!("straight-alpha-place-{key}"),
                json!({
                    "sequence_id":sequence["sequence_id"],"track_id":sequence["tracks"][0]["id"],
                    "source":{"kind":"solid_color","rgba":[0,0,0,opacity],"duration":{"num":"1","den":"1"}},
                    "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
                    "sequence_start":{"num":start,"den":"1"},"collision":"reject"
                }),
            ))
            .await;
        let clip = &placed["created"]["clip_ids"][0];
        let add_invert = fixture.request(
            "effects.add",
            &format!("straight-alpha-invert-{key}"),
            json!({"clip_id":clip,"effect":invert}),
        );
        if key == "quantized-opaque" {
            fixture.accept(add_invert).await;
            continue;
        }
        fixture
            .reject_unchanged(add_invert, "UNSUPPORTED_COMPOSITION")
            .await;
        fixture
            .accept(fixture.request(
                "effects.add",
                "straight-alpha-rgb-curves",
                json!({"clip_id":clip,"effect":curves}),
            ))
            .await;
        fixture
            .reject_unchanged(
                fixture.request(
                    "effects.add",
                    "straight-alpha-reject-second-curve",
                    json!({"clip_id":clip,"effect":curves}),
                ),
                "UNSUPPORTED_COMPOSITION",
            )
            .await;
    }
}
