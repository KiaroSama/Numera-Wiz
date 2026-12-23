//! Numera Wiz Studio design tokens and accessible UI primitives.
//!
//! Inspired by FilmCraft's precision dark workspace ergonomics and tuned to the
//! Numera Wiz Cobalt Cyan brand palette. Every numeric readout uses tabular
//! monospace rendering, explicit width bounds, and clipping so numbers never
//! overflow across panels or DPI scales.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    Role, Sense, Stroke, TextStyle, Vec2, WidgetInfo,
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
    pub const ALL: [Self; 3] = [Self::Dark, Self::Medium, Self::Light];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Medium => "Medium",
            Self::Light => "Light",
        }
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
    pub app_bg: Color32,
    pub header_bg: Color32,
    pub panel_bg: Color32,
    pub card_bg: Color32,
    pub elevated_bg: Color32,
    pub field_bg: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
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
    pub gap: f32,
    pub header_h: f32,
}

impl Tokens {
    pub fn for_kind(kind: ThemeKind) -> Self {
        match kind {
            ThemeKind::Dark => Self {
                kind,
                app_bg: Color32::from_rgb(0x0B, 0x0E, 0x14),
                header_bg: Color32::from_rgb(0x11, 0x16, 0x1F),
                panel_bg: Color32::from_rgb(0x14, 0x19, 0x22),
                card_bg: Color32::from_rgb(0x19, 0x20, 0x2C),
                elevated_bg: Color32::from_rgb(0x21, 0x2A, 0x38),
                field_bg: Color32::from_rgb(0x0D, 0x11, 0x18),
                border: Color32::from_rgb(0x2C, 0x36, 0x47),
                border_subtle: Color32::from_rgb(0x20, 0x28, 0x36),
                focus: Color32::from_rgb(0x38, 0xBD, 0xF8),
                accent: Color32::from_rgb(0x02, 0x84, 0xC7),
                accent_hover: Color32::from_rgb(0x0E, 0xA5, 0xE9),
                accent_soft: Color32::from_rgba_unmultiplied(0x0E, 0xA5, 0xE9, 0x28),
                on_accent: Color32::WHITE,
                text: Color32::from_rgb(0xEC, 0xF1, 0xF7),
                text_dim: Color32::from_rgb(0xB4, 0xBF, 0xCF),
                text_faint: Color32::from_rgb(0x88, 0x96, 0xAA),
                row_alt: Color32::from_rgb(0x17, 0x1D, 0x27),
                row_selected: Color32::from_rgb(0x1B, 0x32, 0x4D),
                success: Color32::from_rgb(0x4A, 0xDE, 0x80),
                success_bg: Color32::from_rgba_unmultiplied(0x16, 0xA3, 0x4A, 0x2E),
                warning: Color32::from_rgb(0xFB, 0xBF, 0x24),
                warning_bg: Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x06, 0x2E),
                danger: Color32::from_rgb(0xF8, 0x71, 0x71),
                danger_bg: Color32::from_rgba_unmultiplied(0xDC, 0x26, 0x26, 0x30),
                info: Color32::from_rgb(0x38, 0xBD, 0xF8),
                info_bg: Color32::from_rgba_unmultiplied(0x02, 0x84, 0xC7, 0x2E),
                radius_sm: 6,
                radius_md: 8,
                gap: 6.0,
                header_h: 44.0,
            },
            ThemeKind::Medium => Self {
                kind,
                app_bg: Color32::from_rgb(0x1C, 0x20, 0x26),
                header_bg: Color32::from_rgb(0x23, 0x28, 0x30),
                panel_bg: Color32::from_rgb(0x27, 0x2C, 0x35),
                card_bg: Color32::from_rgb(0x2E, 0x34, 0x40),
                elevated_bg: Color32::from_rgb(0x38, 0x40, 0x4E),
                field_bg: Color32::from_rgb(0x1E, 0x23, 0x2B),
                border: Color32::from_rgb(0x46, 0x50, 0x61),
                border_subtle: Color32::from_rgb(0x36, 0x3E, 0x4C),
                focus: Color32::from_rgb(0x5B, 0xC8, 0xFA),
                accent: Color32::from_rgb(0x02, 0x84, 0xC7),
                accent_hover: Color32::from_rgb(0x0E, 0xA5, 0xE9),
                accent_soft: Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 0x2C),
                on_accent: Color32::WHITE,
                text: Color32::from_rgb(0xF1, 0xF5, 0xF9),
                text_dim: Color32::from_rgb(0xCB, 0xD5, 0xE1),
                text_faint: Color32::from_rgb(0x9E, 0xAC, 0xBE),
                row_alt: Color32::from_rgb(0x2B, 0x31, 0x3B),
                row_selected: Color32::from_rgb(0x20, 0x42, 0x64),
                success: Color32::from_rgb(0x4A, 0xDE, 0x80),
                success_bg: Color32::from_rgba_unmultiplied(0x16, 0xA3, 0x4A, 0x32),
                warning: Color32::from_rgb(0xFB, 0xBF, 0x24),
                warning_bg: Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x06, 0x32),
                danger: Color32::from_rgb(0xFC, 0xA5, 0xA5),
                danger_bg: Color32::from_rgba_unmultiplied(0xDC, 0x26, 0x26, 0x34),
                info: Color32::from_rgb(0x7D, 0xD3, 0xFC),
                info_bg: Color32::from_rgba_unmultiplied(0x02, 0x84, 0xC7, 0x32),
                radius_sm: 6,
                radius_md: 8,
                gap: 6.0,
                header_h: 44.0,
            },
            ThemeKind::Light => Self {
                kind,
                app_bg: Color32::from_rgb(0xE8, 0xED, 0xF3),
                header_bg: Color32::from_rgb(0xF8, 0xFA, 0xFC),
                panel_bg: Color32::from_rgb(0xF8, 0xFA, 0xFC),
                card_bg: Color32::WHITE,
                elevated_bg: Color32::from_rgb(0xEC, 0xF1, 0xF7),
                field_bg: Color32::from_rgb(0xF1, 0xF5, 0xF9),
                border: Color32::from_rgb(0xCB, 0xD5, 0xE1),
                border_subtle: Color32::from_rgb(0xE2, 0xE8, 0xF0),
                focus: Color32::from_rgb(0x02, 0x84, 0xC7),
                accent: Color32::from_rgb(0x03, 0x69, 0xA1),
                accent_hover: Color32::from_rgb(0x02, 0x84, 0xC7),
                accent_soft: Color32::from_rgba_unmultiplied(0x02, 0x84, 0xC7, 0x1E),
                on_accent: Color32::WHITE,
                text: Color32::from_rgb(0x0F, 0x17, 0x2A),
                text_dim: Color32::from_rgb(0x33, 0x41, 0x55),
                text_faint: Color32::from_rgb(0x47, 0x55, 0x69),
                row_alt: Color32::from_rgb(0xF1, 0xF5, 0xF9),
                row_selected: Color32::from_rgb(0xE0, 0xF2, 0xFE),
                success: Color32::from_rgb(0x16, 0x65, 0x34),
                success_bg: Color32::from_rgba_unmultiplied(0x16, 0xA3, 0x4A, 0x20),
                warning: Color32::from_rgb(0x92, 0x40, 0x0E),
                warning_bg: Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x06, 0x20),
                danger: Color32::from_rgb(0x99, 0x1B, 0x1B),
                danger_bg: Color32::from_rgba_unmultiplied(0xDC, 0x26, 0x26, 0x1E),
                info: Color32::from_rgb(0x07, 0x59, 0x85),
                info_bg: Color32::from_rgba_unmultiplied(0x02, 0x84, 0xC7, 0x1E),
                radius_sm: 6,
                radius_md: 8,
                gap: 6.0,
                header_h: 44.0,
            },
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
        "Vazirmatn-Bold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Vazirmatn-Bold.ttf"
        ))),
    );
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "Vazirmatn-Regular".to_owned());
    fonts
        .families
        .entry(FontFamily::Name("Medium".into()))
        .or_default()
        .push("Vazirmatn-Medium".to_owned());
    fonts
        .families
        .entry(FontFamily::Name("Bold".into()))
        .or_default()
        .push("Vazirmatn-Bold".to_owned());
    // Keep built-in monospace font primary for crisp tabular digits and timecodes;
    // append Vazirmatn as fallback so Persian/Unicode titles render cleanly inside readouts.
    let mono = fonts.families.entry(FontFamily::Monospace).or_default();
    mono.push("Vazirmatn-Regular".to_owned());
    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context, kind: ThemeKind) -> Tokens {
    let t = Tokens::for_kind(kind);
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
    visuals.selection.bg_fill = t.accent_soft;
    visuals.selection.stroke = Stroke::new(1.2, t.focus);
    visuals.hyperlink_color = t.focus;
    visuals.override_text_color = Some(t.text);

    visuals.widgets.noninteractive.bg_fill = t.panel_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text_dim);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(t.radius_sm);

    visuals.widgets.inactive.bg_fill = t.elevated_bg;
    visuals.widgets.inactive.weak_bg_fill = t.elevated_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, t.border);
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

    ctx.style_mut_of(kind.egui_theme(), |style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
        style.spacing.interact_size = Vec2::new(40.0, 26.0);
        style.spacing.window_margin = Margin::same(12);
        style.spacing.scroll.bar_width = 7.0;
        style.spacing.scroll.bar_inner_margin = 2.0;
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(15.5, FontFamily::Name("Bold".into())),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(12.5, FontFamily::Name("Medium".into())),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(12.0, FontFamily::Monospace),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        );
    });
    t
}

pub fn panel_frame(t: Tokens, focused: bool) -> Frame {
    Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(
            1.0,
            if focused { t.focus } else { t.border_subtle },
        ))
        .corner_radius(CornerRadius::same(t.radius_md))
        .inner_margin(Margin::same(10))
}

pub fn card_frame(t: Tokens) -> Frame {
    Frame::NONE
        .fill(t.card_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(t.radius_md))
        .inner_margin(Margin::symmetric(14, 12))
}

pub fn toolbar_frame(t: Tokens) -> Frame {
    Frame::NONE
        .fill(t.header_bg)
        .stroke(Stroke::new(1.0, t.border_subtle))
        .inner_margin(Margin::symmetric(12, 6))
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
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(label).size(11.0).color(fg).strong())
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
    let clamped = max_width.max(36.0);
    let resp = ui
        .scope(|ui| {
            ui.set_max_width(clamped);
            Frame::NONE
                .fill(t.field_bg)
                .stroke(Stroke::new(1.0, t.border_subtle))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.set_max_width((clamped - 12.0).max(20.0));
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(value)
                                .family(FontFamily::Monospace)
                                .size(11.5)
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
                .size(16.0)
                .family(FontFamily::Name("Bold".into()))
                .color(t.text),
        )
        .wrap_mode(egui::TextWrapMode::Truncate),
    );
    if !subtitle.is_empty() {
        ui.add(
            egui::Label::new(egui::RichText::new(subtitle).size(12.5).color(t.text_dim))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
    }
    ui.add_space(6.0);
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
        .min_size(Vec2::new(84.0, 28.0));
    let resp = ui.add_enabled(enabled, btn);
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
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new((label.chars().count() as f32 * 7.6 + 22.0).max(58.0), 28.0),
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
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::new(
            12.5,
            if active {
                FontFamily::Name("Bold".into())
            } else {
                FontFamily::Name("Medium".into())
            },
        ),
        fg,
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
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
    fn all_themes_provide_distinct_chrome() {
        let dark = Tokens::for_kind(ThemeKind::Dark);
        let medium = Tokens::for_kind(ThemeKind::Medium);
        let light = Tokens::for_kind(ThemeKind::Light);
        assert_ne!(dark.panel_bg, medium.panel_bg);
        assert_ne!(dark.panel_bg, light.panel_bg);
        assert_ne!(medium.panel_bg, light.panel_bg);
    }
}
