//! Pure FFmpeg 9.1 filtergraph lowering helpers for editorial visual operations.
//!
//! All emitted filter strings are strictly single-line (no `\n`, `\r`, or `\0`),
//! use bounded finite parameters, and escape file paths and drawtext literals so
//! quotes remain balanced.

use nw_domain::gpu_accel::GpuBackend;

/// Format a finite floating-point scalar compactly, clamping non-finite values to `0`.
fn fmt_num(value: f64) -> String {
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

/// Remove control characters and newlines so filter strings stay strictly single-line.
pub fn sanitize_single_line(chain: String) -> String {
    chain
        .chars()
        .filter(|ch| !matches!(ch, '\n' | '\r' | '\0'))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Normalize a CSS/FFmpeg hex color (`#RRGGBB`, `0xRRGGBB`, or `RRGGBB`) to `0xRRGGBB`.
pub fn normalize_color_hex(input: &str) -> String {
    let trimmed = input.trim();
    let raw = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .or_else(|| trimmed.strip_prefix('#'))
        .unwrap_or(trimmed);
    let hex_only: String = raw
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(6)
        .collect();
    if hex_only.len() == 6 {
        format!("0x{}", hex_only.to_ascii_uppercase())
    } else if hex_only.len() == 3 {
        let mut expanded = String::with_capacity(6);
        for ch in hex_only.chars() {
            expanded.push(ch);
            expanded.push(ch);
        }
        format!("0x{}", expanded.to_ascii_uppercase())
    } else {
        "0xFFFFFF".to_owned()
    }
}

/// Escape a filesystem path for safe embedding inside single-quoted FFmpeg filter options.
pub fn escape_filter_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 8);
    for ch in path.chars() {
        match ch {
            '\n' | '\r' | '\0' => {}
            '\\' => out.push('/'),
            '\'' => out.push_str("'\\''"),
            ':' => out.push_str("\\:"),
            other => out.push(other),
        }
    }
    out
}

/// Escape literal text for safe embedding inside FFmpeg `drawtext=text='...'`.
pub fn escape_drawtext(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '\n' | '\r' | '\0' => out.push(' '),
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("'\\''"),
            ':' => out.push_str("\\:"),
            '%' => out.push_str("\\%"),
            other => out.push(other),
        }
    }
    out
}

/// Verify single quotes are balanced (respecting `\'` escapes).
pub fn has_balanced_quotes(expr: &str) -> bool {
    let mut in_single = false;
    let mut escaped = false;
    for ch in expr.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && !in_single {
            escaped = true;
            continue;
        }
        if ch == '\'' {
            in_single = !in_single;
        }
    }
    !in_single
}

/// Lower an optional 3D LUT plus exposure, contrast, saturation, and white-balance
/// temperature adjustment into an FFmpeg 9.1 `lut3d` + `eq` + `colortemperature` chain.
pub fn lower_lut_and_color_chain(
    lut_path: Option<&str>,
    exposure: f64,
    contrast: f64,
    saturation: f64,
    temp_kelvin: f64,
) -> String {
    let mut stages = Vec::new();
    if let Some(raw_path) = lut_path.map(str::trim).filter(|p| !p.is_empty()) {
        let safe_path = escape_filter_path(raw_path);
        stages.push(format!("lut3d=file='{safe_path}':interp=tetrahedral"));
    }
    let exp = if exposure.is_finite() {
        exposure.clamp(-4.0, 4.0)
    } else {
        0.0
    };
    let brightness = (exp * 0.125).clamp(-1.0, 1.0);
    let con = if contrast.is_finite() {
        contrast.clamp(0.0, 4.0)
    } else {
        1.0
    };
    let sat = if saturation.is_finite() {
        saturation.clamp(0.0, 3.0)
    } else {
        1.0
    };
    stages.push(format!(
        "eq=brightness={}:contrast={}:saturation={}",
        fmt_num(brightness),
        fmt_num(con),
        fmt_num(sat)
    ));
    let kelvin = if temp_kelvin.is_finite() {
        temp_kelvin.clamp(1_000.0, 40_000.0)
    } else {
        6_500.0
    };
    stages.push(format!("colortemperature=temperature={}", fmt_num(kelvin)));
    sanitize_single_line(stages.join(","))
}

/// Lower a native graphic layer into FFmpeg 9.1 `drawtext`, `drawbox`, or `drawvg`.
#[expect(
    clippy::too_many_arguments,
    reason = "Matches the explicit mandate visual_ops lowering signature"
)]
pub fn lower_graphic_layer(
    kind: &str,
    text: &str,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    font_size: u32,
    color_hex: &str,
) -> String {
    let w = width.clamp(1, 16_384);
    let h = height.clamp(1, 16_384);
    let size = font_size.clamp(6, 512);
    let color = normalize_color_hex(color_hex);
    let expr = match kind.trim().to_ascii_lowercase().as_str() {
        "text" | "vertical_text" | "title" | "caption" => {
            let safe_text = escape_drawtext(text);
            format!(
                "drawtext=text='{safe_text}':x={x}:y={y}:fontsize={size}:fontcolor={color}:box=0"
            )
        }
        "rect" | "rectangle" | "box" | "image" => {
            format!("drawbox=x={x}:y={y}:w={w}:h={h}:color={color}@1:t=fill")
        }
        "ellipse" | "circle" => {
            let cx = x.saturating_add((w / 2) as i32);
            let cy = y.saturating_add((h / 2) as i32);
            let rx = (w / 2).max(1);
            let ry = (h / 2).max(1);
            let svg = format!(
                "M {cx} {cy} m -{rx} 0 a {rx} {ry} 0 1 0 {} 0 a {rx} {ry} 0 1 0 -{} 0 z",
                rx.saturating_mul(2),
                rx.saturating_mul(2)
            );
            format!("drawvg=script='{svg}'")
        }
        "polygon" | "shape" | "vector" => {
            let x2 = x.saturating_add(w as i32);
            let y2 = y.saturating_add(h as i32);
            let mx = x.saturating_add((w / 2) as i32);
            let svg = format!("M {mx} {y} L {x2} {y2} L {x} {y2} Z");
            format!("drawvg=script='{svg}'")
        }
        _ => {
            format!("drawbox=x={x}:y={y}:w={w}:h={h}:color={color}@0.5:t=2")
        }
    };
    sanitize_single_line(expr)
}

/// Lower a mask composite chain (`gblur` feathering + optional `negate` + `maskedmerge`).
pub fn lower_mask_composite(feather: f64, invert: bool) -> String {
    let sigma = if feather.is_finite() {
        feather.clamp(0.0, 128.0)
    } else {
        0.0
    };
    let mut mask_ops = Vec::new();
    if sigma > 0.0 {
        mask_ops.push(format!("gblur=sigma={}", fmt_num(sigma)));
    } else {
        mask_ops.push("null".to_owned());
    }
    if invert {
        mask_ops.push("negate".to_owned());
    }
    let expr = format!(
        "[2:v]{}[mask];[0:v][1:v][mask]maskedmerge",
        mask_ops.join(",")
    );
    sanitize_single_line(expr)
}

/// Lower a bounded proxy transcode scale chain, preferring GPU scale filters when requested.
pub fn lower_proxy_transcode(width: u32, height: u32, prefer_gpu: bool) -> String {
    lower_proxy_transcode_for_backend(width, height, prefer_gpu, GpuBackend::Cuda)
}

/// Lower a proxy transcode scale chain targeting a specific GPU backend when enabled.
pub fn lower_proxy_transcode_for_backend(
    width: u32,
    height: u32,
    prefer_gpu: bool,
    backend: GpuBackend,
) -> String {
    let w = (width.clamp(64, 7_680) / 2) * 2;
    let h = (height.clamp(64, 4_320) / 2) * 2;
    let expr = if prefer_gpu && backend.is_hardware() {
        match backend {
            GpuBackend::Cuda => format!("format=nv12,hwupload_cuda,scale_cuda=w={w}:h={h}"),
            GpuBackend::Vulkan => format!("format=nv12,hwupload,scale_vulkan=w={w}:h={h}"),
            GpuBackend::Qsv => format!("format=nv12,hwupload,scale_qsv=w={w}:h={h}"),
            GpuBackend::Vaapi => format!("format=nv12,hwupload,scale_vaapi=w={w}:h={h}"),
            GpuBackend::Amf | GpuBackend::D3d11va => {
                format!("scale=w={w}:h={h}:flags=fast_bilinear")
            }
            GpuBackend::Auto | GpuBackend::CpuFallback => {
                format!("scale=w={w}:h={h}:flags=fast_bilinear")
            }
        }
    } else {
        format!("scale=w={w}:h={h}:flags=fast_bilinear")
    };
    sanitize_single_line(expr)
}

/// Lower a multicam contact-sheet grid using FFmpeg 9.1 `xstack`.
pub fn lower_multicam_grid(cols: u32, rows: u32, tile_w: u32, tile_h: u32) -> String {
    let c = cols.clamp(1, 8);
    let r = rows.clamp(1, 8);
    let tw = tile_w.clamp(64, 1_920);
    let th = tile_h.clamp(36, 1_080);
    let total = (c * r).min(16);

    let mut inputs = Vec::with_capacity(total as usize);
    let mut layout = Vec::with_capacity(total as usize);
    let mut prep = Vec::with_capacity(total as usize);

    for idx in 0..total {
        let col = idx % c;
        let row = idx / c;
        let x = col * tw;
        let y = row * th;
        prep.push(format!("[{idx}:v]scale={tw}:{th}[mc{idx}]"));
        inputs.push(format!("[mc{idx}]"));
        layout.push(format!("{x}_{y}"));
    }

    let expr = format!(
        "{};{}xstack=inputs={total}:layout={}:fill=black",
        prep.join(";"),
        inputs.join(""),
        layout.join("|")
    );
    sanitize_single_line(expr)
}

/// Lower an audio waveform preview image generator using FFmpeg 9.1 `showwavespic`.
pub fn lower_waveform_image(width: u32, height: u32, color_hex: &str) -> String {
    let w = width.clamp(64, 8_192);
    let h = height.clamp(32, 2_048);
    let color = normalize_color_hex(color_hex);
    sanitize_single_line(format!(
        "showwavespic=s={w}x{h}:colors={color}:split_channels=0"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lut_and_color_chain_handles_lut_and_non_finite_values() {
        let with_lut =
            lower_lut_and_color_chain(Some(r"G:\luts\film's:look.cube"), 1.0, 1.25, 0.9, 5600.0);
        assert!(with_lut.starts_with("lut3d=file='"));
        assert!(with_lut.contains("eq=brightness=0.125:contrast=1.25:saturation=0.9"));
        assert!(with_lut.contains("colortemperature=temperature=5600"));
        assert!(!with_lut.contains('\n'));
        assert!(has_balanced_quotes(&with_lut));

        let safe = lower_lut_and_color_chain(None, f64::NAN, f64::INFINITY, -2.0, f64::NAN);
        assert!(!safe.contains("lut3d"));
        assert!(safe.contains("brightness=0:contrast=1:saturation=0"));
        assert!(safe.contains("colortemperature=temperature=6500"));
    }

    #[test]
    fn graphic_layer_supports_text_persian_rect_ellipse_and_polygon() {
        let text = lower_graphic_layer("text", "سلام: 100%\nLine'2", 24, 48, 400, 80, 36, "#00aaff");
        assert!(text.starts_with("drawtext=text='"));
        assert!(text.contains("سلام"));
        assert!(text.contains("\\:"));
        assert!(text.contains("\\%"));
        assert!(text.contains("fontcolor=0x00AAFF"));
        assert!(!text.contains('\n'));
        assert!(has_balanced_quotes(&text));

        let rect = lower_graphic_layer("rect", "", 0, 0, 320, 180, 12, "#fff");
        assert_eq!(rect, "drawbox=x=0:y=0:w=320:h=180:color=0xFFFFFF@1:t=fill");

        let ellipse = lower_graphic_layer("ellipse", "", 10, 20, 100, 60, 12, "ff0000");
        assert!(ellipse.starts_with("drawvg=script='"));
        assert!(has_balanced_quotes(&ellipse));

        let poly = lower_graphic_layer("polygon", "", 0, 0, 100, 100, 12, "0x112233");
        assert!(poly.starts_with("drawvg=script='M 50 0 L 100 100 L 0 100 Z'"));
        assert!(has_balanced_quotes(&poly));
    }

    #[test]
    fn mask_composite_covers_feather_and_invert_modes() {
        assert_eq!(
            lower_mask_composite(6.5, true),
            "[2:v]gblur=sigma=6.5,negate[mask];[0:v][1:v][mask]maskedmerge"
        );
        assert_eq!(
            lower_mask_composite(0.0, false),
            "[2:v]null[mask];[0:v][1:v][mask]maskedmerge"
        );
        assert!(lower_mask_composite(f64::NAN, true).contains("null,negate"));
    }

    #[test]
    fn proxy_transcode_prefers_gpu_with_cpu_fallback() {
        assert_eq!(
            lower_proxy_transcode(1281, 721, true),
            "format=nv12,hwupload_cuda,scale_cuda=w=1280:h=720"
        );
        assert_eq!(
            lower_proxy_transcode_for_backend(1280, 720, true, GpuBackend::Vulkan),
            "format=nv12,hwupload,scale_vulkan=w=1280:h=720"
        );
        assert_eq!(
            lower_proxy_transcode(1280, 720, false),
            "scale=w=1280:h=720:flags=fast_bilinear"
        );
    }

    #[test]
    fn multicam_grid_and_waveform_emit_single_line_filters() {
        let grid = lower_multicam_grid(2, 2, 320, 180);
        assert!(grid.contains("xstack=inputs=4:layout=0_0|320_0|0_180|320_180:fill=black"));
        assert!(!grid.contains('\n'));
        assert!(grid.contains("[0:v]scale=320:180[mc0]"));
        assert!(grid.contains("[3:v]scale=320:180[mc3]"));

        let wave = lower_waveform_image(1024, 256, "#22cc88");
        assert_eq!(
            wave,
            "showwavespic=s=1024x256:colors=0x22CC88:split_channels=0"
        );
    }
}
