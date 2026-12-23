//! FFmpeg 9.1 lowering for all admitted `nw-domain` effect catalog capabilities.
//!
//! Translates canonical capability IDs and validated scalar parameters into bounded,
//! balanced-quote, newline-free FFmpeg filter chains with optional multi-vendor GPU
//! offload and explicit CPU fallback reasons.
mod audio_effects;
pub mod gpu_routing;
#[cfg(test)]
mod tests;
mod transitions;
mod video_blur_key_mask;
mod video_color;
mod video_geometry_warp;
mod video_stylize_generate;

use nw_domain::{
    DomainError, Result,
    effect_catalog::{EffectDisposition, EffectDomain, lookup, validate_params},
    gpu_accel::{GpuBackend, GpuPolicy},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Lowered representation of a single effect capability for the pinned FFmpeg profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoweredEffect {
    pub capability_id: String,
    pub disposition: EffectDisposition,
    pub domain: EffectDomain,
    pub filter_chain: String,
    pub media_kind: &'static str,
    pub gpu_backend: Option<GpuBackend>,
    pub gpu_accelerated: bool,
    pub fallback_reason: Option<String>,
    pub estimated_mem_mib: u32,
    pub notes: Vec<String>,
}

/// Lower a canonical effect capability ID and parameter map into an FFmpeg filter chain.
pub fn lower_effect(
    capability_id: &str,
    params: &BTreeMap<String, f64>,
    policy: &GpuPolicy,
    width: u32,
    height: u32,
) -> Result<LoweredEffect> {
    let desc = lookup(capability_id).ok_or_else(|| {
        DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Unknown effect capability: {capability_id}"),
        )
        .field("capability_id")
    })?;

    validate_params(params)?;

    if desc.disposition == EffectDisposition::Unsupported {
        return Err(DomainError::new(
            "CAPABILITY_UNAVAILABLE",
            format!(
                "{} is unsupported in the pinned FFmpeg profile. Alternative: {}",
                desc.label, desc.alternative_hint
            ),
        ));
    }

    if desc.disposition == EffectDisposition::Application {
        return Ok(LoweredEffect {
            capability_id: desc.capability_id.to_owned(),
            disposition: desc.disposition,
            domain: desc.domain,
            filter_chain: String::new(),
            media_kind: "application",
            gpu_backend: None,
            gpu_accelerated: false,
            fallback_reason: None,
            estimated_mem_mib: 0,
            notes: vec![format!(
                "{} is a project-level parameter record; no FFmpeg media filter is emitted.",
                desc.label
            )],
        });
    }

    let safe_w = width.clamp(16, 16_384);
    let safe_h = height.clamp(16, 16_384);
    let media_kind = media_kind_for(desc.capability_id);
    let mut notes = Vec::new();

    let base_chain = dispatch_media(
        desc.capability_id,
        desc.lowering_owner,
        params,
        safe_w,
        safe_h,
        &mut notes,
    );

    let estimated_mem_mib = estimate_mem_mib(desc.capability_id, &base_chain, safe_w, safe_h);
    let routed =
        gpu_routing::route_for_policy(&base_chain, media_kind == "audio", policy, &mut notes);

    Ok(LoweredEffect {
        capability_id: desc.capability_id.to_owned(),
        disposition: desc.disposition,
        domain: desc.domain,
        filter_chain: sanitize_chain(routed.filter_chain),
        media_kind,
        gpu_backend: routed.gpu_backend,
        gpu_accelerated: routed.gpu_accelerated,
        fallback_reason: routed.fallback_reason,
        estimated_mem_mib,
        notes,
    })
}

fn dispatch_media(
    id: &str,
    owner: &str,
    params: &BTreeMap<String, f64>,
    width: u32,
    height: u32,
    notes: &mut Vec<String>,
) -> String {
    if id.starts_with("nw.audio.")
        || id.starts_with("nw.clip.audio_")
        || id == "nw.clip.channel_gain"
    {
        return audio_effects::lower(id, owner, params, notes);
    }

    if id.starts_with("nw.transition.") || id.starts_with("nw.video.transition.") {
        return transitions::lower(id, owner, params, width, height, notes);
    }

    if id.starts_with("nw.video.color.") {
        return video_color::lower(id, params, width, height, notes);
    }

    if id.starts_with("nw.video.blur.")
        || id.starts_with("nw.video.sharpen.")
        || id.starts_with("nw.video.denoise.")
        || id.starts_with("nw.video.restore.")
        || id.starts_with("nw.video.key.")
        || id.starts_with("nw.video.mask.")
        || id.starts_with("nw.video.matte.")
        || id.starts_with("nw.video.alpha.")
        || id.starts_with("nw.video.morphology.")
        || id.starts_with("nw.video.edges")
        || id.starts_with("nw.video.filter.")
        || id.starts_with("nw.video.fill.")
        || id.starts_with("nw.video.noise.")
        || id.starts_with("nw.video.composite.")
        || id.starts_with("nw.video.inspect.")
        || id == "nw.video.pixelate"
        || id == "nw.clip.composite"
    {
        return video_blur_key_mask::lower(id, params, width, height, notes);
    }

    if id.starts_with("nw.video.geometry.")
        || id.starts_with("nw.video.warp.")
        || id.starts_with("nw.video.vr.")
        || id.starts_with("nw.video.motion.")
        || id.starts_with("nw.video.stabilize")
        || id.starts_with("nw.video.analysis.")
        || id.starts_with("nw.video.resize.")
        || id.starts_with("nw.video.layout.")
        || id.starts_with("nw.video.bounds.")
        || id.starts_with("nw.video.tile.")
        || id.starts_with("nw.video.time.")
        || id == "nw.clip.motion"
        || id == "nw.clip.time_map"
    {
        return video_geometry_warp::lower(id, params, width, height, notes);
    }

    if id.starts_with("nw.video.generate.")
        || id.starts_with("nw.video.light.")
        || id.starts_with("nw.video.shadow.")
        || id.starts_with("nw.video.relief.")
        || id.starts_with("nw.video.stylize.")
        || id.starts_with("nw.video.texture.")
        || id.starts_with("nw.video.paint.")
        || id.starts_with("nw.video.text.")
        || id.starts_with("nw.video.channels.")
        || id.starts_with("nw.video.auxiliary.")
        || id.starts_with("nw.video.stereo.")
        || id.starts_with("nw.video.visualize.")
        || id.starts_with("nw.graphic.")
    {
        return video_stylize_generate::lower(id, params, width, height, notes);
    }

    notes.push(format!(
        "Owner '{owner}' lowered via bounded identity fallback for {id}."
    ));
    "null".to_owned()
}

pub(crate) fn media_kind_for(capability_id: &str) -> &'static str {
    if capability_id.starts_with("nw.project.") {
        "application"
    } else if capability_id.starts_with("nw.audio.")
        || capability_id.starts_with("nw.clip.audio_")
        || capability_id == "nw.clip.channel_gain"
    {
        "audio"
    } else if capability_id.starts_with("nw.transition.")
        || capability_id.starts_with("nw.video.transition.")
    {
        "transition"
    } else {
        "video"
    }
}

/// Read a bounded, finite numeric parameter with safe clamping.
/// Rejects NaN/infinity by falling back to the clamped default.
pub(crate) fn param(
    params: &BTreeMap<String, f64>,
    key: &str,
    default: f64,
    min: f64,
    max: f64,
) -> f64 {
    let raw = params
        .get(key)
        .copied()
        .filter(|value| value.is_finite())
        .unwrap_or(default);
    let clamped = raw.clamp(min, max);
    if clamped == 0.0 { 0.0 } else { clamped }
}

/// Read a bounded integer parameter.
pub(crate) fn param_int(
    params: &BTreeMap<String, f64>,
    key: &str,
    default: i64,
    min: i64,
    max: i64,
) -> i64 {
    param(params, key, default as f64, min as f64, max as f64).round() as i64
}

/// Read a bounded RGB hex color string from `r`, `g`, `b` (0..=255) channels.
pub(crate) fn param_color_hex(
    params: &BTreeMap<String, f64>,
    prefix: &str,
    default_rgb: [u8; 3],
) -> String {
    let r_key = if prefix.is_empty() {
        "r".to_owned()
    } else {
        format!("{prefix}_r")
    };
    let g_key = if prefix.is_empty() {
        "g".to_owned()
    } else {
        format!("{prefix}_g")
    };
    let b_key = if prefix.is_empty() {
        "b".to_owned()
    } else {
        format!("{prefix}_b")
    };
    let r = param_int(params, &r_key, i64::from(default_rgb[0]), 0, 255) as u8;
    let g = param_int(params, &g_key, i64::from(default_rgb[1]), 0, 255) as u8;
    let b = param_int(params, &b_key, i64::from(default_rgb[2]), 0, 255) as u8;
    format!("0x{r:02X}{g:02X}{b:02X}")
}

/// Format a finite float compactly without scientific notation or shell metacharacters.
pub(crate) fn fmt_num(value: f64) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".to_owned();
    }
    let formatted = format!("{value:.4}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Strip control characters and newlines so filter strings stay strictly single-line.
fn sanitize_chain(chain: String) -> String {
    chain
        .chars()
        .filter(|ch| !matches!(ch, '\n' | '\r' | '\0'))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Estimate peak working-set memory in MiB from frame geometry and filter family.
pub(crate) fn estimate_mem_mib(capability_id: &str, chain: &str, width: u32, height: u32) -> u32 {
    if media_kind_for(capability_id) == "audio" {
        return if chain.contains("afir") || chain.contains("anlmdn") || chain.contains("afftdn") {
            32
        } else {
            8
        };
    }

    let pixels = u64::from(width).saturating_mul(u64::from(height));
    // Planar 16-bit RGBA working surface baseline (~8 bytes/pixel) rounded up to MiB.
    let frame_mib = pixels.saturating_mul(8).div_ceil(1_048_576).max(4);
    let multiplier: u64 = if chain.contains("minterpolate")
        || chain.contains("nlmeans")
        || chain.contains("vidstabtransform")
        || capability_id.contains("optical_motion")
        || capability_id.contains("time.displacement")
    {
        16
    } else if chain.contains("tmix")
        || chain.contains("hqdn3d")
        || chain.contains("deblock")
        || chain.contains("lagfun")
        || chain.contains("xfade")
        || chain.contains("v360")
        || capability_id.starts_with("nw.video.vr.")
        || capability_id.starts_with("nw.transition.")
        || capability_id.starts_with("nw.video.transition.")
    {
        8
    } else if chain.contains("gblur")
        || chain.contains("boxblur")
        || chain.contains("avgblur")
        || chain.contains("convolution")
        || chain.contains("lut3d")
        || chain.contains("bilateral")
        || chain.contains("unsharp")
    {
        5
    } else {
        3
    };
    frame_mib.saturating_mul(multiplier).clamp(8, 16_384) as u32
}
