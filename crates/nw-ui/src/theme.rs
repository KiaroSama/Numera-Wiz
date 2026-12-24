//! Numera Wiz Studio design tokens and accessible UI primitives.
//!
//! Matched to FilmCraft's exact `craft-libs` (`studio.json` / `pro.json`) palette,
//! compact sizing (`sizes.json`), and SIL-OFL `Inter` + `JetBrains Mono` typography
//! with `Vazirmatn` fallback for Persian/Arabic/RTL rendering.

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
    pub app_bg: Color32,
    pub header_bg: Color32,
    pub panel_bg: Color32,
    pub card_bg: Color32,
    pub elevated_bg: Color32,
    pub field_bg: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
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
        match kind {
            // Exact FilmCraft Darkest (`craft.studio` -> `apps.filmcraft.dark`).
            ThemeKind::Dark => Self {
                kind,
                app_bg: Color32::BLACK,
                header_bg: Color32::from_rgb(0x1D, 0x1D, 0x1D),
                panel_bg: Color32::from_rgb(0x1D, 0x1D, 0x1D),
                card_bg: Color32::from_rgb(0x23, 0x23, 0x26),
                elevated_bg: Color32::from_rgb(0x2C, 0x2C, 0x2C),
                field_bg: Color32::from_rgb(0x0E, 0x0E, 0x0E),
                border: Color32::from_rgb(0x30, 0x30, 0x30),
                border_subtle: Color32::from_rgb(0x26, 0x26, 0x2A),
                control_edge: Color32::from_rgb(0x50, 0x50, 0x50),
                focus: Color32::from_rgb(0x57, 0x94, 0xEC),
                accent: Color32::from_rgb(0x2F, 0x6B, 0xDF),
                accent_hover: Color32::from_rgb(0x40, 0x96, 0xF3),
                accent_soft: Color32::from_rgb(0x20, 0x2B, 0x40),
                on_accent: Color32::WHITE,
                text: Color32::from_rgb(0xD1, 0xD1, 0xD1),
                text_dim: Color32::from_rgb(0xD0, 0xD1, 0xD0),
                text_faint: Color32::from_rgb(0xBB, 0xBB, 0xBB),
                row_alt: Color32::from_rgb(0x21, 0x21, 0x21),
                row_selected: Color32::from_rgb(0x33, 0x33, 0x33),
                success: Color32::from_rgb(0x85, 0xDC, 0x6A),
                success_bg: Color32::from_rgba_unmultiplied(0x85, 0xDC, 0x6A, 0x28),
                warning: Color32::from_rgb(0xF0, 0xBE, 0x5A),
                warning_bg: Color32::from_rgba_unmultiplied(0xF0, 0xBE, 0x5A, 0x28),
                danger: Color32::from_rgb(0xF0, 0x60, 0x60),
                danger_bg: Color32::from_rgba_unmultiplied(0xF0, 0x60, 0x60, 0x28),
                info: Color32::from_rgb(0x57, 0x94, 0xEC),
                info_bg: Color32::from_rgb(0x20, 0x2B, 0x40),
                radius_sm: 3,
                radius_md: 4,
                panel_radius: 0,
                gap: 2.0,
                header_h: 38.0,
                menu_h: 24.0,
                status_h: 24.0,
            },
            // Exact FilmCraft Dark/Medium (`craft.pro` -> `apps.filmcraft.dark`).
            ThemeKind::Medium => Self {
                kind,
                app_bg: Color32::from_rgb(0x14, 0x14, 0x14),
                header_bg: Color32::from_rgb(0x32, 0x32, 0x32),
                panel_bg: Color32::from_rgb(0x32, 0x32, 0x32),
                card_bg: Color32::from_rgb(0x3A, 0x3A, 0x3D),
                elevated_bg: Color32::from_rgb(0x40, 0x40, 0x40),
                field_bg: Color32::from_rgb(0x22, 0x22, 0x22),
                border: Color32::from_rgb(0x30, 0x30, 0x30),
                border_subtle: Color32::from_rgb(0x28, 0x28, 0x2A),
                control_edge: Color32::from_rgb(0x50, 0x50, 0x50),
                focus: Color32::from_rgb(0x57, 0x94, 0xEC),
                accent: Color32::from_rgb(0x2F, 0x6B, 0xDF),
                accent_hover: Color32::from_rgb(0x40, 0x96, 0xF3),
                accent_soft: Color32::from_rgb(0x31, 0x3C, 0x51),
                on_accent: Color32::WHITE,
                text: Color32::from_rgb(0xD1, 0xD1, 0xD1),
                text_dim: Color32::from_rgb(0xD0, 0xD1, 0xD0),
                text_faint: Color32::from_rgb(0xBB, 0xBB, 0xBB),
                row_alt: Color32::from_rgb(0x2C, 0x2C, 0x2C),
                row_selected: Color32::from_rgb(0x4B, 0x4B, 0x4B),
                success: Color32::from_rgb(0x85, 0xDC, 0x6A),
                success_bg: Color32::from_rgba_unmultiplied(0x85, 0xDC, 0x6A, 0x2C),
                warning: Color32::from_rgb(0xE8, 0xB0, 0x46),
                warning_bg: Color32::from_rgba_unmultiplied(0xE8, 0xB0, 0x46, 0x2C),
                danger: Color32::from_rgb(0xEC, 0x5B, 0x62),
                danger_bg: Color32::from_rgba_unmultiplied(0xEC, 0x5B, 0x62, 0x2C),
                info: Color32::from_rgb(0x57, 0x94, 0xEC),
                info_bg: Color32::from_rgb(0x31, 0x3C, 0x51),
                radius_sm: 3,
                radius_md: 4,
                panel_radius: 0,
                gap: 2.0,
                header_h: 38.0,
                menu_h: 24.0,
                status_h: 24.0,
            },
            // Exact FilmCraft Light (`craft.pro` -> `apps.filmcraft.light`).
            ThemeKind::Light => Self {
                kind,
                app_bg: Color32::from_rgb(0xB4, 0xB4, 0xB4),
                header_bg: Color32::from_rgb(0xD6, 0xD6, 0xD6),
                panel_bg: Color32::from_rgb(0xE8, 0xE8, 0xE8),
                card_bg: Color32::from_rgb(0xF5, 0xF5, 0xF7),
                elevated_bg: Color32::from_rgb(0xD2, 0xD2, 0xD2),
                field_bg: Color32::from_rgb(0xFA, 0xFA, 0xFA),
                border: Color32::from_rgb(0xAA, 0xAA, 0xAA),
                border_subtle: Color32::from_rgb(0xC8, 0xC8, 0xC8),
                control_edge: Color32::from_rgb(0x96, 0x96, 0x96),
                focus: Color32::from_rgb(0x2F, 0x6B, 0xDF),
                accent: Color32::from_rgb(0x2F, 0x6B, 0xDF),
                accent_hover: Color32::from_rgb(0x1E, 0x57, 0xC5),
                accent_soft: Color32::from_rgb(0xC7, 0xD2, 0xE6),
                on_accent: Color32::WHITE,
                text: Color32::from_rgb(0x22, 0x22, 0x22),
                text_dim: Color32::from_rgb(0x37, 0x37, 0x37),
                text_faint: Color32::from_rgb(0x46, 0x46, 0x46),
                row_alt: Color32::from_rgb(0xDE, 0xDE, 0xE0),
                row_selected: Color32::from_rgb(0xAA, 0xC8, 0xF0),
                success: Color32::from_rgb(0x2B, 0x6B, 0x1E),
                success_bg: Color32::from_rgba_unmultiplied(0x2B, 0x6B, 0x1E, 0x22),
                warning: Color32::from_rgb(0x7A, 0x52, 0x00),
                warning_bg: Color32::from_rgba_unmultiplied(0x7A, 0x52, 0x00, 0x22),
                danger: Color32::from_rgb(0xA2, 0x2C, 0x37),
                danger_bg: Color32::from_rgba_unmultiplied(0xA2, 0x2C, 0x37, 0x22),
                info: Color32::from_rgb(0x1D, 0x4E, 0xB8),
                info_bg: Color32::from_rgb(0xC7, 0xD2, 0xE6),
                radius_sm: 3,
                radius_md: 4,
                panel_radius: 0,
                gap: 2.0,
                header_h: 38.0,
                menu_h: 24.0,
                status_h: 24.0,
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

    ctx.style_mut_of(kind.egui_theme(), |style| {
        style.spacing.item_spacing = Vec2::new(6.0, 4.0);
        style.spacing.button_padding = Vec2::new(8.0, 3.5);
        style.spacing.interact_size = Vec2::new(32.0, 24.0);
        style.spacing.window_margin = Margin::same(10);
        style.spacing.scroll.bar_width = 7.0;
        style.spacing.scroll.bar_inner_margin = 2.0;
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(14.0, FontFamily::Name("SemiBold".into())),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(12.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(11.5, FontFamily::Name("Medium".into())),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(11.5, FontFamily::Monospace),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(10.5, FontFamily::Proportional),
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
    let w = (label.chars().count() as f32 * 6.8 + 18.0).max(48.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 24.0),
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
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::new(
            11.5,
            if active {
                FontFamily::Name("SemiBold".into())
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
    fn all_themes_provide_distinct_chrome_and_cards() {
        let dark = Tokens::for_kind(ThemeKind::Dark);
        let medium = Tokens::for_kind(ThemeKind::Medium);
        let light = Tokens::for_kind(ThemeKind::Light);
        assert_ne!(dark.panel_bg, medium.panel_bg);
        assert_ne!(dark.panel_bg, light.panel_bg);
        assert_ne!(medium.panel_bg, light.panel_bg);
        assert_ne!(dark.panel_bg, dark.card_bg);
        assert_ne!(light.panel_bg, light.card_bg);
        assert_eq!(dark.accent, Color32::from_rgb(0x2F, 0x6B, 0xDF));
    }
}
