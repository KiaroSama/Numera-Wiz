//! Typed Studio UI preferences synced across GUI, Web WASM, CLI, and MCP.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const GET_COMMAND: &str = "ui.preferences.get";
pub const SET_COMMAND: &str = "ui.preferences.set";

pub fn parse_hex_rgb(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

pub fn format_hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

pub fn relative_luminance(rgb: [u8; 3]) -> f32 {
    let lin = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
}

pub fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StudioPalette {
    Obsidian,
    Midnight,
    #[default]
    Graphite,
    Charcoal,
    Slate,
    Nord,
    TokyoNight,
    Catppuccin,
    Dracula,
    RosePine,
    WarmAsh,
    HighContrast,
    Daylight,
    Custom,
}

impl StudioPalette {
    pub const ALL: [Self; 14] = [
        Self::Obsidian,
        Self::Midnight,
        Self::Graphite,
        Self::Charcoal,
        Self::Slate,
        Self::Nord,
        Self::TokyoNight,
        Self::Catppuccin,
        Self::Dracula,
        Self::RosePine,
        Self::WarmAsh,
        Self::HighContrast,
        Self::Daylight,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Obsidian => "Obsidian",
            Self::Midnight => "Midnight",
            Self::Graphite => "Graphite",
            Self::Charcoal => "Charcoal",
            Self::Slate => "Slate",
            Self::Nord => "Nord",
            Self::TokyoNight => "Tokyo Night",
            Self::Catppuccin => "Catppuccin",
            Self::Dracula => "Dracula",
            Self::RosePine => "Rosé Pine",
            Self::WarmAsh => "Warm Ash",
            Self::HighContrast => "High Contrast",
            Self::Daylight => "Daylight",
            Self::Custom => "Custom",
        }
    }

    pub fn is_dark(self) -> bool {
        !matches!(self, Self::WarmAsh | Self::Daylight)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AccentSwatch {
    #[default]
    CyanRibbon,
    CobaltBlue,
    NumeraCrimson,
    Emerald,
    Amber,
    Violet,
    Rose,
    Coral,
    Gold,
    Teal,
    Custom,
}

impl AccentSwatch {
    pub const ALL: [Self; 11] = [
        Self::CyanRibbon,
        Self::CobaltBlue,
        Self::NumeraCrimson,
        Self::Emerald,
        Self::Amber,
        Self::Violet,
        Self::Rose,
        Self::Coral,
        Self::Gold,
        Self::Teal,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CyanRibbon => "Cyan Ribbon",
            Self::CobaltBlue => "Cobalt Blue",
            Self::NumeraCrimson => "Crimson",
            Self::Emerald => "Emerald",
            Self::Amber => "Amber",
            Self::Violet => "Violet",
            Self::Rose => "Rose",
            Self::Coral => "Coral",
            Self::Gold => "Gold",
            Self::Teal => "Teal",
            Self::Custom => "Custom",
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::CyanRibbon => [0x00, 0x99, 0xFF],
            Self::CobaltBlue => [0x2F, 0x6B, 0xDF],
            Self::NumeraCrimson => [0xE1, 0x1D, 0x48],
            Self::Emerald => [0x10, 0xB9, 0x81],
            Self::Amber => [0xF5, 0x9E, 0x0B],
            Self::Violet => [0x8B, 0x5C, 0xF6],
            Self::Rose => [0xF4, 0x3F, 0x5E],
            Self::Coral => [0xFB, 0x71, 0x85],
            Self::Gold => [0xEA, 0xB3, 0x08],
            Self::Teal => [0x14, 0xB8, 0xA6],
            Self::Custom => [0x38, 0xBD, 0xF8],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    Compact,
    #[default]
    Standard,
    Comfortable,
}

impl UiDensity {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Comfortable];

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Comfortable => "Comfortable",
        }
    }

    pub fn scale(self) -> f32 {
        match self {
            Self::Compact => 0.90,
            Self::Standard => 1.0,
            Self::Comfortable => 1.15,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(default)]
pub struct StudioPreferences {
    pub palette: StudioPalette,
    pub accent: AccentSwatch,
    pub brightness: f32,
    pub custom_accent_hex: String,
    pub custom_bg_hex: String,
    pub custom_panel_hex: String,
    pub custom_text_hex: String,
    pub custom_border_hex: String,
    pub font_size: f32,
    pub density: UiDensity,
    pub glimm_sweep: bool,
    pub reduced_motion: bool,
    pub confirm_unsaved_exit: bool,
    pub show_rulers: bool,
    pub snap_to_guides: bool,
    pub frame_cache_mib: u32,
    pub auto_gpu_probe: bool,
    pub default_zoom_step: f32,
    pub top_row_ratio: f32,
    pub top_col_ratio: f32,
    pub bottom_col_ratio: f32,
    pub ffmpeg_path: String,
    pub ffprobe_path: String,
    pub cache_dir: String,
    pub temp_dir: String,
}

impl Default for StudioPreferences {
    fn default() -> Self {
        Self {
            palette: StudioPalette::Graphite,
            accent: AccentSwatch::CyanRibbon,
            brightness: 0.0,
            custom_accent_hex: "#38BDF8".into(),
            custom_bg_hex: "#1A1B1E".into(),
            custom_panel_hex: "#232529".into(),
            custom_text_hex: "#ECEFF4".into(),
            custom_border_hex: "#3A3D45".into(),
            font_size: 14.0,
            density: UiDensity::Standard,
            glimm_sweep: true,
            reduced_motion: false,
            confirm_unsaved_exit: true,
            show_rulers: false,
            snap_to_guides: true,
            frame_cache_mib: 128,
            auto_gpu_probe: true,
            default_zoom_step: 1.25,
            top_row_ratio: 0.56,
            top_col_ratio: 0.46,
            bottom_col_ratio: 0.34,
            ffmpeg_path: String::new(),
            ffprobe_path: String::new(),
            cache_dir: String::new(),
            temp_dir: String::new(),
        }
    }
}

impl StudioPreferences {
    pub fn resolved_accent_rgb(&self) -> [u8; 3] {
        if self.accent == AccentSwatch::Custom {
            parse_hex_rgb(&self.custom_accent_hex).unwrap_or(AccentSwatch::CyanRibbon.rgb())
        } else {
            self.accent.rgb()
        }
    }

    pub fn effective_is_dark(&self) -> bool {
        if self.palette == StudioPalette::Custom {
            let bg = parse_hex_rgb(&self.custom_bg_hex).unwrap_or([0x1A, 0x1B, 0x1E]);
            relative_luminance(bg) < 0.42
        } else {
            self.palette.is_dark()
        }
    }

    pub fn clamp(&mut self) {
        if !self.font_size.is_finite() {
            self.font_size = 14.0;
        }
        self.font_size = self.font_size.clamp(11.0, 22.0);
        if !self.brightness.is_finite() {
            self.brightness = 0.0;
        }
        self.brightness = self.brightness.clamp(-0.20, 0.20);
        self.frame_cache_mib = self.frame_cache_mib.clamp(32, 2048);
        if !self.default_zoom_step.is_finite() {
            self.default_zoom_step = 1.25;
        }
        self.default_zoom_step = self.default_zoom_step.clamp(1.05, 2.5);
        for ratio in [
            &mut self.top_row_ratio,
            &mut self.top_col_ratio,
            &mut self.bottom_col_ratio,
        ] {
            if !ratio.is_finite() {
                *ratio = 0.5;
            }
            *ratio = ratio.clamp(0.18, 0.82);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PreferencesGetInput {}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PreferencesSetInput {
    #[serde(default)]
    pub palette: Option<StudioPalette>,
    #[serde(default)]
    pub accent: Option<AccentSwatch>,
    #[serde(default)]
    pub brightness: Option<f32>,
    #[serde(default)]
    pub custom_accent_hex: Option<String>,
    #[serde(default)]
    pub custom_bg_hex: Option<String>,
    #[serde(default)]
    pub custom_panel_hex: Option<String>,
    #[serde(default)]
    pub custom_text_hex: Option<String>,
    #[serde(default)]
    pub custom_border_hex: Option<String>,
    #[serde(default)]
    pub font_size: Option<f32>,
    #[serde(default)]
    pub density: Option<UiDensity>,
    #[serde(default)]
    pub glimm_sweep: Option<bool>,
    #[serde(default)]
    pub reduced_motion: Option<bool>,
    #[serde(default)]
    pub confirm_unsaved_exit: Option<bool>,
    #[serde(default)]
    pub show_rulers: Option<bool>,
    #[serde(default)]
    pub snap_to_guides: Option<bool>,
    #[serde(default)]
    pub frame_cache_mib: Option<u32>,
    #[serde(default)]
    pub auto_gpu_probe: Option<bool>,
    #[serde(default)]
    pub default_zoom_step: Option<f32>,
    #[serde(default)]
    pub top_row_ratio: Option<f32>,
    #[serde(default)]
    pub top_col_ratio: Option<f32>,
    #[serde(default)]
    pub bottom_col_ratio: Option<f32>,
    #[serde(default)]
    pub ffmpeg_path: Option<String>,
    #[serde(default)]
    pub ffprobe_path: Option<String>,
    #[serde(default)]
    pub cache_dir: Option<String>,
    #[serde(default)]
    pub temp_dir: Option<String>,
    #[serde(default)]
    pub reset: Option<bool>,
}

impl PreferencesSetInput {
    pub fn apply_to(&self, current: &mut StudioPreferences) {
        if self.reset == Some(true) {
            *current = StudioPreferences::default();
            return;
        }
        macro_rules! set_opt {
            ($field:ident) => {
                if let Some(v) = self.$field.clone() {
                    current.$field = v;
                }
            };
        }
        set_opt!(palette);
        set_opt!(accent);
        set_opt!(brightness);
        set_opt!(custom_accent_hex);
        set_opt!(custom_bg_hex);
        set_opt!(custom_panel_hex);
        set_opt!(custom_text_hex);
        set_opt!(custom_border_hex);
        set_opt!(font_size);
        set_opt!(density);
        set_opt!(glimm_sweep);
        set_opt!(reduced_motion);
        set_opt!(confirm_unsaved_exit);
        set_opt!(show_rulers);
        set_opt!(snap_to_guides);
        set_opt!(frame_cache_mib);
        set_opt!(auto_gpu_probe);
        set_opt!(default_zoom_step);
        set_opt!(top_row_ratio);
        set_opt!(top_col_ratio);
        set_opt!(bottom_col_ratio);
        set_opt!(ffmpeg_path);
        set_opt!(ffprobe_path);
        set_opt!(cache_dir);
        set_opt!(temp_dir);
        current.clamp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_default_14px_and_custom_hex_builder() {
        let mut prefs = StudioPreferences::default();
        assert_eq!(prefs.font_size, 14.0);
        assert_eq!(StudioPalette::ALL.len(), 14);
        assert_eq!(AccentSwatch::ALL.len(), 11);
        assert!(prefs.snap_to_guides);
        assert_eq!(parse_hex_rgb("#FF5500"), Some([255, 85, 0]));
        assert_eq!(parse_hex_rgb("invalid"), None);
        assert!(contrast_ratio([255, 255, 255], [0, 0, 0]) > 20.0);

        PreferencesSetInput {
            palette: Some(StudioPalette::Custom),
            custom_bg_hex: Some("#F5F6F8".into()),
            accent: Some(AccentSwatch::Custom),
            custom_accent_hex: Some("#112233".into()),
            brightness: Some(0.9),
            top_row_ratio: Some(0.05),
            ..Default::default()
        }
        .apply_to(&mut prefs);
        assert!(!prefs.effective_is_dark());
        assert_eq!(prefs.resolved_accent_rgb(), [0x11, 0x22, 0x33]);
        assert_eq!(prefs.brightness, 0.20);
        assert_eq!(prefs.top_row_ratio, 0.18);
    }
}
