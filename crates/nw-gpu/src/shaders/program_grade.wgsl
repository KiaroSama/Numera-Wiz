// Hardware-accelerated 6-section Program Monitor color grading shader (DX12 / Vulkan).

struct GradeUniform {
    basic0: vec4<f32>,      // x: exposure_gain, y: contrast, z: saturation, w: gamma_inv
    basic1: vec4<f32>,      // x: temp, y: tint, z: highlights, w: shadows
    creative: vec4<f32>,    // x: whites, y: blacks, z: faded_film, w: vibrance
    shadows_vig: vec4<f32>, // xyz: shadows rgb, w: vignette_amount
    mids_midpt: vec4<f32>,  // xyz: midtones rgb, w: vignette_midpoint
    highs_mode: vec4<f32>,  // xyz: highlights rgb, w: display_mode
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_samp: sampler;
@group(0) @binding(2) var<uniform> u: GradeUniform;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );
    var uvs = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 2.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(2.0, 0.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(positions[idx], 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let s = textureSample(src_tex, src_samp, in.uv);
    var rgb = s.rgb * u.basic0.x;
    rgb.r = rgb.r + u.basic1.x + u.creative.y;
    rgb.g = rgb.g + u.basic1.y;
    rgb.b = rgb.b - u.basic1.x + u.creative.x;

    rgb = (rgb - 0.5) * u.basic0.y + 0.5 + u.creative.z;
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let chroma = max(rgb.r, max(rgb.g, rgb.b)) - min(rgb.r, min(rgb.g, rgb.b));
    let sat = u.basic0.z + u.creative.w * (1.0 - chroma);
    rgb = vec3<f32>(luma) + (rgb - vec3<f32>(luma)) * sat;

    let w_s = clamp(1.0 - luma * 2.0, 0.0, 1.0);
    let w_h = clamp(luma * 2.0 - 1.0, 0.0, 1.0);
    let w_m = clamp(1.0 - abs(luma - 0.5) * 2.0, 0.0, 1.0);
    rgb = rgb + u.shadows_vig.xyz * w_s + u.mids_midpt.xyz * w_m + u.highs_mode.xyz * w_h;

    if (abs(u.shadows_vig.w) > 0.005) {
        let d = length(in.uv - vec2<f32>(0.5, 0.5));
        let edge = clamp((d - u.mids_midpt.w * 0.7) * 2.2, 0.0, 1.0);
        rgb = rgb * clamp(1.0 - edge * u.shadows_vig.w * 0.75, 0.0, 1.4);
    }
    rgb = pow(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(u.basic0.w));

    let mode = u32(round(u.highs_mode.w));
    if (mode == 1u) {
        return vec4<f32>(rgb.r, rgb.r, rgb.r, 1.0);
    } else if (mode == 2u) {
        return vec4<f32>(rgb.g, rgb.g, rgb.g, 1.0);
    } else if (mode == 3u) {
        return vec4<f32>(rgb.b, rgb.b, rgb.b, 1.0);
    } else if (mode == 4u) {
        return vec4<f32>(s.a, s.a, s.a, 1.0);
    }
    return vec4<f32>(rgb, 1.0);
}
