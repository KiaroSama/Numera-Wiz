//! 9-menu application bar (`File` through `Help`).
//!
//! Every entry paints crisp hover/focus states, carries a unique AccessKit label
//! (`Menu: File`, `Menu: Edit`, ...), and routes straight to real Numera Wiz actions.

use super::{
    WizApp, donate_dialog::REPO_URL, studio_dock::StudioMode, studio_shell::MediaToolTab, theme,
};
use eframe::egui::{
    self, CornerRadius, CursorIcon, FontFamily, FontId, Margin, RichText, Role, Sense, Stroke,
    Vec2, WidgetInfo,
};

pub fn menu_item(ui: &mut egui::Ui, enabled: bool, label: &str, shortcut: &str) -> bool {
    let w = ui.available_width().max(228.0);
    let h = 24.0;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let visuals = ui.visuals();
    let hovered = enabled && (resp.hovered() || resp.has_focus());
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), visuals.selection.bg_fill);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.0, visuals.selection.stroke.color.gamma_multiply(0.65)),
            egui::StrokeKind::Inside,
        );
    }
    let text_col = if enabled {
        visuals.text_color()
    } else {
        visuals.weak_text_color()
    };
    ui.painter().text(
        egui::pos2(rect.min.x + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::new(12.0, FontFamily::Proportional),
        text_col,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            egui::pos2(rect.max.x - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            FontId::new(10.5, FontFamily::Monospace),
            visuals.weak_text_color(),
        );
    }
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    if hovered && resp.clicked() {
        ui.close();
        return true;
    }
    false
}

impl WizApp {
    pub(super) fn open_import_tab(&mut self, tab: MediaToolTab) {
        self.studio_mode = StudioMode::ImportTools;
        self.studio_tool = tab;
        self.command_workspace.open = false;
        self.effects_ui.open = false;
        self.projects.active = false;
    }

    pub(super) fn present_about_dialog(&mut self, ctx: &egui::Context, t: theme::Tokens) {
        if !self.about_open {
            return;
        }
        let mut open = self.about_open;
        let mut open_donate = false;
        egui::Window::new("About Numera Wiz")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .frame(
                egui::Frame::NONE
                    .fill(t.card_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(t.radius_md))
                    .inner_margin(Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(concat!("Numera Wiz v", env!("CARGO_PKG_VERSION")))
                        .size(t.font_size + 3.0)
                        .family(FontFamily::Name("SemiBold".into()))
                        .color(t.text),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "GPU-accelerated FFmpeg 9.1 media studio with full CLI & MCP parity.",
                    )
                    .size(t.font_size - 0.5)
                    .color(t.text_dim),
                );
                ui.add_space(8.0);
                ui.hyperlink_to(
                    RichText::new(REPO_URL)
                        .size(t.font_size - 1.0)
                        .color(t.focus),
                    REPO_URL,
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Support / Donate…").clicked() {
                        open_donate = true;
                    }
                });
                ui.add_space(8.0);
                ui.label(
                    RichText::new("License: GPL-3.0-or-later · Author: KiaroSama")
                        .size((t.font_size - 1.5).max(10.5))
                        .color(t.text_faint),
                );
                ui.label(
                    RichText::new(
                        "Fonts: Inter & JetBrains Mono (SIL OFL) · Vazirmatn RTL fallback",
                    )
                    .size((t.font_size - 1.5).max(10.5))
                    .color(t.text_faint),
                );
            });
        self.about_open = open;
        if open_donate {
            self.about_open = false;
            self.donate_open = true;
        }
    }
}
