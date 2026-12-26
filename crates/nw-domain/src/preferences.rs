//! Typed Studio UI preferences synced across GUI, Web WASM, CLI, and MCP.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const GET_COMMAND: &str = "ui.preferences.get";
pub const SET_COMMAND: &str = "ui.preferences.set";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StudioPalette {
    Obsidian,
    #[default]
    Graphite,
    Charcoal,
    Slate,
    WarmAsh,
    Daylight,
}

impl StudioPalette {
    pub const ALL: [Self; 6] = [
        Self::Obsidian,
        Self::Graphite,
        Self::Charcoal,
        Self::Slate,
        Self::WarmAsh,
        Self::Daylight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Obsidian => "Obsidian",
            Self::Graphite => "Graphite",
            Self::Charcoal => "Charcoal",
            Self::Slate => "Slate",
            Self::WarmAsh => "Warm Ash",
            Self::Daylight => "Daylight",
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
    Emerald,
    Amber,
    Violet,
    Rose,
}

impl AccentSwatch {
    pub const ALL: [Self; 6] = [
        Self::CyanRibbon,
        Self::CobaltBlue,
        Self::Emerald,
        Self::Amber,
        Self::Violet,
        Self::Rose,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CyanRibbon => "Cyan Ribbon",
            Self::CobaltBlue => "Cobalt Blue",
            Self::Emerald => "Emerald",
            Self::Amber => "Amber",
            Self::Violet => "Violet",
            Self::Rose => "Rose",
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::CyanRibbon => [0x00, 0x99, 0xFF],
            Self::CobaltBlue => [0x2F, 0x6B, 0xDF],
            Self::Emerald => [0x10, 0xB9, 0x81],
            Self::Amber => [0xF5, 0x9E, 0x0B],
            Self::Violet => [0x8B, 0x5C, 0xF6],
            Self::Rose => [0xF4, 0x3F, 0x5E],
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
    pub font_size: f32,
    pub density: UiDensity,
    pub glimm_sweep: bool,
    pub reduced_motion: bool,
    pub confirm_unsaved_exit: bool,
    pub frame_cache_mib: u32,
    pub auto_gpu_probe: bool,
    pub default_zoom_step: f32,
}

impl Default for StudioPreferences {
    fn default() -> Self {
        Self {
            palette: StudioPalette::Graphite,
            accent: AccentSwatch::CyanRibbon,
            font_size: 13.5,
            density: UiDensity::Standard,
            glimm_sweep: true,
            reduced_motion: false,
            confirm_unsaved_exit: true,
            frame_cache_mib: 128,
            auto_gpu_probe: true,
            default_zoom_step: 1.25,
        }
    }
}

impl StudioPreferences {
    pub fn clamp(&mut self) {
        if !self.font_size.is_finite() {
            self.font_size = 13.5;
        }
        self.font_size = self.font_size.clamp(11.0, 20.0);
        self.frame_cache_mib = self.frame_cache_mib.clamp(32, 1024);
        if !self.default_zoom_step.is_finite() {
            self.default_zoom_step = 1.25;
        }
        self.default_zoom_step = self.default_zoom_step.clamp(1.05, 2.5);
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
    pub frame_cache_mib: Option<u32>,
    #[serde(default)]
    pub auto_gpu_probe: Option<bool>,
    #[serde(default)]
    pub default_zoom_step: Option<f32>,
    #[serde(default)]
    pub reset: Option<bool>,
}

impl PreferencesSetInput {
    pub fn apply_to(&self, current: &mut StudioPreferences) {
        if self.reset == Some(true) {
            *current = StudioPreferences::default();
            return;
        }
        if let Some(v) = self.palette {
            current.palette = v;
        }
        if let Some(v) = self.accent {
            current.accent = v;
        }
        if let Some(v) = self.font_size {
            current.font_size = v;
        }
        if let Some(v) = self.density {
            current.density = v;
        }
        if let Some(v) = self.glimm_sweep {
            current.glimm_sweep = v;
        }
        if let Some(v) = self.reduced_motion {
            current.reduced_motion = v;
        }
        if let Some(v) = self.confirm_unsaved_exit {
            current.confirm_unsaved_exit = v;
        }
        if let Some(v) = self.frame_cache_mib {
            current.frame_cache_mib = v;
        }
        if let Some(v) = self.auto_gpu_probe {
            current.auto_gpu_probe = v;
        }
        if let Some(v) = self.default_zoom_step {
            current.default_zoom_step = v;
        }
        current.clamp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_clamp_and_apply_partial_updates() {
        let mut prefs = StudioPreferences::default();
        assert_eq!(prefs.palette, StudioPalette::Graphite);
        assert_eq!(prefs.font_size, 13.5);
        PreferencesSetInput {
            palette: Some(StudioPalette::Daylight),
            accent: Some(AccentSwatch::Emerald),
            font_size: Some(99.0),
            frame_cache_mib: Some(4),
            ..Default::default()
        }
        .apply_to(&mut prefs);
        assert_eq!(prefs.palette, StudioPalette::Daylight);
        assert!(!prefs.palette.is_dark());
        assert_eq!(prefs.accent, AccentSwatch::Emerald);
        assert_eq!(prefs.font_size, 20.0);
        assert_eq!(prefs.frame_cache_mib, 32);
        PreferencesSetInput {
            reset: Some(true),
            ..Default::default()
        }
        .apply_to(&mut prefs);
        assert_eq!(prefs.palette, StudioPalette::Graphite);
    }
}
