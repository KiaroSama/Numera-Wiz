//! Reference Editing workspace Project bin panel: amber folders, search, thumbnails, and view modes.

use super::{
    WizApp,
    demo_project::{ProjectBin, ProjectViewMode, SourceItem},
    demo_video::{DemoGraphic, DemoScene},
    icons_tools,
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Rect, RichText, Sense, Vec2, pos2,
};

impl WizApp {
    pub(super) fn render_ref_project_bin(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: Tokens,
        dark: bool,
    ) {
        let full = ui.available_rect_before_wrap();
        let top_bar_h = 52.0;
        let footer_h = 26.0;
        let body_rect = Rect::from_min_max(
            pos2(full.min.x, full.min.y + top_bar_h),
            pos2(
                full.max.x,
                (full.max.y - footer_h).max(full.min.y + top_bar_h),
            ),
        );

        ui.scope_builder(
            egui::UiBuilder::new().max_rect(
                Rect::from_min_size(full.min, Vec2::new(full.width(), top_bar_h))
                    .shrink2(Vec2::new(8.0, 4.0)),
            ),
            |ui| {
                ui.horizontal(|ui| {
                    let up_btn = ui
                        .add_enabled(
                            self.demo.current_bin != ProjectBin::Root,
                            egui::Button::new("↑").frame(false),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Up one bin");
                    if up_btn.clicked() {
                        self.demo.current_bin = ProjectBin::Root;
                    }
                    let crumb = if self.demo.current_bin == ProjectBin::Root {
                        format!("{}.nwproj", self.demo.title)
                    } else {
                        format!(
                            "{}.nwproj / {}",
                            self.demo.title,
                            self.demo.current_bin.name()
                        )
                    };
                    ui.label(RichText::new(crumb).size(11.5).color(t.text_dim));
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.demo.bin_search)
                            .hint_text("Search")
                            .desired_width((full.width() - 96.0).max(80.0)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{} items", self.demo.current_bin.item_count()))
                                .size(11.0)
                                .color(t.text_faint),
                        );
                    });
                });
            },
        );

        ui.scope_builder(
            egui::UiBuilder::new().max_rect(body_rect.shrink(10.0)),
            |ui| {
                let query = self.demo.bin_search.trim().to_ascii_lowercase();
                match self.demo.current_bin {
                    ProjectBin::Root => {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(14.0, 12.0);
                            for bin in ProjectBin::TOP_BINS {
                                if !query.is_empty()
                                    && !bin.name().to_ascii_lowercase().contains(&query)
                                {
                                    continue;
                                }
                                let (card, resp) =
                                    ui.allocate_exact_size(Vec2::new(102.0, 74.0), Sense::click());
                                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                if resp.hovered() {
                                    ui.painter().rect_filled(
                                        card,
                                        CornerRadius::same(4),
                                        t.row_selected,
                                    );
                                }
                                let icon_r = Rect::from_center_size(
                                    pos2(card.center().x, card.min.y + 26.0),
                                    Vec2::new(40.0, 30.0),
                                );
                                icons_tools::paint_amber_folder(ui.painter(), icon_r);
                                ui.painter().text(
                                    pos2(card.min.x + 6.0, card.max.y - 12.0),
                                    egui::Align2::LEFT_CENTER,
                                    bin.name(),
                                    FontId::new(11.5, FontFamily::Proportional),
                                    t.text,
                                );
                                ui.painter().text(
                                    pos2(card.max.x - 4.0, card.max.y - 12.0),
                                    egui::Align2::RIGHT_CENTER,
                                    format!("{} items", bin.item_count()),
                                    FontId::new(10.0, FontFamily::Proportional),
                                    t.text_faint,
                                );
                                if resp.clicked() || resp.double_clicked() {
                                    self.demo.current_bin = bin;
                                }
                            }
                        });
                    }
                    ProjectBin::Footage => {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                            for scene in DemoScene::ALL {
                                if !query.is_empty()
                                    && !scene.file_name().to_ascii_lowercase().contains(&query)
                                {
                                    continue;
                                }
                                let tex = self.demo.ensure_scene_thumb(ctx, scene).id();
                                let (card, resp) =
                                    ui.allocate_exact_size(Vec2::new(106.0, 78.0), Sense::click());
                                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                if resp.hovered() {
                                    ui.painter().rect_filled(
                                        card,
                                        CornerRadius::same(3),
                                        t.row_selected,
                                    );
                                }
                                let img_r = Rect::from_min_size(
                                    pos2(card.min.x + 5.0, card.min.y + 4.0),
                                    Vec2::new(96.0, 54.0),
                                );
                                ui.painter().image(
                                    tex,
                                    img_r,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                                ui.painter().text(
                                    pos2(card.center().x, card.max.y - 10.0),
                                    egui::Align2::CENTER_CENTER,
                                    scene.file_name(),
                                    FontId::new(10.5, FontFamily::Proportional),
                                    t.text,
                                );
                                if resp.double_clicked() || resp.clicked() {
                                    self.demo.loaded_source = Some(SourceItem::Scene(scene));
                                    self.dock.top_left = super::studio_dock::TopLeftTab::Source;
                                }
                            }
                        });
                    }
                    ProjectBin::Graphics => {
                        ui.horizontal_wrapped(|ui| {
                            for g in DemoGraphic::ALL {
                                let tex = self.demo.ensure_graphic_thumb(ctx, g).id();
                                let (card, resp) =
                                    ui.allocate_exact_size(Vec2::new(106.0, 78.0), Sense::click());
                                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                let img_r = Rect::from_min_size(
                                    pos2(card.min.x + 5.0, card.min.y + 4.0),
                                    Vec2::new(96.0, 54.0),
                                );
                                ui.painter().image(
                                    tex,
                                    img_r,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                                ui.painter().text(
                                    pos2(card.center().x, card.max.y - 10.0),
                                    egui::Align2::CENTER_CENTER,
                                    g.name(),
                                    FontId::new(10.0, FontFamily::Proportional),
                                    t.text,
                                );
                                if resp.clicked() {
                                    self.demo.loaded_source = Some(SourceItem::Graphic(g));
                                    self.dock.top_left = super::studio_dock::TopLeftTab::Source;
                                }
                            }
                        });
                    }
                    ProjectBin::Audio => {
                        ui.label(
                            RichText::new("Ambient_Score.wav  (26.75 s · 48 kHz Stereo · WAV)")
                                .size(11.5)
                                .color(t.text),
                        );
                    }
                    ProjectBin::Sequences => {
                        for seq in ["Main Edit", "Rough Cut"] {
                            if ui
                                .selectable_label(self.demo.active_sequence == seq, seq)
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.demo.active_sequence = seq;
                            }
                        }
                    }
                }
            },
        );

        let foot_r = Rect::from_min_max(pos2(full.min.x, full.max.y - footer_h), full.max);
        ui.painter().rect_filled(
            foot_r,
            CornerRadius::ZERO,
            if dark {
                Color32::from_rgb(24, 24, 27)
            } else {
                t.header_bg
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(foot_r.shrink2(Vec2::new(8.0, 2.0))),
            |ui| {
                ui.horizontal(|ui| {
                    for (mode, idx, tip) in [
                        (ProjectViewMode::List, 0u8, "List View"),
                        (ProjectViewMode::Icon, 1u8, "Icon View"),
                        (ProjectViewMode::Freeform, 2u8, "Freeform View"),
                    ] {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        let resp = resp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(tip);
                        let active = self.demo.view_mode == mode;
                        if active {
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(2), t.row_selected);
                        }
                        icons_tools::paint_view_mode_icon(
                            ui.painter(),
                            r,
                            if active { t.text } else { t.text_dim },
                            idx,
                        );
                        if resp.clicked() {
                            self.demo.view_mode = mode;
                        }
                    }
                    ui.add(
                        egui::Slider::new(&mut self.demo.bin_thumb_size, 64.0..=180.0)
                            .show_value(false)
                            .custom_formatter(|_, _| String::new()),
                    );
                });
            },
        );
    }
}
