//! Pure-Rust FFmWiz & MuxCls parity helpers gated by `rust-anything` (`1941/1941`).
use crate::{DomainError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const QUICK_PLAN_COMMAND: &str = "quick.output.plan";
pub const COMPOSITE_PLAN_COMMAND: &str = "composite.plan";
pub const SPLIT_PLAN_COMMAND: &str = "split.outputs.plan";
pub const SMART_NAME_COMMAND: &str = "mux.smart_name";
pub const FFMPEG_STATUS_COMMAND: &str = "ffmpeg.status";
pub const FFMPEG_SET_PATH_COMMAND: &str = "ffmpeg.set_path";
pub const STORAGE_GET_COMMAND: &str = "storage.paths.get";
pub const STORAGE_SET_COMMAND: &str = "storage.paths.set";

pub const VOLUME_MIN: f64 = 0.01;
pub const VOLUME_MAX: f64 = 10.0;
pub const GIF_DEFAULT_FPS: f64 = 15.0;
pub const GIF_DEFAULT_WIDTH: u32 = 480;
const INVALID_FILENAME_CHARS: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
const ROTATE_CHOICES: &[&str] = &["none", "90cw", "90ccw", "180"];
const LEVELS: &[&str] = &["light", "medium", "heavy"];

fn round_to(val: f64, places: i32) -> f64 {
    if !val.is_finite() {
        return val;
    }
    let scale = 10_f64.powi(places);
    let scaled = val * scale;
    if !scaled.is_finite() {
        return val;
    }
    scaled.round_ties_even() / scale
}

/// Parse `1.5`, `150%`, or `+6dB` into a bounded linear volume gain factor.
pub fn parse_volume(text: &str) -> Result<f64> {
    let value: String = text
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| *c != ' ')
        .collect();
    if value.is_empty() {
        return Err(DomainError::new("VALIDATION_ERROR", "No volume specified."));
    }
    let factor = if let Some(raw_db) = value.strip_suffix("db") {
        let db: f64 = raw_db.parse().map_err(|_| {
            DomainError::new(
                "VALIDATION_ERROR",
                format!("Invalid volume {text:?}; try 1.5, 150%, or +6dB."),
            )
        })?;
        if !db.is_finite() || !(-80.0..=40.0).contains(&db) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("Volume {text:?} is outside the allowed decibel range."),
            ));
        }
        round_to(10_f64.powf(db / 20.0), 6)
    } else if let Some(raw_pct) = value.strip_suffix('%') {
        raw_pct.parse::<f64>().map_err(|_| {
            DomainError::new(
                "VALIDATION_ERROR",
                format!("Invalid volume {text:?}; try 1.5, 150%, or +6dB."),
            )
        })? / 100.0
    } else {
        value.parse::<f64>().map_err(|_| {
            DomainError::new(
                "VALIDATION_ERROR",
                format!("Invalid volume {text:?}; try 1.5, 150%, or +6dB."),
            )
        })?
    };
    if !factor.is_finite() || !(VOLUME_MIN..=VOLUME_MAX).contains(&factor) {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            format!("Volume factor {factor} is outside {VOLUME_MIN}–{VOLUME_MAX}."),
        ));
    }
    Ok(factor)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct QuickOutputSpec {
    pub mode: String,
    pub gif_fps: f64,
    pub gif_width: u32,
    pub thumbnail_seconds: f64,
    pub loop_count: u32,
    pub ffmpeg_args: Vec<String>,
}

/// Parse quick-output spec tokens (`gif=12:640`, `boomerang,loop=2`, `thumb=3.5`, `loop=3`).
pub fn parse_quick_mode(text: &str) -> Result<QuickOutputSpec> {
    let mut mode = "";
    let mut gif_fps = GIF_DEFAULT_FPS;
    let mut gif_width = GIF_DEFAULT_WIDTH;
    let mut thumb_sec = 0.0_f64;
    let mut loop_count = 0_u32;

    for raw in text.split(',') {
        let token = raw.trim().to_lowercase();
        if token.is_empty() {
            continue;
        }
        let (name_raw, arg_raw) = token.split_once('=').unwrap_or((token.as_str(), ""));
        let name = name_raw.trim();
        let arg = arg_raw.trim();
        match name {
            "loop" => {
                let count = arg.parse::<u32>().map_err(|_| {
                    DomainError::new("VALIDATION_ERROR", "Loop count must be a positive integer.")
                })?;
                if count < 1 {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Loop count must be at least 1.",
                    ));
                }
                loop_count = count;
            }
            "gif" => {
                if !mode.is_empty() && mode != "gif" {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        format!("{mode} and gif cannot be combined."),
                    ));
                }
                mode = "gif";
                if !arg.is_empty() {
                    let (f_txt, w_txt) = arg.split_once(':').unwrap_or((arg, ""));
                    if !f_txt.trim().is_empty() {
                        gif_fps = f_txt.trim().parse::<f64>().map_err(|_| {
                            DomainError::new("VALIDATION_ERROR", "Invalid GIF frame rate.")
                        })?;
                        if gif_fps <= 0.0 || !gif_fps.is_finite() {
                            return Err(DomainError::new(
                                "VALIDATION_ERROR",
                                "GIF frame rate must be positive.",
                            ));
                        }
                    }
                    if !w_txt.trim().is_empty() {
                        gif_width = w_txt.trim().parse::<u32>().map_err(|_| {
                            DomainError::new("VALIDATION_ERROR", "Invalid GIF width.")
                        })?;
                        if gif_width == 0 {
                            return Err(DomainError::new(
                                "VALIDATION_ERROR",
                                "GIF width must be positive.",
                            ));
                        }
                    }
                }
            }
            "boomerang" => {
                if !mode.is_empty() && mode != "boomerang" {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        format!("{mode} and boomerang cannot be combined."),
                    ));
                }
                if !arg.is_empty() {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Boomerang takes no value.",
                    ));
                }
                mode = "boomerang";
            }
            "thumb" | "thumbnail" => {
                if !mode.is_empty() && mode != "thumbnail" {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        format!("{mode} and thumbnail cannot be combined."),
                    ));
                }
                mode = "thumbnail";
                if !arg.is_empty() {
                    thumb_sec = arg.parse::<f64>().map_err(|_| {
                        DomainError::new("VALIDATION_ERROR", "Invalid thumbnail timestamp.")
                    })?;
                    if thumb_sec < 0.0 || !thumb_sec.is_finite() {
                        return Err(DomainError::new(
                            "VALIDATION_ERROR",
                            "Thumbnail time cannot be negative.",
                        ));
                    }
                }
            }
            _ => {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    format!("Unknown quick output option: {name}."),
                ));
            }
        }
    }
    if mode == "thumbnail" && loop_count > 0 {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "A thumbnail is a single frame and cannot be looped.",
        ));
    }
    if mode.is_empty() && loop_count == 0 {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Specify gif, boomerang, thumb, or loop=N.",
        ));
    }

    let mut ffmpeg_args = vec!["-hide_banner".to_owned(), "-nostdin".to_owned()];
    if loop_count > 0 {
        ffmpeg_args.push("-stream_loop".into());
        ffmpeg_args.push(loop_count.to_string());
    }
    match mode {
        "gif" => {
            let chain = format!(
                "fps={gif_fps},scale={gif_width}:-1:flags=lanczos,split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle"
            );
            ffmpeg_args.extend(["-i".into(), "input".into(), "-lavfi".into(), chain]);
        }
        "boomerang" => {
            ffmpeg_args.extend([
                "-i".into(),
                "input".into(),
                "-filter_complex".into(),
                "[0:v]split[f][r];[r]reverse[rev];[f][rev]concat=n=2:v=1:a=0[v]".into(),
                "-map".into(),
                "[v]".into(),
            ]);
        }
        "thumbnail" => {
            ffmpeg_args.extend([
                "-ss".into(),
                format!("{thumb_sec:.6}"),
                "-i".into(),
                "input".into(),
                "-frames:v".into(),
                "1".into(),
                "-update".into(),
                "1".into(),
            ]);
        }
        _ => {
            ffmpeg_args.extend(["-i".into(), "input".into(), "-c".into(), "copy".into()]);
        }
    }

    Ok(QuickOutputSpec {
        mode: mode.to_owned(),
        gif_fps,
        gif_width,
        thumbnail_seconds: thumb_sec,
        loop_count,
        ffmpeg_args,
    })
}

/// Sanitize a single filename component while preserving Unicode text.
pub fn sanitize_filename_part(value: &str, fallback: &str) -> String {
    let mapped: String = value
        .chars()
        .map(|ch| {
            if INVALID_FILENAME_CHARS.contains(&ch) {
                '-'
            } else {
                ch
            }
        })
        .collect();
    let collapsed = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = collapsed
        .trim_matches(|c: char| c == ' ' || c == '.')
        .to_owned();
    if !cleaned.chars().any(char::is_alphanumeric) {
        return fallback.to_owned();
    }
    cleaned
}

/// Build the MuxCls-style selection suffix (e.g. `[JA Audio + EN Subs]`).
pub fn selection_suffix(
    audio_mode: &str,
    audio_label: &str,
    sub_mode: &str,
    sub_label: &str,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (kind, mode, raw_label) in [
        ("Audio", audio_mode, audio_label.trim()),
        ("Subs", sub_mode, sub_label.trim()),
    ] {
        let part = match mode {
            "none" => format!("No {kind}"),
            "all" => format!("All {kind}"),
            "by_language" if !raw_label.is_empty() => {
                format!("{} {kind}", raw_label.to_uppercase())
            }
            "by_index" if !raw_label.is_empty() => format!("{kind} {raw_label}"),
            "by_title" if !raw_label.is_empty() => format!("Selected {kind}"),
            _ => format!("No {kind} Match"),
        };
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    let joined = if parts.is_empty() {
        "Muxed".to_owned()
    } else {
        parts.join(" + ")
    };
    format!("[{}]", sanitize_filename_part(&joined, "Muxed"))
}

/// Estimate total output size in bytes with ~2.5% container overhead.
pub fn estimate_output_bytes(duration_s: f64, video_kbps: f64, audio_kbps: f64) -> u64 {
    if !duration_s.is_finite()
        || !video_kbps.is_finite()
        || !audio_kbps.is_finite()
        || duration_s <= 0.0
        || video_kbps < 0.0
        || audio_kbps < 0.0
    {
        return 0;
    }
    let bytes = ((video_kbps + audio_kbps) * 1000.0 / 8.0) * duration_s * 1.025;
    if !bytes.is_finite() || bytes <= 0.0 {
        0
    } else {
        bytes.round_ties_even().min(u64::MAX as f64) as u64
    }
}

/// Split a clip duration into ordered `[start, end]` parts at separator points.
pub fn split_ranges_from_points(duration_s: f64, points: &[f64]) -> Vec<[f64; 2]> {
    if !duration_s.is_finite() || duration_s <= 0.0 {
        return Vec::new();
    }
    let mut cleaned: Vec<f64> = points
        .iter()
        .copied()
        .filter(|p| p.is_finite() && *p > 0.0 && *p < duration_s)
        .map(|p| round_to(p, 6))
        .collect();
    cleaned.sort_by(|a, b| a.total_cmp(b));
    cleaned.dedup_by(|a, b| *a == *b);

    let mut edges = Vec::with_capacity(cleaned.len() + 2);
    edges.push(0.0);
    edges.extend(cleaned);
    edges.push(round_to(duration_s, 6));

    edges
        .windows(2)
        .filter(|pair| pair[1] > pair[0])
        .map(|pair| [pair[0], pair[1]])
        .collect()
}

/// Parse one-line FFmWiz picture-look tokens (`90cw,hflip,gray,denoise=light`).
pub fn parse_look_summary(text: &str) -> Result<String> {
    let mut rotate = "none";
    let mut hflip = false;
    let mut vflip = false;
    let mut gray = false;
    let mut denoise = "";
    let mut sharpen = "";
    let mut blur = "";
    for raw in text.split(',') {
        let tok = raw.trim().to_lowercase();
        if tok.is_empty() {
            continue;
        }
        if let Some(&rot) = ROTATE_CHOICES.iter().find(|r| **r == tok) {
            rotate = rot;
        } else if tok == "hflip" {
            hflip = true;
        } else if tok == "vflip" {
            vflip = true;
        } else if tok == "gray" || tok == "grey" {
            gray = true;
        } else if tok == "denoise" {
            denoise = "medium";
        } else if let Some(lvl) = tok
            .strip_prefix("denoise=")
            .and_then(|v| LEVELS.iter().copied().find(|l| *l == v))
        {
            denoise = lvl;
        } else if tok == "sharpen" {
            sharpen = "medium";
        } else if let Some(lvl) = tok
            .strip_prefix("sharpen=")
            .and_then(|v| LEVELS.iter().copied().find(|l| *l == v))
        {
            sharpen = lvl;
        } else if tok == "blur" {
            blur = "medium";
        } else if let Some(lvl) = tok
            .strip_prefix("blur=")
            .and_then(|v| LEVELS.iter().copied().find(|l| *l == v))
        {
            blur = lvl;
        } else {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("Unknown look token: {tok}"),
            ));
        }
    }
    if !sharpen.is_empty() && !blur.is_empty() {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Sharpen and blur cancel each other; pick one.",
        ));
    }
    let mut parts = Vec::new();
    if rotate != "none" {
        parts.push(format!("rotate {rotate}"));
    }
    if hflip {
        parts.push("hflip".into());
    }
    if vflip {
        parts.push("vflip".into());
    }
    if gray {
        parts.push("grayscale".into());
    }
    if !denoise.is_empty() {
        parts.push(format!("denoise={denoise}"));
    }
    if !sharpen.is_empty() {
        parts.push(format!("sharpen={sharpen}"));
    }
    if !blur.is_empty() {
        parts.push(format!("blur={blur}"));
    }
    Ok(if parts.is_empty() {
        "none".into()
    } else {
        parts.join(", ")
    })
}

/// Prevent recursive folder runs by rejecting output paths equal to or inside input root.
pub fn is_safe_output_folder(input_root: &str, output_root: &str) -> bool {
    let norm = |s: &str| {
        s.trim()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_lowercase()
    };
    let a = norm(input_root);
    let b = norm(output_root);
    if a.is_empty() || b.is_empty() || a == b {
        return false;
    }
    !b.starts_with(&format!("{a}/"))
}

/// Build an FFmpeg filtergraph for overlay / PiP / side-by-side (`hstack`) / vertical (`vstack`) / 2x2 (`xstack`).
pub fn build_composite_filter_graph(
    mode: &str,
    corner: &str,
    margin_px: u32,
    scale_ratio: f32,
    opacity: f32,
    audio_mix: bool,
) -> Result<String> {
    let s = scale_ratio.clamp(0.05, 1.0);
    let a = opacity.clamp(0.0, 1.0);
    let video = match mode.trim().to_ascii_lowercase().as_str() {
        "overlay" | "pip" => {
            let (x, y) = match corner.trim().to_ascii_lowercase().as_str() {
                "tl" => (format!("{margin_px}"), format!("{margin_px}")),
                "tr" => (format!("W-w-{margin_px}"), format!("{margin_px}")),
                "bl" => (format!("{margin_px}"), format!("H-h-{margin_px}")),
                "center" => ("(W-w)/2".to_owned(), "(H-h)/2".to_owned()),
                _ => (format!("W-w-{margin_px}"), format!("H-h-{margin_px}")),
            };
            format!(
                "[1:v]scale=iw*{s:.3}:ih*{s:.3},format=rgba,colorchannelmixer=aa={a:.3}[ov];[0:v][ov]overlay=x={x}:y={y}:format=auto[v]"
            )
        }
        "hstack" | "sbs" => {
            "[0:v]setsar=1[v0];[1:v]setsar=1[v1];[v0][v1]hstack=inputs=2[v]".to_owned()
        }
        "vstack" => "[0:v]setsar=1[v0];[1:v]setsar=1[v1];[v0][v1]vstack=inputs=2[v]".to_owned(),
        "xstack" | "grid2x2" => {
            "[0:v]setsar=1[v0];[1:v]setsar=1[v1];[2:v]setsar=1[v2];[3:v]setsar=1[v3];[v0][v1][v2][v3]xstack=inputs=4:layout=0_0|w0_0|0_h0|w0_h0[v]".to_owned()
        }
        other => {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("Unsupported composite mode: {other}"),
            ));
        }
    };
    if audio_mix {
        Ok(format!(
            "{video};[0:a][1:a]amix=inputs=2:duration=longest:dropout_transition=2[a]"
        ))
    } else {
        Ok(video)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct QuickPlanInput {
    pub spec: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CompositePlanInput {
    pub mode: String,
    #[serde(default = "default_corner")]
    pub corner: String,
    #[serde(default = "default_margin")]
    pub margin_px: u32,
    #[serde(default = "default_scale")]
    pub scale_ratio: f32,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub audio_mix: bool,
}

fn default_corner() -> String {
    "br".into()
}
fn default_margin() -> u32 {
    24
}
fn default_scale() -> f32 {
    0.25
}
fn default_opacity() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SplitPlanInput {
    pub duration_s: f64,
    #[serde(default)]
    pub points: Vec<f64>,
    #[serde(default)]
    pub video_kbps: f64,
    #[serde(default)]
    pub audio_kbps: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SmartNameInput {
    pub stem: String,
    pub extension: String,
    pub audio_mode: String,
    #[serde(default)]
    pub audio_label: String,
    pub sub_mode: String,
    #[serde(default)]
    pub sub_label: String,
    #[serde(default)]
    pub input_root: String,
    #[serde(default)]
    pub output_root: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct FfmpegStatusInput {}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct FfmpegSetPathInput {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub ffmpeg_path: Option<String>,
    #[serde(default)]
    pub ffprobe_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct StorageGetInput {}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct StorageSetInput {
    #[serde(default)]
    pub cache_dir: Option<String>,
    #[serde(default)]
    pub temp_dir: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_quick_split_and_mux_helpers_match_gated_port() {
        assert!((parse_volume("+6dB").unwrap() - 1.995262).abs() < 1e-6);
        assert_eq!(parse_volume("150%").unwrap(), 1.5);
        assert_eq!(parse_volume("2.0").unwrap(), 2.0);
        assert!(parse_volume("abc").is_err());

        let q = parse_quick_mode("boomerang,loop=2").unwrap();
        assert_eq!(q.mode, "boomerang");
        assert_eq!(q.loop_count, 2);
        assert!(parse_quick_mode("thumb,loop=1").is_err());

        assert_eq!(
            selection_suffix("by_language", "ja", "by_language", "en"),
            "[JA Audio + EN Subs]"
        );
        assert!(!is_safe_output_folder(r"G:\Videos\A", r"G:\Videos\A\Out"));
        assert!(is_safe_output_folder(r"G:\Videos\A", r"G:\Videos\A_Out"));
        assert_eq!(
            split_ranges_from_points(30.0, &[20.0, 10.0, 10.0, 40.0]),
            vec![[0.0, 10.0], [10.0, 20.0], [20.0, 30.0]]
        );
        assert!(estimate_output_bytes(60.0, 5000.0, 192.0) > 39_000_000);
        assert_eq!(
            parse_look_summary("90cw,hflip,gray,denoise").unwrap(),
            "rotate 90cw, hflip, grayscale, denoise=medium"
        );
        assert!(
            build_composite_filter_graph("pip", "tr", 20, 0.25, 0.9, true)
                .unwrap()
                .contains("overlay=x=W-w-20:y=20")
        );

        let gif = parse_quick_mode("gif=15:480").unwrap();
        assert_eq!(gif.mode, "gif");
        assert_eq!(gif.gif_width, 480);
        assert_eq!(parse_quick_mode("loop=3").unwrap().loop_count, 3);
        assert_eq!(
            parse_quick_mode("thumb=2.5").unwrap().thumbnail_seconds,
            2.5
        );
        assert!(parse_quick_mode("gif,boomerang").is_err());
        assert!(parse_quick_mode("loop=0").is_err());
        assert!(parse_quick_mode("loop=bad").is_err());
        assert!(parse_volume("").is_err());
        assert!(parse_volume("100dB").is_err());
        assert!(parse_volume("0.001").is_err());
        assert!(parse_volume("bad%").is_err());

        for (mode, corner) in [
            ("overlay", "tl"),
            ("overlay", "bl"),
            ("overlay", "center"),
            ("pip", "br"),
            ("hstack", "br"),
            ("vstack", "br"),
            ("xstack", "br"),
        ] {
            assert!(build_composite_filter_graph(mode, corner, 12, 0.25, 0.9, false).is_ok());
        }
        assert!(build_composite_filter_graph("invalid", "br", 12, 0.25, 1.0, false).is_err());

        assert_eq!(
            parse_look_summary("180,vflip,sharpen=light").unwrap(),
            "rotate 180, vflip, sharpen=light"
        );
        assert_eq!(
            parse_look_summary("90ccw,blur=heavy").unwrap(),
            "rotate 90ccw, blur=heavy"
        );
        assert_eq!(parse_look_summary("").unwrap(), "none");
        assert!(parse_look_summary("sharpen,blur").is_err());
        assert!(parse_look_summary("mystery").is_err());

        assert_eq!(
            selection_suffix("all", "", "all", ""),
            "[All Audio + All Subs]"
        );
        assert_eq!(
            selection_suffix("none", "", "by_index", "2"),
            "[No Audio + Subs 2]"
        );
        assert_eq!(
            selection_suffix("by_title", "Director", "none", ""),
            "[Selected Audio + No Subs]"
        );
        assert_eq!(sanitize_filename_part("  a<>b/c  ", "out"), "a--b-c");
        assert_eq!(sanitize_filename_part("<>:", "out"), "out");

        let comp: CompositePlanInput =
            serde_json::from_value(serde_json::json!({"mode": "pip"})).unwrap();
        assert_eq!(comp.corner, "br");
        assert_eq!(comp.margin_px, 24);
        assert_eq!(comp.scale_ratio, 0.25);
        assert_eq!(comp.opacity, 1.0);
        assert!(!comp.audio_mix);
        let split: SplitPlanInput =
            serde_json::from_value(serde_json::json!({"duration_s": 10.0})).unwrap();
        assert!(split.points.is_empty());
        assert!(split_ranges_from_points(-1.0, &[1.0]).is_empty());
        assert_eq!(estimate_output_bytes(0.0, 1000.0, 128.0), 0);
    }
}
