//! Audited `Clip` and `Sequence` menus with nested submenus and live checkmarks.

use super::MenuAct;
use crate::{
    menu_bar::menu_item, studio_engine::TimeInterpolation, studio_shell::MediaToolTab,
    theme::Tokens, titlebar::inline_menu_button,
};
use eframe::egui;

pub(super) fn render_clip_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    has_sel: bool,
    act: &mut Option<MenuAct>,
) {
    inline_menu_button(ui, t, "Clip", mark_open, |ui| {
        ui.menu_button("Modify", |ui| {
            if menu_item(ui, has_sel, "Audio Channels…", "Shift+G") {
                *act = Some(MenuAct::AudioChannels);
            }
        });
        ui.menu_button("Video Options", |ui| {
            ui.menu_button("Time Interpolation", |ui| {
                for ti in TimeInterpolation::ALL {
                    if menu_item(ui, has_sel, ti.label(), "") {
                        *act = Some(MenuAct::TimeInterp(ti));
                    }
                }
            });
        });
        ui.menu_button("Audio Options", |ui| {
            if menu_item(ui, has_sel, "Audio Gain…", "G") {
                *act = Some(MenuAct::AudioGain);
            }
        });
        ui.separator();
        if menu_item(ui, has_sel, "Speed/Duration…", "Ctrl+R") {
            *act = Some(MenuAct::SpeedDuration);
        }
        if menu_item(ui, has_sel, "Enable / Disable", "Shift+E") {
            *act = Some(MenuAct::ToggleClipEnabled);
        }
        if menu_item(ui, has_sel, "Link / Unlink", "Ctrl+L") {
            *act = Some(MenuAct::ToggleClipLinked);
        }
        if menu_item(ui, has_sel, "Group / Ungroup", "Ctrl+G") {
            *act = Some(MenuAct::ToggleClipGrouped);
        }
        ui.separator();
        if menu_item(ui, true, "Insert", ",") {
            *act = Some(MenuAct::InsertClip);
        }
        if menu_item(ui, true, "Overwrite", ".") {
            *act = Some(MenuAct::OverwriteClip);
        }
        ui.separator();
        if menu_item(ui, true, "Packet Cut…", "") {
            *act = Some(MenuAct::OpenImport(MediaToolTab::CutAndJoin));
        }
        if menu_item(ui, true, "Retime / Encode…", "") {
            *act = Some(MenuAct::OpenImport(MediaToolTab::VideoAndEncode));
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_sequence_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    has_sel: bool,
    snap: bool,
    linked: bool,
    follows: bool,
    through: bool,
    show_caps: bool,
    act: &mut Option<MenuAct>,
) {
    inline_menu_button(ui, t, "Sequence", mark_open, |ui| {
        if menu_item(ui, true, "Sequence Settings…", "") {
            *act = Some(MenuAct::SequenceSettings);
        }
        ui.separator();
        if menu_item(ui, true, "Play / Pause", "Space") {
            *act = Some(MenuAct::TogglePlay);
        }
        if menu_item(ui, true, "Add Edit at Playhead", "Ctrl+K") {
            *act = Some(MenuAct::AddEdit);
        }
        if menu_item(ui, true, "Add Edit to All Tracks", "Ctrl+Shift+K") {
            *act = Some(MenuAct::AddEditAllTracks);
        }
        if menu_item(ui, has_sel, "Apply Video Transition", "Ctrl+D") {
            *act = Some(MenuAct::ApplyDefaultTransition);
        }
        ui.separator();
        if menu_item(ui, true, "Lift", ";") {
            *act = Some(MenuAct::Lift);
        }
        if menu_item(ui, true, "Extract", "'") {
            *act = Some(MenuAct::Extract);
        }
        if menu_item(ui, true, "Close Gap", "") {
            *act = Some(MenuAct::CloseGap);
        }
        ui.separator();
        if menu_item(
            ui,
            true,
            if snap {
                "✓ Snap in Timeline"
            } else {
                "Snap in Timeline"
            },
            "S",
        ) {
            *act = Some(MenuAct::ToggleSnap);
        }
        if menu_item(
            ui,
            true,
            if linked {
                "✓ Linked Selection"
            } else {
                "Linked Selection"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleLinkedSel);
        }
        if menu_item(
            ui,
            true,
            if follows {
                "✓ Selection Follows Playhead"
            } else {
                "Selection Follows Playhead"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleSelFollows);
        }
        if menu_item(
            ui,
            true,
            if through {
                "✓ Show Through Edits"
            } else {
                "Show Through Edits"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleThroughEdits);
        }
        ui.separator();
        if menu_item(ui, true, "Add Tracks…", "") {
            *act = Some(MenuAct::AddTracks);
        }
        if menu_item(ui, true, "Delete Tracks…", "") {
            *act = Some(MenuAct::DeleteTracks);
        }
        ui.menu_button("Captions", |ui| {
            if menu_item(ui, true, "Add Caption at Playhead", "Ctrl+Alt+C") {
                *act = Some(MenuAct::AddCaptionAtPlayhead);
            }
            if menu_item(
                ui,
                true,
                if show_caps {
                    "✓ Show All Caption Tracks"
                } else {
                    "Show All Caption Tracks"
                },
                "",
            ) {
                *act = Some(MenuAct::ToggleCaptions);
            }
        });
        ui.menu_button("Transcript", |ui| {
            if menu_item(ui, true, "Create Captions from Transcript", "") {
                *act = Some(MenuAct::CaptionsFromTranscript);
            }
        });
    });
}
