//! Complete modal dialog suite for Numera Wiz studio operations.

pub(super) mod clip_marker;
pub(super) mod project_seq;
pub(super) mod shortcuts;

use super::{
    WizApp,
    studio_engine::{GeneratedItemKind, TimeInterpolation, clipboard::AttributeMask},
    theme::Tokens,
};
use eframe::egui::{self, Color32};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum StudioDialog {
    NewProject {
        name: String,
    },
    NewSequence {
        name: String,
        width: u32,
        height: u32,
        fps: f64,
    },
    SequenceSettings {
        tab: u8,
    },
    ProjectSettings {
        tab: u8,
    },
    ProjectManager,
    SpeedDuration {
        speed_pct: f32,
        reverse: bool,
        maintain_pitch: bool,
        ripple: bool,
        interp: TimeInterpolation,
    },
    AudioGain {
        mode: u8,
        db: f32,
    },
    AddTracks {
        video: u32,
        audio: u32,
    },
    DeleteTracks {
        empty_video: bool,
        empty_audio: bool,
    },
    GeneratedItem {
        kind: GeneratedItemKind,
        name: String,
        seconds: f32,
    },
    EditMarker {
        name: String,
        comment: String,
        kind: &'static str,
        duration_frames: i64,
        color_idx: usize,
    },
    PasteAttributes {
        mask: AttributeMask,
    },
    RemoveAttributes {
        mask: AttributeMask,
    },
    Find {
        query: String,
    },
    KeyboardShortcuts {
        search: String,
        selected_key: String,
        preset: String,
    },
    SystemReport,
    ExportFrame {
        path: String,
        format: &'static str,
    },
    AudioChannels {
        channels: u16,
    },
}

pub(super) fn dialog_buttons(ui: &mut egui::Ui, ok_label: &str) -> (bool, bool) {
    let mut ok = false;
    let mut cancel = false;
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui
            .add(
                egui::Button::new(egui::RichText::new(ok_label).color(Color32::WHITE))
                    .fill(Color32::from_rgb(0x2f, 0x6b, 0xdf)),
            )
            .clicked()
        {
            ok = true;
        }
        if ui.button("Cancel").clicked() {
            cancel = true;
        }
    });
    (ok, cancel)
}

impl WizApp {
    pub(super) fn render_studio_dialog(&mut self, ctx: &egui::Context, t: Tokens) {
        let Some(mut dlg) = self.active_dialog.take() else {
            return;
        };
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if esc {
            return;
        }
        let keep_open = match &mut dlg {
            StudioDialog::KeyboardShortcuts {
                search,
                selected_key,
                preset,
            } => shortcuts::render_shortcuts_dialog(ctx, t, search, selected_key, preset),
            StudioDialog::NewProject { .. }
            | StudioDialog::NewSequence { .. }
            | StudioDialog::SequenceSettings { .. }
            | StudioDialog::ProjectSettings { .. }
            | StudioDialog::ProjectManager
            | StudioDialog::AddTracks { .. }
            | StudioDialog::DeleteTracks { .. }
            | StudioDialog::GeneratedItem { .. }
            | StudioDialog::SystemReport => {
                project_seq::render_project_seq_dialog(self, ctx, t, &mut dlg)
            }
            StudioDialog::SpeedDuration { .. }
            | StudioDialog::AudioGain { .. }
            | StudioDialog::AudioChannels { .. }
            | StudioDialog::EditMarker { .. }
            | StudioDialog::PasteAttributes { .. }
            | StudioDialog::RemoveAttributes { .. }
            | StudioDialog::Find { .. }
            | StudioDialog::ExportFrame { .. } => {
                clip_marker::render_clip_marker_dialog(self, ctx, t, &mut dlg)
            }
        };
        if keep_open {
            self.active_dialog = Some(dlg);
        }
    }
}
