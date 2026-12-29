//! Exact reference studio 6-panel docked Editing workspace (`Source` / `Program` / `Properties`,
//! `Project` / `Tools` / `Timeline` / `Aud` meter) with 4px flat gutters, 1px crisp pane borders,
//! 32px underlined headers, and independent draggable splitters on every boundary.

use super::{
    WizApp,
    demo_project::{DEMO_FPS, DEMO_SEQ_DURATION_S},
    svg_icons::{UiIcon, paint_svg_icon},
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Rect, Role, Sense, Stroke,
    StrokeKind, Vec2, WidgetInfo, pos2,
};

pub(super) const PANEL_HEADER_H: f32 = 28.0;
pub(super) const PANE_GAP: f32 = 4.0;
pub(super) const TOOLS_WIDTH: f32 = 36.0;

pub(super) const ACCENT_FILL: Color32 = Color32::from_rgb(0x2f, 0x6b, 0xdf);
pub(super) const ACCENT_TEXT: Color32 = Color32::from_rgb(0x40, 0x96, 0xf3);

pub(super) fn panel_bg(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x1d, 0x1d, 0x1d)
    } else {
        Color32::from_rgb(0xe8, 0xe8, 0xe8)
    }
}

pub(super) fn header_bg(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x24, 0x24, 0x26)
    } else {
        Color32::from_rgb(0xd6, 0xd6, 0xd6)
    }
}

pub(super) fn gutter_bg(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x00, 0x00, 0x00)
    } else {
        Color32::from_rgb(0xb4, 0xb4, 0xb4)
    }
}

pub(super) fn well_bg(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x0e, 0x0e, 0x0e)
    } else {
        Color32::from_rgb(0xfa, 0xfa, 0xfa)
    }
}

pub(super) fn pane_border(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x30, 0x30, 0x30)
    } else {
        Color32::from_rgb(0xaa, 0xaa, 0xaa)
    }
}

pub(super) fn status_bg(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x18, 0x18, 0x1a)
    } else {
        Color32::from_rgb(0xd6, 0xd6, 0xd6)
    }
}

pub(super) fn paint_pane_frame(painter: &egui::Painter, rect: Rect, dark: bool) {
    painter.rect_filled(rect, CornerRadius::ZERO, panel_bg(dark));
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, pane_border(dark)),
        StrokeKind::Inside,
    );
}

pub(super) fn panel_tab_bar<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    t: Tokens,
    tabs: &[(T, &str)],
    active: &mut T,
    menu_salt: &str,
) -> egui::Response {
    let dark = t.palette.is_dark();
    let strip_bg = header_bg(dark);
    let border_col = pane_border(dark);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(10.0), PANEL_HEADER_H),
        Sense::hover(),
    );
    ui.painter().rect_filled(rect, CornerRadius::ZERO, strip_bg);
    ui.painter().line_segment(
        [
            pos2(rect.min.x + 1.0, rect.max.y - 0.5),
            pos2(rect.max.x - 1.0, rect.max.y - 0.5),
        ],
        Stroke::new(1.0, border_col),
    );

    let ham_rect = Rect::from_min_size(
        pos2(rect.min.x + 3.0, rect.min.y),
        Vec2::new(20.0, PANEL_HEADER_H),
    );
    paint_svg_icon(
        ui.ctx(),
        ui.painter(),
        Rect::from_center_size(ham_rect.center(), Vec2::splat(14.0)),
        UiIcon::List,
        t.text_faint,
    );
    let ham_resp = ui
        .interact(ham_rect, ui.scope_id().with(menu_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Panel menu");

    let mut x = ham_rect.max.x + 3.0;
    for &(tab_val, label) in tabs {
        if x > rect.max.x - 16.0 {
            break;
        }
        let is_act = *active == tab_val;
        let col = if is_act { t.text } else { t.text_dim };
        let font = FontId::new(
            11.5,
            FontFamily::Name(if is_act { "Medium" } else { "Regular" }.into()),
        );
        let galley = ui.painter().layout_no_wrap(label.to_owned(), font, col);
        let tab_w = galley.size().x + 16.0;
        let tab_r = Rect::from_min_size(pos2(x, rect.min.y), Vec2::new(tab_w, PANEL_HEADER_H));
        let resp = ui
            .interact(
                tab_r,
                ui.scope_id().with((menu_salt, label)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        if is_act {
            ui.painter().rect_filled(
                tab_r.shrink2(Vec2::new(0.0, 1.0)),
                CornerRadius::ZERO,
                if dark {
                    Color32::from_rgb(0x33, 0x33, 0x33)
                } else {
                    t.row_selected
                },
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                tab_r.shrink2(Vec2::new(0.0, 1.0)),
                CornerRadius::ZERO,
                if dark {
                    Color32::from_rgb(0x2c, 0x2c, 0x2c)
                } else {
                    Color32::from_rgba_unmultiplied(0, 0, 0, 14)
                },
            );
        }
        ui.painter().galley(
            pos2(tab_r.min.x + 8.0, tab_r.center().y - galley.size().y * 0.5),
            galley,
            col,
        );
        if resp.clicked() {
            *active = tab_val;
        }
        x += tab_w;
    }
    ham_resp
}

fn drag_splitter_h(
    ui: &mut egui::Ui,
    id: &str,
    rect: Rect,
    ratio: &mut f32,
    total: f32,
    min_r: f32,
    max_r: f32,
) {
    let resp = ui
        .interact(
            rect.expand2(Vec2::new(0.0, 2.0)),
            ui.scope_id().with(id),
            Sense::drag(),
        )
        .on_hover_cursor(CursorIcon::ResizeVertical);
    if resp.hovered() || resp.dragged() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, ACCENT_TEXT);
    }
    if resp.dragged() && total > 10.0 {
        *ratio = (*ratio + resp.drag_delta().y / total).clamp(min_r, max_r);
    }
}

fn drag_splitter_v(
    ui: &mut egui::Ui,
    id: &str,
    rect: Rect,
    ratio: &mut f32,
    total: f32,
    min_r: f32,
    max_r: f32,
) {
    let resp = ui
        .interact(
            rect.expand2(Vec2::new(2.0, 0.0)),
            ui.scope_id().with(id),
            Sense::drag(),
        )
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    if resp.hovered() || resp.dragged() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, ACCENT_TEXT);
    }
    if resp.dragged() && total > 10.0 {
        *ratio = (*ratio + resp.drag_delta().x / total).clamp(min_r, max_r);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CenterLeftTab {
    Source,
    EffectControls,
    AudioClipMixer,
    Metadata,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CenterRightTab {
    Properties,
    EssentialGraphics,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BottomBinTab {
    Project,
    MediaBrowser,
    Libraries,
    Info,
    Effects,
    Markers,
    History,
}

impl WizApp {
    /// Render the exact 6-panel reference Editing workspace with independent splitters on every edge.
    pub(super) fn render_reference_edit_workspace(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let t = self.current_tokens();
        let dark = t.palette.is_dark();
        let outer = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(outer, CornerRadius::ZERO, gutter_bg(dark));

        if self.dock.playing {
            let dt = ctx.input(|i| i.unstable_dt).clamp(0.0, 0.05);
            let adv = (dt * DEMO_FPS as f32).round().max(1.0) as i64;
            let max_frame = (DEMO_SEQ_DURATION_S * DEMO_FPS as f32) as i64;
            let next = self.dock.playhead_frame + adv;
            if next >= max_frame {
                if self.demo.loop_playback {
                    self.dock.playhead_frame = 0;
                } else {
                    self.dock.playhead_frame = max_frame;
                    self.dock.playing = false;
                }
            } else {
                self.dock.playhead_frame = next;
            }
            ctx.request_repaint();
        }

        let top_h = ((outer.height() - PANE_GAP) * self.dock.top_ratio.clamp(0.30, 0.74)).round();
        let bot_y = outer.min.y + top_h + PANE_GAP;
        let bot_h = (outer.max.y - bot_y).max(160.0);
        let top_rect = Rect::from_min_max(outer.min, pos2(outer.max.x, outer.min.y + top_h));
        let h_split = Rect::from_min_max(
            pos2(outer.min.x, outer.min.y + top_h),
            pos2(outer.max.x, bot_y),
        );
        drag_splitter_h(
            ui,
            "nw-ref-hsplit",
            h_split,
            &mut self.dock.top_ratio,
            outer.height(),
            0.30,
            0.74,
        );

        let avail_top_w = (top_rect.width() - PANE_GAP * 2.0).max(300.0);
        let mut left_r = self.dock.top_left_ratio.clamp(0.18, 0.56);
        let mut mid_r = self.dock.top_mid_ratio.clamp(0.20, 0.62);
        if left_r + mid_r > 0.84 {
            mid_r = (0.84 - left_r).max(0.20);
        }
        let tl_w = (avail_top_w * left_r).round();
        let pr_w = (avail_top_w * mid_r).round();
        let r_tl = Rect::from_min_size(top_rect.min, Vec2::new(tl_w, top_rect.height()));
        let r_prog = Rect::from_min_size(
            pos2(r_tl.max.x + PANE_GAP, top_rect.min.y),
            Vec2::new(pr_w, top_rect.height()),
        );
        let r_props =
            Rect::from_min_max(pos2(r_prog.max.x + PANE_GAP, top_rect.min.y), top_rect.max);

        let v_top1 = Rect::from_min_max(
            pos2(r_tl.max.x, top_rect.min.y),
            pos2(r_prog.min.x, top_rect.max.y),
        );
        drag_splitter_v(
            ui,
            "nw-ref-vsplit-tl",
            v_top1,
            &mut left_r,
            avail_top_w,
            0.18,
            0.56,
        );
        let v_top2 = Rect::from_min_max(
            pos2(r_prog.max.x, top_rect.min.y),
            pos2(r_props.min.x, top_rect.max.y),
        );
        drag_splitter_v(
            ui,
            "nw-ref-vsplit-pr",
            v_top2,
            &mut mid_r,
            avail_top_w,
            0.20,
            0.62,
        );
        self.dock.top_left_ratio = left_r;
        self.dock.top_mid_ratio = mid_r;

        let meters_w = self.dock.meters_width.clamp(80.0, 160.0);
        let flex_bot_w = (outer.width() - PANE_GAP * 3.0 - TOOLS_WIDTH - meters_w).max(240.0);
        let bin_w = (flex_bot_w * self.dock.bottom_col_ratio.clamp(0.16, 0.44)).round();
        let r_bin = Rect::from_min_size(pos2(outer.min.x, bot_y), Vec2::new(bin_w, bot_h));
        let r_tools = Rect::from_min_size(
            pos2(r_bin.max.x + PANE_GAP, bot_y),
            Vec2::new(TOOLS_WIDTH, bot_h),
        );
        let r_aud = Rect::from_min_size(
            pos2(outer.max.x - meters_w, bot_y),
            Vec2::new(meters_w, bot_h),
        );
        let r_tl_panel = Rect::from_min_max(
            pos2(r_tools.max.x + PANE_GAP, bot_y),
            pos2(r_aud.min.x - PANE_GAP, outer.max.y),
        );

        let v_bot1 = Rect::from_min_max(pos2(r_bin.max.x, bot_y), pos2(r_tools.min.x, outer.max.y));
        drag_splitter_v(
            ui,
            "nw-ref-vsplit-bin",
            v_bot1,
            &mut self.dock.bottom_col_ratio,
            flex_bot_w,
            0.16,
            0.44,
        );
        let v_bot2 = Rect::from_min_max(
            pos2(r_tl_panel.max.x, bot_y),
            pos2(r_aud.min.x, outer.max.y),
        );
        let aud_resp = ui
            .interact(
                v_bot2.expand2(Vec2::new(2.0, 0.0)),
                ui.scope_id().with("nw-ref-vsplit-aud"),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if aud_resp.hovered() || aud_resp.dragged() {
            ui.painter()
                .rect_filled(v_bot2, CornerRadius::ZERO, ACCENT_TEXT);
        }
        if aud_resp.dragged() {
            self.dock.meters_width = (meters_w - aud_resp.drag_delta().x).clamp(80.0, 160.0);
        }

        // Top-Left: Source / Effect Controls / Audio Clip Mixer / Metadata
        ui.scope_builder(egui::UiBuilder::new().max_rect(r_tl), |ui| {
            paint_pane_frame(ui.painter(), r_tl, dark);
            let mut active = match self.dock.top_left {
                super::studio_dock::TopLeftTab::Source => CenterLeftTab::Source,
                super::studio_dock::TopLeftTab::EffectControls => CenterLeftTab::EffectControls,
                super::studio_dock::TopLeftTab::AudioClipMixer => CenterLeftTab::AudioClipMixer,
                super::studio_dock::TopLeftTab::Metadata => CenterLeftTab::Metadata,
            };
            panel_tab_bar(
                ui,
                t,
                &[
                    (CenterLeftTab::Source, "Source"),
                    (CenterLeftTab::EffectControls, "Effect Controls"),
                    (CenterLeftTab::AudioClipMixer, "Audio Clip Mixer"),
                    (CenterLeftTab::Metadata, "Metadata"),
                ],
                &mut active,
                "nw-tl-tabs",
            );
            self.dock.top_left = match active {
                CenterLeftTab::Source => super::studio_dock::TopLeftTab::Source,
                CenterLeftTab::EffectControls => super::studio_dock::TopLeftTab::EffectControls,
                CenterLeftTab::AudioClipMixer => super::studio_dock::TopLeftTab::AudioClipMixer,
                CenterLeftTab::Metadata => super::studio_dock::TopLeftTab::Metadata,
            };
            let body = Rect::from_min_max(
                pos2(r_tl.min.x + 1.0, r_tl.min.y + PANEL_HEADER_H),
                pos2(r_tl.max.x - 1.0, r_tl.max.y - 1.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                match self.dock.top_left {
                    super::studio_dock::TopLeftTab::Source => {
                        self.render_ref_source_panel(ui, t, dark);
                    }
                    _ => self.render_top_left_panel(ui, t),
                }
            });
        });

        // Top-Center: clean single `Program` tab in default Editing; all 4 tabs in Color/Scopes/Review
        ui.scope_builder(egui::UiBuilder::new().max_rect(r_prog), |ui| {
            paint_pane_frame(ui.painter(), r_prog, dark);
            let mut active_tr = self.dock.top_right;
            let show_all = self.dock.workspace != super::studio_dock::WorkspacePreset::Editing
                || active_tr != super::studio_dock::TopRightTab::Program;
            let all_prog_tabs = [
                (super::studio_dock::TopRightTab::Program, "Program"),
                (super::studio_dock::TopRightTab::Scopes, "Video Scopes"),
                (super::studio_dock::TopRightTab::Color, "Color Grading"),
                (super::studio_dock::TopRightTab::Reference, "Reference"),
            ];
            let shown_tabs: &[_] = if show_all {
                &all_prog_tabs
            } else {
                &all_prog_tabs[..1]
            };
            let ham_resp = panel_tab_bar(ui, t, shown_tabs, &mut active_tr, "nw-prog-tabs");
            egui::Popup::menu(&ham_resp).show(|ui| {
                for (tab, label) in all_prog_tabs {
                    if ui
                        .selectable_label(active_tr == tab, label)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        active_tr = tab;
                        ui.close();
                    }
                }
            });
            self.dock.top_right = active_tr;
            let body = Rect::from_min_max(
                pos2(r_prog.min.x + 1.0, r_prog.min.y + PANEL_HEADER_H),
                pos2(r_prog.max.x - 1.0, r_prog.max.y - 1.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                match self.dock.top_right {
                    super::studio_dock::TopRightTab::Program => {
                        self.render_ref_program_panel(ui, &ctx, t, dark)
                    }
                    _ => self.render_top_right_panel(ui, t),
                }
            });
        });

        // Top-Right: Properties / Essential Graphics / Text
        ui.scope_builder(egui::UiBuilder::new().max_rect(r_props), |ui| {
            paint_pane_frame(ui.painter(), r_props, dark);
            let props_id = ui.scope_id().with("nw-props-tab");
            let mut active = ui
                .ctx()
                .data(|d| d.get_temp::<CenterRightTab>(props_id))
                .unwrap_or(CenterRightTab::Properties);
            panel_tab_bar(
                ui,
                t,
                &[
                    (CenterRightTab::Properties, "Properties"),
                    (CenterRightTab::EssentialGraphics, "Essential Graphics"),
                    (CenterRightTab::Text, "Text"),
                ],
                &mut active,
                "nw-props-tabs",
            );
            ui.ctx().data_mut(|d| d.insert_temp(props_id, active));
            let body = Rect::from_min_max(
                pos2(r_props.min.x + 1.0, r_props.min.y + PANEL_HEADER_H),
                pos2(r_props.max.x - 1.0, r_props.max.y - 1.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                self.render_ref_properties_panel(ui, t, active);
            });
        });

        // Bottom-Left: Project / Media Browser / Libraries / Info / Effects / Markers / History
        ui.scope_builder(egui::UiBuilder::new().max_rect(r_bin), |ui| {
            paint_pane_frame(ui.painter(), r_bin, dark);
            let mut active = match self.dock.bottom_left {
                super::studio_dock::BottomLeftTab::Project => BottomBinTab::Project,
                super::studio_dock::BottomLeftTab::MediaBrowser => BottomBinTab::MediaBrowser,
                super::studio_dock::BottomLeftTab::Effects => BottomBinTab::Effects,
                super::studio_dock::BottomLeftTab::Markers => BottomBinTab::Markers,
                super::studio_dock::BottomLeftTab::History => BottomBinTab::History,
                super::studio_dock::BottomLeftTab::Info => BottomBinTab::Info,
                super::studio_dock::BottomLeftTab::MediaTools => BottomBinTab::Libraries,
            };
            panel_tab_bar(
                ui,
                t,
                &[
                    (BottomBinTab::Project, "Project"),
                    (BottomBinTab::MediaBrowser, "Media Browser"),
                    (BottomBinTab::Libraries, "Libraries"),
                    (BottomBinTab::Info, "Info"),
                    (BottomBinTab::Effects, "Effects"),
                    (BottomBinTab::Markers, "Markers"),
                    (BottomBinTab::History, "History"),
                ],
                &mut active,
                "nw-bin-tabs",
            );
            self.dock.bottom_left = match active {
                BottomBinTab::Project => super::studio_dock::BottomLeftTab::Project,
                BottomBinTab::MediaBrowser => super::studio_dock::BottomLeftTab::MediaBrowser,
                BottomBinTab::Effects => super::studio_dock::BottomLeftTab::Effects,
                BottomBinTab::Markers => super::studio_dock::BottomLeftTab::Markers,
                BottomBinTab::History => super::studio_dock::BottomLeftTab::History,
                BottomBinTab::Info => super::studio_dock::BottomLeftTab::Info,
                BottomBinTab::Libraries => super::studio_dock::BottomLeftTab::MediaTools,
            };
            let body = Rect::from_min_max(
                pos2(r_bin.min.x + 1.0, r_bin.min.y + PANEL_HEADER_H),
                pos2(r_bin.max.x - 1.0, r_bin.max.y - 1.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                match self.dock.bottom_left {
                    super::studio_dock::BottomLeftTab::Project => {
                        self.render_ref_project_bin(ui, &ctx, t, dark)
                    }
                    _ => self.render_bottom_left_panel(ui, t),
                }
            });
        });

        ui.scope_builder(egui::UiBuilder::new().max_rect(r_tools), |ui| {
            self.render_ref_tools_rail(ui, t, dark);
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(r_tl_panel), |ui| {
            self.render_ref_timeline_panel(ui, &ctx, t, dark);
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(r_aud), |ui| {
            self.render_ref_audio_meter(ui, t, dark);
        });
    }
}
