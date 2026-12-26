//! Numera Wiz Studio design tokens and accessible UI primitives.
//!
//! Provides 14 studio palettes (including custom `#RRGGBB` hex builder), 11 accent
//! swatches, brightness tuning, and SIL-OFL `Inter` + `JetBrains Mono` typography
//! with `Vazirmatn` fallback for Persian/Arabic/RTL rendering.

use super::theme_palettes::{CustomPaletteQuad, derive_palette, mix};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Margin, Role, Sense, Stroke, TextStyle, Vec2, WidgetInfo,
};
use nw_domain::preferences::{
    AccentSwatch, StudioPalette, StudioPreferences, UiDensity, parse_hex_rgb, relative_luminance,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeKind {
    #[default]
    Dark,
    Medium,
    Light,
}

impl ThemeKind {
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Dark, Self::Medium, Self::Light];

    pub fn is_dark(self) -> bool {
        !matches!(self, Self::Light)
    }

    pub fn egui_theme(self) -> egui::Theme {
        match self {
            Self::Light => egui::Theme::Light,
            Self::Dark | Self::Medium => egui::Theme::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub kind: ThemeKind,
    pub palette: StudioPalette,
    pub accent_swatch: AccentSwatch,
    pub font_size: f32,
    pub density: UiDensity,
    pub app_bg: Color32,
    pub header_bg: Color32,
    pub panel_bg: Color32,
    pub card_bg: Color32,
    pub elevated_bg: Color32,
    pub field_bg: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub control_edge: Color32,
    pub focus: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub row_alt: Color32,
    pub row_selected: Color32,
    pub success: Color32,
    pub success_bg: Color32,
    pub warning: Color32,
    pub warning_bg: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub info: Color32,
    pub info_bg: Color32,
    pub radius_sm: u8,
    pub radius_md: u8,
    pub panel_radius: u8,
    pub gap: f32,
    pub header_h: f32,
    pub menu_h: f32,
    pub status_h: f32,
}

impl Tokens {
    pub fn for_kind(kind: ThemeKind) -> Self {
        let palette = match kind {
            ThemeKind::Dark => StudioPalette::Obsidian,
            ThemeKind::Medium => StudioPalette::Graphite,
            ThemeKind::Light => StudioPalette::Daylight,
        };
        Self::for_palette(palette, AccentSwatch::CyanRibbon, 14.0, UiDensity::Standard)
    }

    pub fn for_prefs(prefs: &StudioPreferences) -> Self {
        let mut t = Self::for_palette_with_custom(
            prefs.palette,
            prefs.accent,
            prefs.font_size,
            prefs.density,
            prefs.brightness,
            if prefs.accent == AccentSwatch::Custom {
                parse_hex_rgb(&prefs.custom_accent_hex)
            } else {
                None
            },
            if prefs.palette == StudioPalette::Custom {
                Some((
                    parse_hex_rgb(&prefs.custom_bg_hex).unwrap_or([0x1A, 0x1B, 0x1E]),
                    parse_hex_rgb(&prefs.custom_panel_hex).unwrap_or([0x23, 0x25, 0x29]),
                    parse_hex_rgb(&prefs.custom_text_hex).unwrap_or([0xEC, 0xEF, 0xF4]),
                    parse_hex_rgb(&prefs.custom_border_hex).unwrap_or([0x3A, 0x3D, 0x45]),
                ))
            } else {
                None
            },
        );
        t.accent_swatch = prefs.accent;
        t
    }

    pub fn for_palette(
        palette: StudioPalette,
        accent_swatch: AccentSwatch,
        font_size: f32,
        density: UiDensity,
    ) -> Self {
        Self::for_palette_with_custom(palette, accent_swatch, font_size, density, 0.0, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn for_palette_with_custom(
        palette: StudioPalette,
        accent_swatch: AccentSwatch,
        font_size: f32,
        density: UiDensity,
        brightness: f32,
        custom_accent: Option<[u8; 3]>,
        custom_palette: Option<CustomPaletteQuad>,
    ) -> Self {
        let fs = font_size.clamp(11.0, 22.0);
        let d = density.scale();
        let kind = match palette {
            StudioPalette::Obsidian | StudioPalette::Midnight | StudioPalette::HighContrast => {
                ThemeKind::Dark
            }
            StudioPalette::WarmAsh | StudioPalette::Daylight => ThemeKind::Light,
            StudioPalette::Custom => {
                let bg = custom_palette.map(|p| p.0).unwrap_or([0x1A, 0x1B, 0x1E]);
                if relative_luminance(bg) >= 0.42 {
                    ThemeKind::Light
                } else {
                    ThemeKind::Medium
                }
            }
            _ => ThemeKind::Medium,
        };
        let is_dark = kind.is_dark();
        let [ar, ag, ab] = custom_accent.unwrap_or_else(|| accent_swatch.rgb());
        let accent = Color32::from_rgb(ar, ag, ab);
        let accent_hover = if is_dark {
            mix(accent, Color32::WHITE, 0.24)
        } else {
            mix(accent, Color32::BLACK, 0.16)
        };
        let focus = if is_dark {
            mix(accent, Color32::WHITE, 0.26)
        } else {
            accent
        };
        let on_accent = if relative_luminance([ar, ag, ab]) > 0.55 {
            Color32::from_rgb(0x11, 0x13, 0x18)
        } else {
            Color32::WHITE
        };
        let base_header = (42.0 * d).max(fs + 26.0).round();
        let base_menu = (30.0 * d).max(fs + 16.0).round();
        let base_status = (30.0 * d).max(fs + 16.0).round();

        let c = derive_palette(palette, kind, accent, brightness, custom_palette);
        let border_strong = mix(c.border, c.text, 0.25);
        let accent_soft = mix(c.panel_bg, accent, if is_dark { 0.24 } else { 0.16 });
        let (success, warning, danger) = if is_dark {
            (
                Color32::from_rgb(0x74, 0xD9, 0x6E),
                Color32::from_rgb(0xF2, 0xBC, 0x57),
                Color32::from_rgb(0xF2, 0x64, 0x6A),
            )
        } else {
            (
                Color32::from_rgb(0x1E, 0x73, 0x2E),
                Color32::from_rgb(0x8F, 0x58, 0x00),
                Color32::from_rgb(0xB0, 0x26, 0x30),
            )
        };
        Self {
            kind,
            palette,
            accent_swatch,
            font_size: fs,
            density,
            app_bg: c.app_bg,
            header_bg: c.header_bg,
            panel_bg: c.panel_bg,
            card_bg: c.card_bg,
            elevated_bg: c.elevated_bg,
            field_bg: c.field_bg,
            border: c.border,
            border_subtle: c.border_subtle,
            border_strong,
            control_edge: c.control_edge,
            focus,
            accent,
            accent_hover,
            accent_soft,
            on_accent,
            text: c.text,
            text_dim: c.text_dim,
            text_faint: c.text_faint,
            row_alt: c.row_alt,
            row_selected: c.row_selected,
            success,
            success_bg: success.gamma_multiply(0.18),
            warning,
            warning_bg: warning.gamma_multiply(0.18),
            danger,
            danger_bg: danger.gamma_multiply(0.18),
            info: focus,
            info_bg: accent_soft,
            radius_sm: 4,
            radius_md: 6,
            panel_radius: 0,
            gap: 2.0,
            header_h: base_header,
            menu_h: base_menu,
            status_h: base_status,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Inter-Regular".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Inter-Medium".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Inter-Medium.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Inter-SemiBold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Inter-Bold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Inter-Bold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "JetBrainsMono-Regular".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Vazirmatn-Regular".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Vazirmatn-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Vazirmatn-Medium".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Vazirmatn-Medium.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Vazirmatn-SemiBold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Vazirmatn-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Vazirmatn-Bold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Vazirmatn-Bold.ttf"
        ))),
    );

    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "Inter-Regular".to_owned());
    prop.insert(1, "Vazirmatn-Regular".to_owned());

    let medium = fonts
        .families
        .entry(FontFamily::Name("Medium".into()))
        .or_default();
    medium.push("Inter-Medium".to_owned());
    medium.push("Vazirmatn-Medium".to_owned());

    let semibold = fonts
        .families
        .entry(FontFamily::Name("SemiBold".into()))
        .or_default();
    semibold.push("Inter-SemiBold".to_owned());
    semibold.push("Vazirmatn-SemiBold".to_owned());

    let bold = fonts
        .families
        .entry(FontFamily::Name("Bold".into()))
        .or_default();
    bold.push("Inter-Bold".to_owned());
    bold.push("Vazirmatn-Bold".to_owned());

    let mono = fonts.families.entry(FontFamily::Monospace).or_default();
    mono.insert(0, "JetBrainsMono-Regular".to_owned());
    mono.insert(1, "Vazirmatn-Regular".to_owned());

    ctx.set_fonts(fonts);
}

#[cfg(test)]
pub fn apply_theme(ctx: &egui::Context, kind: ThemeKind) -> Tokens {
    let t = Tokens::for_kind(kind);
    apply_tokens(ctx, t)
}

pub fn apply_preferences(ctx: &egui::Context, prefs: &StudioPreferences) -> Tokens {
    let t = Tokens::for_prefs(prefs);
    apply_tokens(ctx, t)
}

fn apply_tokens(ctx: &egui::Context, t: Tokens) -> Tokens {
    let kind = t.kind;
    let mut visuals = match kind {
        ThemeKind::Light => egui::Visuals::light(),
        ThemeKind::Dark | ThemeKind::Medium => egui::Visuals::dark(),
    };
    visuals.panel_fill = t.panel_bg;
    visuals.window_fill = t.card_bg;
    visuals.extreme_bg_color = t.field_bg;
    visuals.faint_bg_color = t.row_alt;
    visuals.window_stroke = Stroke::new(1.0, t.border);
    visuals.window_corner_radius = CornerRadius::same(t.radius_md);
    visuals.menu_corner_radius = CornerRadius::same(t.radius_sm);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if kind == ThemeKind::Light { 45 } else { 145 }),
    };
    visuals.selection.bg_fill = t.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0, t.focus);
    visuals.hyperlink_color = t.focus;
    visuals.override_text_color = Some(t.text);

    visuals.widgets.noninteractive.bg_fill = t.panel_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text_dim);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(t.radius_sm);

    visuals.widgets.inactive.bg_fill = t.elevated_bg;
    visuals.widgets.inactive.weak_bg_fill = t.elevated_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, t.control_edge);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(t.radius_sm);

    visuals.widgets.hovered.bg_fill = t.row_selected;
    visuals.widgets.hovered.weak_bg_fill = t.row_selected;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, t.focus);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, t.text);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(t.radius_sm);

    visuals.widgets.active.bg_fill = t.accent;
    visuals.widgets.active.weak_bg_fill = t.accent;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2, t.focus);
    visuals.widgets.active.fg_stroke = Stroke::new(1.4, t.on_accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(t.radius_sm);

    ctx.set_theme(kind.egui_theme());
    ctx.set_visuals_of(kind.egui_theme(), visuals);

    let fs = t.font_size;
    let d = t.density.scale();
    ctx.style_mut_of(kind.egui_theme(), |style| {
        style.spacing.item_spacing = Vec2::new((8.0 * d).round(), (6.0 * d).round());
        style.spacing.button_padding = Vec2::new((12.0 * d).round(), (6.0 * d).round());
        style.spacing.interact_size = Vec2::new(36.0, (28.0 * d).max(fs + 14.0));
        style.spacing.window_margin = Margin::same(14);
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.scroll.bar_inner_margin = 3.0;
        style.interaction.selectable_labels = false;
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(fs + 2.5, FontFamily::Name("SemiBold".into())),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(fs, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new((fs - 0.5).max(10.5), FontFamily::Name("Medium".into())),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new((fs - 0.5).max(10.5), FontFamily::Monospace),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new((fs - 1.5).max(10.0), FontFamily::Proportional),
        );
    });
    t
}

pub fn panel_frame(t: Tokens, focused: bool) -> Frame {
    Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, if focused { t.focus } else { t.border }))
        .corner_radius(CornerRadius::same(t.panel_radius))
        .inner_margin(Margin::same(8))
}

pub fn dock_panel_frame(t: Tokens, focused: bool) -> Frame {
    Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, if focused { t.focus } else { t.border }))
        .corner_radius(CornerRadius::same(t.panel_radius))
        .inner_margin(Margin::same(0))
}

pub fn card_frame(t: Tokens) -> Frame {
    Frame::NONE
        .fill(t.card_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(t.radius_md))
        .inner_margin(Margin::symmetric(12, 10))
}

pub fn toolbar_frame(t: Tokens) -> Frame {
    Frame::NONE
        .fill(t.header_bg)
        .stroke(Stroke::new(1.0, t.border))
        .inner_margin(Margin::symmetric(10, 4))
}

pub fn menu_bar_frame(t: Tokens) -> Frame {
    Frame::NONE
        .fill(t.header_bg)
        .stroke(Stroke::new(1.0, t.border_subtle))
        .inner_margin(Margin::symmetric(8, 2))
}

pub fn status_bar_frame(t: Tokens) -> Frame {
    Frame::NONE
        .fill(t.header_bg)
        .stroke(Stroke::new(1.0, t.border))
        .inner_margin(Margin::symmetric(10, 2))
}

pub fn status_pill(ui: &mut egui::Ui, t: Tokens, label: &str, tone: Tone) -> egui::Response {
    let (fg, bg) = match tone {
        Tone::Neutral => (t.text_dim, t.elevated_bg),
        Tone::Info => (t.info, t.info_bg),
        Tone::Success => (t.success, t.success_bg),
        Tone::Warning => (t.warning, t.warning_bg),
        Tone::Danger => (t.danger, t.danger_bg),
    };
    let resp = Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(label).size(10.5).color(fg).strong())
                    .wrap_mode(egui::TextWrapMode::Truncate),
            )
        })
        .response;
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
    resp
}

/// Bounded tabular-monospace numeric readout that never overflows its slot.
pub fn numeric_chip(
    ui: &mut egui::Ui,
    t: Tokens,
    value: &str,
    max_width: f32,
    tooltip: &str,
) -> egui::Response {
    let avail = ui.available_width().max(36.0);
    let clamped = max_width.min(avail).max(36.0);
    let resp = ui
        .scope(|ui| {
            ui.set_max_width(clamped);
            Frame::NONE
                .fill(t.field_bg)
                .stroke(Stroke::new(1.0, t.border_subtle))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.set_max_width((clamped - 12.0).max(20.0));
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(value)
                                .family(FontFamily::Monospace)
                                .size(11.0)
                                .color(t.text),
                        )
                        .wrap_mode(egui::TextWrapMode::Truncate),
                    )
                })
                .response
        })
        .response;
    resp.on_hover_text(if tooltip.is_empty() { value } else { tooltip })
}

pub fn section_header(ui: &mut egui::Ui, t: Tokens, title: &str, subtitle: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(title)
                .size(14.5)
                .family(FontFamily::Name("SemiBold".into()))
                .color(t.text),
        )
        .wrap_mode(egui::TextWrapMode::Truncate),
    );
    if !subtitle.is_empty() {
        ui.add(
            egui::Label::new(egui::RichText::new(subtitle).size(11.5).color(t.text_dim))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
    }
    ui.add_space(4.0);
}

pub fn primary_button(ui: &mut egui::Ui, t: Tokens, enabled: bool, label: &str) -> egui::Response {
    let fill = if enabled { t.accent } else { t.elevated_bg };
    let text_color = if enabled { t.on_accent } else { t.text_faint };
    let btn = egui::Button::new(egui::RichText::new(label).color(text_color).strong())
        .fill(fill)
        .stroke(Stroke::new(
            1.0,
            if enabled { t.focus } else { t.border_subtle },
        ))
        .corner_radius(CornerRadius::same(t.radius_sm))
        .min_size(Vec2::new(72.0, 24.0));
    let resp = ui.add_enabled(enabled, btn);
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    resp
}

pub fn nav_pill(ui: &mut egui::Ui, t: Tokens, active: bool, enabled: bool, label: &str) -> bool {
    let fill = if active {
        t.accent_soft
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if active {
        Stroke::new(1.0, t.focus)
    } else {
        Stroke::new(1.0, Color32::TRANSPARENT)
    };
    let fg = if active {
        t.focus
    } else if enabled {
        t.text_dim
    } else {
        t.text_faint
    };
    let font_id = FontId::new(
        (t.font_size - 0.5).max(11.5),
        if active {
            FontFamily::Name("SemiBold".into())
        } else {
            FontFamily::Name("Medium".into())
        },
    );
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id.clone(), fg);
    let w = (galley.size().x + 20.0).max(48.0);
    let h = (t.header_h - 10.0).max(24.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let bg = if enabled && resp.hovered() && !active {
        t.elevated_bg
    } else {
        fill
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(t.radius_sm),
        bg,
        stroke,
        egui::StrokeKind::Inside,
    );
    if active {
        let bar = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + 6.0, rect.max.y - 2.0),
            egui::pos2(rect.max.x - 6.0, rect.max.y),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(1), t.accent);
    }
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, format!("Mode: {label}")));
    enabled && resp.clicked()
}

pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_duration_us(us: i64) -> String {
    let total_ms = us.max(0) / 1000;
    let ms = total_ms % 1000;
    let s = (total_ms / 1000) % 60;
    let m = (total_ms / 60_000) % 60;
    let h = total_ms / 3_600_000;
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_and_timecodes_with_fixed_units() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.00 MiB");
        assert_eq!(format_duration_us(0), "00:00:00.000");
        assert_eq!(format_duration_us(3_723_456_000), "01:02:03.456");
        assert_eq!(format_duration_us(-500), "00:00:00.000");
    }

    #[test]
    fn all_themes_and_palettes_provide_distinct_chrome_and_cards() {
        let dark = Tokens::for_kind(ThemeKind::Dark);
        let medium = Tokens::for_kind(ThemeKind::Medium);
        let light = Tokens::for_kind(ThemeKind::Light);
        assert_ne!(dark.panel_bg, medium.panel_bg);
        assert_ne!(dark.panel_bg, light.panel_bg);
        assert_ne!(medium.panel_bg, light.panel_bg);
        assert_ne!(dark.panel_bg, dark.card_bg);
        assert_ne!(light.panel_bg, light.card_bg);
        let mut seen = std::collections::HashSet::new();
        for p in StudioPalette::ALL {
            if p == StudioPalette::Custom {
                continue;
            }
            let t = Tokens::for_palette(p, AccentSwatch::CyanRibbon, 14.0, UiDensity::Standard);
            assert!(seen.insert(t.panel_bg), "duplicate panel_bg for {p:?}");
            assert!(t.status_h >= 28.0);
        }
    }
}
