//! Strict read-side schema for the versioned clip picture-effect codec.
use super::{Map, Value, array, boolean, enumeration, extend, object, reference};
use crate::projects::{
    effects::{
        ArithmeticOperation, ArithmeticOverflow, CHANNEL_ARITHMETIC_CAPABILITY, CURVES_CAPABILITY,
        LUMA_RANGE_CAPABILITY, MAX_BRIGHTNESS_STEPS, MAX_CHANNEL_MIX_BASIS_POINTS,
        MAX_CONTRAST_BASIS_POINTS, MAX_CROP_BASIS_POINTS, MAX_CURVE_POINTS, MAX_EFFECTS,
        MAX_ENABLE_KEYS, MAX_GAMMA_EXPONENT_TENTHS, MAX_LEVELS_GAMMA_HUNDREDTHS,
        MAX_LUMA_SOFTNESS_BASIS_POINTS, MAX_MINIMAX_RADIUS_PIXELS, MAX_POSITION_BASIS_POINTS,
        MAX_TINT_AMOUNT_BASIS_POINTS, MIN_CURVE_POINTS, MIN_GAMMA_EXPONENT_TENTHS,
        MIN_LEVELS_GAMMA_HUNDREDTHS, MIN_POSTERIZE_LEVELS, MINIMAX_CAPABILITY, MinimaxDirection,
        MinimaxOperation,
    },
    transitions,
};
use serde_json::json;

pub(super) fn definitions(defs: &mut Map<String, Value>) {
    let enable_keys = array(
        object([
            ("id", reference("Id")),
            ("source_time", reference("Rational")),
            ("enabled", boolean()),
        ]),
        MAX_ENABLE_KEYS,
    );
    let variant = |id, fields| {
        let mut schema = extend(
            object([
                ("capability_id", json!({"const":id})),
                ("bypass", boolean()),
            ]),
            fields,
        );
        schema["properties"]["enable_keys"] = enable_keys.clone();
        schema
    };
    let byte = json!({"type":"integer","minimum":0,"maximum":u8::MAX});
    let rgb = json!({"type":"array","minItems":3,"maxItems":3,"items":byte.clone()});
    let curve = json!({
        "type":"array","minItems":MIN_CURVE_POINTS,"maxItems":MAX_CURVE_POINTS,
        "items":object([("input_code",byte.clone()),("output_code",byte.clone())]),
    });
    let mut curves = object([
        ("interpolation", json!({"const":"pchip"})),
        ("master", curve.clone()),
        ("red", curve.clone()),
        ("green", curve.clone()),
        ("blue", curve.clone()),
    ]);
    curves["properties"]["alpha"] = curve;
    let mix_row = json!({"type":"array","minItems":4,"maxItems":4,
        "items":{"type":"integer","minimum":-MAX_CHANNEL_MIX_BASIS_POINTS,"maximum":MAX_CHANNEL_MIX_BASIS_POINTS}});
    defs.insert("ClipPictureEffect".into(), json!({"oneOf":[
        variant("nw.video.color.invert_channels", vec![
            ("channels", enumeration(&["rgb","red","green","blue"])),
            ("mix_basis_points", json!({"type":"integer","minimum":0,"maximum":10000})),
        ]),
        variant("nw.video.color.brightness_contrast", vec![
            ("signal_domain",json!({"const":"rgb8"})),
            ("brightness_steps",json!({"type":"integer","minimum":-MAX_BRIGHTNESS_STEPS,"maximum":MAX_BRIGHTNESS_STEPS})),
            ("contrast_basis_points",json!({"type":"integer","minimum":0,"maximum":MAX_CONTRAST_BASIS_POINTS})),
        ]),
        variant("nw.video.color.monochrome", vec![
            ("method", json!({"const":"luminance_matrix"})),
            ("signal_domain", json!({"const":"srgb8"})),
        ]),
        variant(LUMA_RANGE_CAPABILITY, vec![
            ("signal_domain", json!({"const":"srgb8"})),
            ("settings", object([
                ("low_luma",byte.clone()),
                ("high_luma",byte.clone()),
                ("softness_basis_points",json!({"type":"integer","minimum":0,"maximum":MAX_LUMA_SOFTNESS_BASIS_POINTS})),
                ("invert",boolean()),
            ])),
        ]),
        variant("nw.video.color.posterize", vec![
            ("signal_domain", json!({"const":"rgb8"})),
            ("levels", json!({"type":"integer","minimum":MIN_POSTERIZE_LEVELS,"maximum":u8::MAX})),
        ]),
        variant("nw.video.color.gamma", vec![
            ("signal_domain", json!({"const":"rgb8"})),
            ("exponent_tenths", json!({"type":"integer","minimum":MIN_GAMMA_EXPONENT_TENTHS,"maximum":MAX_GAMMA_EXPONENT_TENTHS})),
        ]),
        variant("nw.video.color.levels", vec![
            ("signal_domain", json!({"const":"rgb8"})),
            ("settings", object([
                ("input_black",byte.clone()),
                ("input_white",byte.clone()),
                ("output_black",byte.clone()),
                ("output_white",byte),
                ("gamma_hundredths",json!({"type":"integer","minimum":MIN_LEVELS_GAMMA_HUNDREDTHS,"maximum":MAX_LEVELS_GAMMA_HUNDREDTHS})),
            ])),
        ]),
        variant(CURVES_CAPABILITY, vec![
            ("signal_domain",json!({"const":"rgb8"})),
            ("settings", curves),
        ]),
        variant("nw.video.color.two_color_tint", vec![
            ("settings", object([
                ("black_rgb",rgb.clone()),
                ("white_rgb",rgb.clone()),
                ("amount_basis_points",json!({"type":"integer","minimum":0,"maximum":MAX_TINT_AMOUNT_BASIS_POINTS})),
            ])),
        ]),
        variant("nw.video.color.channel_matrix", vec![
            ("signal_domain",json!({"const":"rgb8"})),
            ("settings", object([
                ("red",mix_row.clone()),
                ("green",mix_row.clone()),
                ("blue",mix_row),
                ("monochrome",boolean()),
            ])),
        ]),
        variant(CHANNEL_ARITHMETIC_CAPABILITY, vec![
            ("signal_domain",json!({"const":"rgb8"})),
            ("operation",json!({"type":"string","enum":ArithmeticOperation::ALL})),
            ("operands_rgb",rgb),
            ("overflow",json!({"const":ArithmeticOverflow::Clip})),
        ]),
        variant(MINIMAX_CAPABILITY, vec![
            ("signal_domain", json!({"const":"rgb8"})),
            ("settings", object([
                ("operation", json!({"type":"string","enum":MinimaxOperation::ALL})),
                ("direction", json!({"type":"string","enum":MinimaxDirection::ALL})),
                ("channels", enumeration(&["rgb","red","green","blue"])),
                ("radius_pixels", json!({"type":"integer","minimum":0,"maximum":MAX_MINIMAX_RADIUS_PIXELS})),
            ])),
        ]),
        variant("nw.video.blur.box", vec![
            ("signal_domain",json!({"const":"rgb8"})),
            ("strength",enumeration(&["light","medium","heavy"])),
        ]),
        variant("nw.video.geometry.flip_horizontal", vec![]),
        variant("nw.video.geometry.flip_vertical", vec![]),
        variant("nw.video.geometry.transform", vec![("placement", object([
            ("rotation", enumeration(&["none","clockwise_90","counterclockwise_90","half_turn"])),
            ("horizontal_basis_points", json!({"type":"integer","minimum":-MAX_POSITION_BASIS_POINTS,"maximum":MAX_POSITION_BASIS_POINTS})),
            ("vertical_basis_points", json!({"type":"integer","minimum":-MAX_POSITION_BASIS_POINTS,"maximum":MAX_POSITION_BASIS_POINTS})),
        ]))]),
        variant("nw.video.mask.crop", vec![("margins", object(
            ["left_basis_points", "top_basis_points", "right_basis_points", "bottom_basis_points"]
                .map(|edge| (edge, json!({"type":"integer","minimum":0,"maximum":MAX_CROP_BASIS_POINTS})))
        ))]),
        object([
            ("capability_id", json!({"const":transitions::CAPABILITY})),
            ("arm", object([
                ("side", enumeration(&["outgoing", "incoming"])),
                ("peer_clip", reference("Id")),
                ("source_anchor", reference("Rational")),
                ("source_frame_step", reference("Rational")),
                ("frames_per_side", json!({"type":"integer","minimum":1,"maximum":120})),
            ])),
        ]),
    ]}));
    let mut effected_clip = extend(
        defs["ClipEntity"].clone(),
        [(
            "picture_effects",
            json!({"type":"array","minItems":1,"maxItems":MAX_EFFECTS,"items":object([
                ("id", reference("Id")),
                ("effect", reference("ClipPictureEffect")),
            ])}),
        )],
    );
    effected_clip["properties"]["kind_version"] = json!({"const":2});
    defs.insert("EffectedClipEntity".into(), effected_clip);
}
