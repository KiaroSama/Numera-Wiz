//! Validate committed picture effects through the existing project result schema suite.
use super::Fixture;
use nw_domain::{
    commands::{ProjectRef, Request},
    projects::EntityId,
};
use serde_json::json;

pub(super) async fn exercise(
    fixture: &Fixture,
    clip: &EntityId,
    schema: &mut crate::schema_validation::Batch,
) {
    let original = fixture.raw(clip);
    let mut previous_snapshot = None;
    for (case, effect, field, invalid) in [
        (
            30,
            json!({
                "capability_id":"nw.video.color.monochrome","method":"luminance_matrix",
                "signal_domain":"srgb8","bypass":false,
                "enable_keys":[{"id":"f24ca825-bf02-4c48-9e31-7c7839f0bec3",
                    "source_time":{"num":"0","den":"1"},"enabled":true}]
            }),
            "/method",
            json!("average"),
        ),
        (
            31,
            json!({"capability_id":"nw.video.color.posterize","signal_domain":"rgb8","levels":2,"bypass":false}),
            "/levels",
            json!(1),
        ),
        (
            32,
            json!({"capability_id":"nw.video.color.gamma","signal_domain":"rgb8","exponent_tenths":28,"bypass":true}),
            "/exponent_tenths",
            json!(29),
        ),
        (
            33,
            json!({
                "capability_id":"nw.video.color.levels","signal_domain":"rgb8","bypass":false,
                "settings":{"input_black":200,"input_white":32,"output_black":255,"output_white":0,"gamma_hundredths":10}
            }),
            "/settings/gamma_hundredths",
            json!(9),
        ),
        (
            34,
            json!({
                "capability_id":"nw.video.color.two_color_tint","bypass":false,
                "settings":{"black_rgb":[0,64,255],"white_rgb":[255,192,0],"amount_basis_points":10000}
            }),
            "/settings/white_rgb",
            json!([255, 192, 0, 0]),
        ),
        (
            35,
            json!({
                "capability_id":"nw.video.color.channel_matrix","signal_domain":"rgb8","bypass":false,
                "settings":{"red":[5000,3500,1500,1250],"green":[-20000,10000,0,-500],
                    "blue":[0,0,20000,-2500],"monochrome":true}
            }),
            "/settings/blue/2",
            json!(20001),
        ),
        (
            36,
            json!({"capability_id":"nw.video.blur.box","signal_domain":"rgb8","strength":"heavy","bypass":false}),
            "/strength",
            json!("unlimited"),
        ),
    ] {
        let added = fixture
            .accept(fixture.request(
                "effects.add",
                &format!("project-contract-effect-add-{case}"),
                json!({"clip_id":clip,"effect":effect}),
            ))
            .await;
        let effect_id = &added["created"]["effect_id"];
        let mut read = Request::query(
            "projects.inspect",
            json!({"projection":"entity","entity_id":clip,"replace_snapshot":previous_snapshot}),
        );
        read.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        let response = fixture
            .service
            .dispatch(fixture.context.clone(), read)
            .await;
        schema.observe(case, "projects.inspect", &response);
        let result = response.result.unwrap();
        previous_snapshot = Some(result["snapshot_id"].as_str().unwrap().to_owned());
        let stack = result["entity"]["picture_effects"].as_array().unwrap();
        let item = stack
            .iter()
            .position(|row| row["id"] == *effect_id)
            .unwrap();
        assert_eq!(stack[item]["effect"], effect);
        schema.reject_copy(case + 10, case, |result| {
            *result["entity"]["picture_effects"][item]["effect"]
                .pointer_mut(field)
                .unwrap() = invalid;
        });
        fixture
            .accept(fixture.request(
                "effects.remove",
                &format!("project-contract-effect-remove-{case}"),
                json!({"clip_id":clip,"effect_id":effect_id}),
            ))
            .await;
        assert_eq!(fixture.raw(clip), original);
    }
}
