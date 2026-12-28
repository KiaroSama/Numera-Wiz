//! Reference Editing workspace Project bin panel: amber Phosphor folders, compact search input,
//! thumbnails, view modes, and bottom action icon strip.

use super::{
    WizApp,
    demo_project::{ProjectBin, ProjectViewMode, SourceItem},
    demo_video::{DemoGraphic, DemoScene},
    studio_ref_edit::{pane_border, status_bg, well_bg},
    svg_icons::{UiIcon, paint_svg_icon},
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2, pos2,
};

const AMBER_FOLDER: Color32 = Color32::from_rgb(0xe0, 0xa4, 0x48);

impl WizApp {
    pub(super) fn render_ref_project_bin(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: Tokens,
        dark: bool,
    ) {
        let full = ui.available_rect_before_wrap();
        let top_bar_h = 54.0;
        let footer_h = 28.0;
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
                    .shrink2(Vec2::new(10.0, 5.0)),
            ),
            |ui| {
                ui.horizontal(|ui| {
                    let up_enabled = self.demo.current_bin != ProjectBin::Root;
                    let (up_r, up_resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                    let up_resp = up_resp
                        .on_hover_cursor(if up_enabled {
                            CursorIcon::PointingHand
                        } else {
                            CursorIcon::Default
                        })
                        .on_hover_text("Up one bin");
                    paint_svg_icon(
                        ctx,
                        ui.painter(),
                        up_r.shrink(2.0),
                        UiIcon::FolderUp,
                        if up_enabled { t.text_dim } else { t.text_faint },
                    );
                    if up_enabled && up_resp.clicked() {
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
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    let search_w = (full.width() - 108.0).clamp(110.0, 210.0);
                    let (sr, _) = ui.allocate_exact_size(Vec2::new(search_w, 22.0), Sense::hover());
                    ui.painter()
                        .rect_filled(sr, CornerRadius::same(4), well_bg(dark));
                    ui.painter().rect_stroke(
                        sr,
                        CornerRadius::same(4),
                        Stroke::new(1.0, pane_border(dark)),
                        StrokeKind::Inside,
                    );
                    paint_svg_icon(
                        ctx,
                        ui.painter(),
                        Rect::from_center_size(
                            pos2(sr.min.x + 12.0, sr.center().y),
                            Vec2::splat(12.0),
                        ),
                        UiIcon::MagnifyingGlass,
                        t.text_faint,
                    );
                    let edit_r = Rect::from_min_max(
                        pos2(sr.min.x + 22.0, sr.min.y + 1.0),
                        pos2(sr.max.x - 4.0, sr.max.y - 1.0),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(edit_r), |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.demo.bin_search)
                                .hint_text("Search")
                                .frame(egui::Frame::NONE)
                                .desired_width(edit_r.width()),
                        );
                    });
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
            egui::UiBuilder::new().max_rect(body_rect.shrink2(Vec2::new(12.0, 10.0))),
            |ui| {
                let query = self.demo.bin_search.trim().to_ascii_lowercase();
                match self.demo.current_bin {
                    ProjectBin::Root => {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(16.0, 14.0);
                            for bin in ProjectBin::TOP_BINS {
                                if !query.is_empty()
                                    && !bin.name().to_ascii_lowercase().contains(&query)
                                {
                                    continue;
                                }
                                let (card, resp) =
                                    ui.allocate_exact_size(Vec2::new(124.0, 86.0), Sense::click());
                                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                if resp.hovered() {
                                    ui.painter().rect_filled(
                                        card,
                                        CornerRadius::same(4),
                                        if dark {
                                            Color32::from_rgb(0x2c, 0x2c, 0x2c)
                                        } else {
                                            t.row_selected
                                        },
                                    );
                                }
                                let icon_r = Rect::from_center_size(
                                    pos2(card.center().x, card.min.y + 32.0),
                                    Vec2::splat(44.0),
                                );
                                paint_svg_icon(
                                    ctx,
                                    ui.painter(),
                                    icon_r,
                                    UiIcon::Folder,
                                    AMBER_FOLDER,
                                );
                                ui.painter().text(
                                    pos2(card.min.x + 8.0, card.max.y - 12.0),
                                    egui::Align2::LEFT_CENTER,
                                    bin.name(),
                                    FontId::new(11.5, FontFamily::Proportional),
                                    t.text,
                                );
                                ui.painter().text(
                                    pos2(card.max.x - 6.0, card.max.y - 12.0),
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
                            ui.spacing_mut().item_spacing = Vec2::new(12.0, 10.0);
                            for scene in DemoScene::ALL {
                                if !query.is_empty()
                                    && !scene.file_name().to_ascii_lowercase().contains(&query)
                                {
                                    continue;
                                }
                                let tex = self.demo.ensure_scene_thumb(ctx, scene).id();
                                let (card, resp) =
                                    ui.allocate_exact_size(Vec2::new(116.0, 82.0), Sense::click());
                                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                if resp.hovered() {
                                    ui.painter().rect_filled(
                                        card,
                                        CornerRadius::same(3),
                                        t.row_selected,
                                    );
                                }
                                let img_r = Rect::from_min_size(
                                    pos2(card.min.x + 6.0, card.min.y + 4.0),
                                    Vec2::new(104.0, 58.0),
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
                            ui.spacing_mut().item_spacing = Vec2::new(12.0, 10.0);
                            for g in DemoGraphic::ALL {
                                let tex = self.demo.ensure_graphic_thumb(ctx, g).id();
                                let (card, resp) =
                                    ui.allocate_exact_size(Vec2::new(116.0, 82.0), Sense::click());
                                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                if resp.hovered() {
                                    ui.painter().rect_filled(
                                        card,
                                        CornerRadius::same(3),
                                        t.row_selected,
                                    );
                                }
                                let img_r = Rect::from_min_size(
                                    pos2(card.min.x + 6.0, card.min.y + 4.0),
                                    Vec2::new(104.0, 58.0),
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
                                    FontId::new(10.5, FontFamily::Proportional),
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
        ui.painter()
            .rect_filled(foot_r, CornerRadius::ZERO, status_bg(dark));
        ui.painter().line_segment(
            [
                pos2(foot_r.min.x, foot_r.min.y + 0.5),
                pos2(foot_r.max.x, foot_r.min.y + 0.5),
            ],
            Stroke::new(1.0, pane_border(dark)),
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(foot_r.shrink2(Vec2::new(8.0, 2.0))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (mode, icon, tip) in [
                        (ProjectViewMode::List, UiIcon::ListBullets, "List View"),
                        (ProjectViewMode::Icon, UiIcon::SquaresFour, "Icon View"),
                        (ProjectViewMode::Freeform, UiIcon::GridFour, "Freeform View"),
                    ] {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        let resp = resp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(tip);
                        let active = self.demo.view_mode == mode;
                        if active {
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(3), t.row_selected);
                        }
                        paint_svg_icon(
                            ctx,
                            ui.painter(),
                            r.shrink(3.0),
                            icon,
                            if active { t.text } else { t.text_dim },
                        );
                        if resp.clicked() {
                            self.demo.view_mode = mode;
                        }
                    }
                    ui.add_space(4.0);
                    ui.add_sized(
                        [76.0, 16.0],
                        egui::Slider::new(&mut self.demo.bin_thumb_size, 64.0..=180.0)
                            .show_value(false)
                            .custom_formatter(|_, _| String::new()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (idx, icon, tip) in [
                            (0u8, UiIcon::Trash, "Clear Selected Bin"),
                            (1u8, UiIcon::FilePlus, "New Item"),
                            (2u8, UiIcon::FolderOpen, "New Bin"),
                            (3u8, UiIcon::MagnifyingGlass, "Filter Items"),
                        ] {
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                            let resp = resp
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(tip);
                            if resp.hovered() {
                                ui.painter()
                                    .rect_filled(r, CornerRadius::same(3), t.row_selected);
                            }
                            paint_svg_icon(
                                ctx,
                                ui.painter(),
                                r.shrink(3.0),
                                icon,
                                if resp.hovered() { t.text } else { t.text_dim },
                            );
                            if resp.clicked() {
                                self.status = match idx {
                                    0 => "No removable clip selected in bin.".into(),
                                    1 => "New sequence item dialog ready.".into(),
                                    2 => "Project bins are managed from the root folder.".into(),
                                    _ => "Type in the Search field above to filter bins.".into(),
                                };
                            }
                        }
                    });
                });
            },
        );
    }
}
