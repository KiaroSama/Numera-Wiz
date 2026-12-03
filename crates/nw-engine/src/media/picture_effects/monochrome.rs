//! Lower Rec.709 linear luminance effects to FFmpeg on encoded sRGB samples.
use nw_domain::projects::effects::{
    LumaRangeSettings, MAX_TINT_AMOUNT_BASIS_POINTS, SrgbTintSettings,
};
use std::fmt::Write as _;

const SRGB_LUMINANCE: &str = "if(lte(ld(0),0.0031308),12.92*ld(0),1.055*pow(ld(0),1/2.4)-0.055)";
const RGB_CHANNELS: [&str; 3] = ["r", "g", "b"];

fn linear_luminance() -> String {
    let linear = |component| {
        let value = format!("({component}(X,Y)/255)");
        format!("if(lte({value},0.04045),{value}/12.92,pow(({value}+0.055)/1.055,2.4))")
    };
    format!(
        "0.2126*{}+0.7152*{}+0.0722*{}",
        linear("r"),
        linear("g"),
        linear("b"),
    )
}

pub(super) fn append(chain: &mut String, enable: Option<&str>) {
    let luminance = linear_luminance();
    let encoded = format!("st(0,{luminance});floor(255*{SRGB_LUMINANCE}+0.5)");
    append_channels(chain, [encoded.as_str(); 3], enable);
}

pub(super) fn append_range(chain: &mut String, settings: LumaRangeSettings, enable: Option<&str>) {
    let low = settings.low_luma;
    let high = settings.high_luma;
    let softness = settings.softness_basis_points;
    let membership = if softness == 0 {
        format!("gt(ld(1),{low}/255)*lt(ld(1),{high}/255)")
    } else {
        let width = format!("({softness}/50000+0.0001)");
        format!("min(clip((ld(1)-{low}/255)/{width},0,1),clip(({high}/255-ld(1))/{width},0,1))")
    };
    let mask = if settings.invert {
        format!("1-({membership})")
    } else {
        membership
    };
    let luminance = linear_luminance();
    // Neutral input has an exact encoded luma code, including either cutoff.
    let encoded = format!(
        "st(0,{luminance});st(1,if(eq(r(X,Y),g(X,Y))*eq(g(X,Y),b(X,Y)),r(X,Y)/255,{SRGB_LUMINANCE}));st(0,{mask});floor(255*{SRGB_LUMINANCE}+0.5)"
    );
    append_channels(chain, [encoded.as_str(); 3], enable);
}

pub(super) fn append_tint(chain: &mut String, settings: SrgbTintSettings, enable: Option<&str>) {
    let amount = settings.amount_basis_points;
    if amount == 0 {
        return;
    }
    let keep = MAX_TINT_AMOUNT_BASIS_POINTS - amount;
    let luminance = linear_luminance();
    let expressions: [String; 3] = std::array::from_fn(|index| {
        let channel = RGB_CHANNELS[index];
        let black = i16::from(settings.black_rgb[index]);
        let span = i16::from(settings.white_rgb[index]) - black;
        // Mix before rounding so the luma stage adds no extra quantization.
        format!(
            "st(0,{luminance});floor(({channel}(X,Y)*{keep}+({black}+({span})*{SRGB_LUMINANCE})*{amount}+5000)/10000)"
        )
    });
    append_channels(chain, expressions.each_ref().map(String::as_str), enable);
}

pub(super) fn append_channels(chain: &mut String, expressions: [&str; 3], enable: Option<&str>) {
    chain.push_str(",format=gbrap,geq=");
    for (channel, expression) in RGB_CHANNELS.into_iter().zip(expressions) {
        write!(chain, "{channel}='{expression}':").expect("String formatting is infallible");
    }
    chain.push_str("a='alpha(X,Y)':interpolation=nearest");
    if let Some(enable) = enable {
        write!(chain, ":enable='{enable}'").expect("String formatting is infallible");
    }
    chain.push_str(",format=bgra");
}
