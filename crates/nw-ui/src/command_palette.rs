//! Fast `Ctrl+K` Command Palette searching all canonical commands,
//! FFmpeg effects, and Numera Wiz workspaces with cached match indices.

use super::{
    Action, WizApp,
    studio_dock::{BottomLeftTab, StudioMode, WorkspacePreset},
};
use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Key, Margin, RichText, Role, Stroke, TextFormat,
    WidgetInfo, text::LayoutJob,
};
use nw_domain::{commands, effect_catalog};
use serde_json::json;
use std::sync::OnceLock;

#[derive(Clone, Copy)]
enum PaletteKind {
    Command,
    Effect,
    Workspace(WorkspacePreset),
    Shortcut(&'static str),
}

struct PaletteItem {
    title: String,
    subtitle: String,
    badge: &'static str,
    search_blob: String,
    kind: PaletteKind,
}

fn palette_index() -> &'static [PaletteItem] {
    static INDEX: OnceLock<Vec<PaletteItem>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut items = Vec::with_capacity(1060);
        for ws in WorkspacePreset::ALL {
            items.push(PaletteItem {
                title: format!("Workspace: {}", ws.label()),
                subtitle: "Switch Numera Wiz panel layout".into(),
                badge: "Workspace",
                search_blob: format!("workspace {} layout panel", ws.label().to_ascii_lowercase()),
                kind: PaletteKind::Workspace(ws),
            });
        }
        items.push(PaletteItem {
            title: "Quick Export".into(),
            subtitle: "Open GPU-accelerated export presets popover".into(),
            badge: "Action",
            search_blob: "quick export gpu h264 hevc av1 ffv1".into(),
            kind: PaletteKind::Shortcut("quick_export"),
        });
        items.push(PaletteItem {
            title: "Toggle Dark / Light Theme".into(),
            subtitle: "Run the Glimm silver sweep theme transition".into(),
            badge: "Theme",
            search_blob: "theme dark light appearance sweep silver".into(),
            kind: PaletteKind::Shortcut("toggle_theme"),
        });
        items.push(PaletteItem {
            title: "GPU & Hardware Diagnostics".into(),
            subtitle: "Probe CUDA, Vulkan, AMF, QSV, VAAPI, D3D11VA".into(),
            badge: "GPU",
            search_blob: "gpu hardware probe cuda vulkan amf qsv vaapi d3d11".into(),
            kind: PaletteKind::Shortcut("gpu_probe"),
        });
        for desc in commands::active_registry() {
            items.push(PaletteItem {
                title: desc.id.clone(),
                subtitle: desc.label.clone(),
                badge: "Command",
                search_blob: format!(
                    "{} {}",
                    desc.id.to_ascii_lowercase(),
                    desc.label.to_ascii_lowercase(),
                ),
                kind: PaletteKind::Command,
            });
        }
        if let Ok(list) = effect_catalog::list(&effect_catalog::ListInput::default()) {
            for fx in list.items {
                items.push(PaletteItem {
                    title: fx.label.clone(),
                    subtitle: format!("{} · {}", fx.domain.as_str(), fx.category),
                    badge: "Effect",
                    search_blob: format!(
                        "{} {} {} {}",
                        fx.capability_id.to_ascii_lowercase(),
                        fx.label.to_ascii_lowercase(),
                        fx.ffmpeg_filters.to_ascii_lowercase(),
                        fx.category.to_ascii_lowercase()
                    ),
                    kind: PaletteKind::Effect,
                });
            }
        }
        items
    })
}

#[derive(Default)]
pub(super) struct CommandPaletteState {
    pub(super) open: bool,
    pub(super) query: String,
    cached_query: String,
    cached_hits: Vec<usize>,
    selected: usize,
    focus_input: bool,
}

impl CommandPaletteState {
    pub(super) fn open_palette(&mut self) {
        self.open = true;
        self.selected = 0;
        self.focus_input = true;
        self.refresh_hits();
    }

    pub(super) fn toggle(&mut self) {
        if self.open {
            self.open = false;
        } else {
            self.open_palette();
        }
    }

    fn refresh_hits(&mut self) {
        if self.cached_query == self.query && !self.cached_hits.is_empty() {
            return;
        }
        let needle = self.query.trim().to_ascii_lowercase();
        let all = palette_index();
        self.cached_hits.clear();
        for (idx, item) in all.iter().enumerate() {
            if needle.is_empty() || item.search_blob.contains(&needle) {
                self.cached_hits.push(idx);
                if self.cached_hits.len() >= 48 {
                    break;
                }
            }
        }
        self.cached_query = self.query.clone();
        if self.selected >= self.cached_hits.len() {
            self.selected = 0;
        }
    }
}

impl WizApp {
    pub(super) fn present_command_palette(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::K)) {
            self.palette.toggle();
        }
        if !self.palette.open {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.palette.open = false;
            return;
        }
        self.palette.refresh_hits();

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown))
            && !self.palette.cached_hits.is_empty()
        {
            self.palette.selected = (self.palette.selected + 1) % self.palette.cached_hits.len();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp))
            && !self.palette.cached_hits.is_empty()
        {
            let len = self.palette.cached_hits.len();
            self.palette.selected = (self.palette.selected + len - 1) % len;
        }
        let mut activate = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
        let mut chosen_idx = activate
            .then(|| self.palette.cached_hits.get(self.palette.selected).copied())
            .flatten();

        let t = self.current_tokens();
        let cmd_count = commands::active_registry().len();
        let fx_count = effect_catalog::counts().total;
        let all = palette_index();
        egui::Area::new(egui::Id::unique("nw-command-palette"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 72.0))
            .show(ctx, |ui| {
                let width = (ctx.content_rect().width() - 48.0).clamp(320.0, 620.0);
                egui::Frame::NONE
                    .fill(t.card_bg)
                    .stroke(Stroke::new(1.5, t.focus))
                    .corner_radius(CornerRadius::same(t.radius_md))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Ctrl+K")
                                    .size(10.5)
                                    .family(FontFamily::Monospace)
                                    .color(t.focus),
                            );
                            let edit = egui::TextEdit::singleline(&mut self.palette.query)
                                .hint_text(format!(
                                    "Search {cmd_count} commands, {fx_count} effects, workspaces…"
                                ))
                                .desired_width((width - 110.0).max(160.0));
                            let resp = ui.add(edit);
                            if self.palette.focus_input {
                                resp.request_focus();
                                self.palette.focus_input = false;
                            }
                            if resp.changed() {
                                self.palette.refresh_hits();
                            }
                            if ui.small_button("Esc").clicked() {
                                self.palette.open = false;
                            }
                        });
                        ui.add_space(6.0);
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(340.0).show_rows(
                            ui,
                            42.0,
                            self.palette.cached_hits.len(),
                            |ui, row_range| {
                                for row in row_range {
                                    let item_idx = self.palette.cached_hits[row];
                                    let item = &all[item_idx];
                                    let is_sel = row == self.palette.selected;
                                    let fill = if is_sel {
                                        t.accent_soft
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    };
                                    let badge_color = match item.badge {
                                        "Workspace" => t.accent,
                                        "Effect" => t.success,
                                        "GPU" => t.warning,
                                        _ => t.text_faint,
                                    };
                                    let mut job = LayoutJob::default();
                                    job.append(
                                        &format!("[{}]  ", item.badge),
                                        0.0,
                                        TextFormat {
                                            font_id: FontId::new(
                                                10.5,
                                                FontFamily::Name("SemiBold".into()),
                                            ),
                                            color: badge_color,
                                            ..Default::default()
                                        },
                                    );
                                    job.append(
                                        &format!("{}\n", item.title),
                                        0.0,
                                        TextFormat {
                                            font_id: FontId::new(
                                                12.0,
                                                FontFamily::Name("Medium".into()),
                                            ),
                                            color: t.text,
                                            ..Default::default()
                                        },
                                    );
                                    job.append(
                                        &item.subtitle,
                                        0.0,
                                        TextFormat {
                                            font_id: FontId::new(10.5, FontFamily::Proportional),
                                            color: t.text_faint,
                                            ..Default::default()
                                        },
                                    );
                                    let row_btn = egui::Button::new(job)
                                        .fill(fill)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(CornerRadius::same(3))
                                        .min_size(egui::vec2(ui.available_width(), 38.0));
                                    let resp = ui
                                        .add(row_btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    resp.widget_info(|| {
                                        WidgetInfo::labeled(Role::Button, true, &item.title)
                                    });
                                    if resp.hovered() {
                                        self.palette.selected = row;
                                    }
                                    if resp.clicked() {
                                        chosen_idx = Some(item_idx);
                                        activate = true;
                                        ui.ctx().request_repaint();
                                    }
                                }
                                if self.palette.cached_hits.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "No matching commands, effects, or workspaces.",
                                        )
                                        .size(11.5)
                                        .color(t.text_faint),
                                    );
                                }
                            },
                        );
                    });
            });

        if activate && let Some(item_idx) = chosen_idx {
            let item = &all[item_idx];
            let kind = item.kind;
            let title = item.title.clone();
            self.palette.open = false;
            match kind {
                PaletteKind::Workspace(ws) => self.apply_workspace(ws, ctx),
                PaletteKind::Shortcut("quick_export") => self.quick_export.open = true,
                PaletteKind::Shortcut("toggle_theme") => self.toggle_theme(ctx),
                PaletteKind::Shortcut("gpu_probe") => {
                    self.studio_mode = StudioMode::ImportTools;
                    self.studio_tool = super::studio_shell::MediaToolTab::System;
                    self.effects_ui.open = false;
                    self.projects.active = false;
                    self.query(
                        nw_domain::gpu_accel::STATUS_COMMAND,
                        json!({"probe": true}),
                        Action::GpuStatus,
                        ctx,
                    );
                }
                PaletteKind::Shortcut(_) => {}
                PaletteKind::Command => {
                    self.open_commands(ctx);
                    self.status = format!("Command Explorer opened for `{title}`.");
                }
                PaletteKind::Effect => {
                    self.open_edit_mode(ctx);
                    self.dock.focus_bottom_left(BottomLeftTab::Effects);
                    self.effects_ui.query = title;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_indexes_commands_effects_and_workspaces() {
        let idx = palette_index();
        assert!(idx.len() > 500, "expected commands + effects + workspaces");
        let mut st = CommandPaletteState {
            query: "workspace".into(),
            ..Default::default()
        };
        st.refresh_hits();
        assert!(st.cached_hits.len() >= 9);
    }
}
