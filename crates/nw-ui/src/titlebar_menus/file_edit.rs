//! Audited `File` and `Edit` menus with nested submenus.

use super::MenuAct;
use crate::{
    menu_bar::menu_item,
    studio_engine::{GeneratedItemKind, LabelColor},
    theme::Tokens,
    titlebar::inline_menu_button,
};
use eframe::egui;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_file_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    switch_ok: bool,
    intake_ok: bool,
    has_sel: bool,
    has_caps: bool,
    dirty: bool,
    act: &mut Option<MenuAct>,
) {
    inline_menu_button(ui, t, "File", mark_open, |ui| {
        ui.menu_button("New", |ui| {
            if menu_item(ui, switch_ok, "Project…", "Ctrl+Alt+N") {
                *act = Some(MenuAct::NewProject);
            }
            if menu_item(ui, true, "Demo Project", "") {
                *act = Some(MenuAct::OpenDemoProject);
            }
            if menu_item(ui, true, "Sequence…", "Ctrl+N") {
                *act = Some(MenuAct::NewSequence);
            }
            ui.separator();
            for (kind, sc) in [
                (GeneratedItemKind::Bin, "Ctrl+B"),
                (GeneratedItemKind::SearchBin, ""),
                (GeneratedItemKind::OfflineFile, ""),
                (GeneratedItemKind::AdjustmentLayer, ""),
                (GeneratedItemKind::BarsAndTone, ""),
                (GeneratedItemKind::BlackVideo, ""),
                (GeneratedItemKind::ColorMatte, ""),
                (GeneratedItemKind::CountingLeader, ""),
                (GeneratedItemKind::TransparentVideo, ""),
            ] {
                if menu_item(ui, true, &format!("{}…", kind.label()), sc) {
                    *act = Some(MenuAct::NewGenerated(kind));
                }
            }
        });
        ui.menu_button("Import From", |ui| {
            if menu_item(ui, true, "Demo Footage", "") {
                *act = Some(MenuAct::MaterializeDemo);
            }
            if menu_item(ui, true, "Media Browser", "Ctrl+Alt+I") {
                *act = Some(MenuAct::ImportFromMediaBrowser);
            }
        });
        ui.menu_button("Export", |ui| {
            if menu_item(ui, switch_ok, "Export Studio…", "Ctrl+M") {
                *act = Some(MenuAct::OpenExport);
            }
            if menu_item(ui, true, "Quick Export…", "Ctrl+Alt+M") {
                *act = Some(MenuAct::ToggleQuickExport);
            }
            if menu_item(ui, true, "Export Frame…", "") {
                *act = Some(MenuAct::ExportFrame);
            }
            ui.separator();
            if menu_item(ui, true, "Markers as CSV", "") {
                *act = Some(MenuAct::ExportMarkersCsv);
            }
            if menu_item(ui, has_caps, "Captions as SRT", "") {
                *act = Some(MenuAct::ExportCaptionsSrt);
            }
        });
        ui.separator();
        if menu_item(ui, true, "Home…", "") {
            *act = Some(MenuAct::OpenHome);
        }
        if menu_item(ui, dirty || true, "Save", "Ctrl+S") {
            *act = Some(MenuAct::Save);
        }
        if menu_item(ui, dirty, "Revert", "") {
            *act = Some(MenuAct::Revert);
        }
        ui.separator();
        if menu_item(ui, true, "Link Media…", "") {
            *act = Some(MenuAct::LinkMedia);
        }
        if menu_item(ui, has_sel, "Make Offline", "") {
            *act = Some(MenuAct::MakeOffline);
        }
        if menu_item(ui, intake_ok, "Import…", "Ctrl+I") {
            *act = Some(MenuAct::TriggerImport);
        }
        if menu_item(ui, true, "Import from Media Browser", "Ctrl+Alt+I") {
            *act = Some(MenuAct::ImportFromMediaBrowser);
        }
        ui.separator();
        ui.menu_button("Project Settings", |ui| {
            if menu_item(ui, true, "General…", "") {
                *act = Some(MenuAct::ProjectSettings(0));
            }
            if menu_item(ui, true, "Scratch Disks…", "") {
                *act = Some(MenuAct::ProjectSettings(1));
            }
            if menu_item(ui, true, "Ingest Settings…", "") {
                *act = Some(MenuAct::ProjectSettings(2));
            }
        });
        if menu_item(ui, true, "Project Manager…", "") {
            *act = Some(MenuAct::ProjectManager);
        }
        ui.separator();
        if menu_item(ui, true, "Exit", "Alt+F4") {
            *act = Some(MenuAct::RequestClose);
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_edit_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    switch_ok: bool,
    has_sel: bool,
    has_clip: bool,
    can_undo: bool,
    can_redo: bool,
    active_lang: &'static str,
    act: &mut Option<MenuAct>,
) {
    inline_menu_button(ui, t, "Edit", mark_open, |ui| {
        if menu_item(ui, can_undo, "Undo", "Ctrl+Z") {
            *act = Some(MenuAct::Undo);
        }
        if menu_item(ui, can_redo, "Redo", "Ctrl+Shift+Z") {
            *act = Some(MenuAct::Redo);
        }
        ui.separator();
        if menu_item(ui, has_sel, "Cut", "Ctrl+X") {
            *act = Some(MenuAct::Cut);
        }
        if menu_item(ui, has_sel, "Copy", "Ctrl+C") {
            *act = Some(MenuAct::Copy);
        }
        if menu_item(ui, has_clip, "Paste", "Ctrl+V") {
            *act = Some(MenuAct::Paste);
        }
        if menu_item(ui, has_sel && has_clip, "Paste Attributes…", "Ctrl+Alt+V") {
            *act = Some(MenuAct::PasteAttributes);
        }
        if menu_item(ui, has_sel, "Remove Attributes…", "") {
            *act = Some(MenuAct::RemoveAttributes);
        }
        ui.separator();
        if menu_item(ui, has_sel, "Clear", "Backspace") {
            *act = Some(MenuAct::ClearClip);
        }
        if menu_item(ui, has_sel, "Ripple Delete", "Shift+Delete") {
            *act = Some(MenuAct::RippleDelete);
        }
        if menu_item(ui, true, "Select All", "Ctrl+A") {
            *act = Some(MenuAct::SelectAll);
        }
        if menu_item(ui, has_sel, "Deselect All", "Ctrl+Shift+A") {
            *act = Some(MenuAct::DeselectAll);
        }
        ui.separator();
        if menu_item(ui, true, "Find…", "Ctrl+F") {
            *act = Some(MenuAct::Find);
        }
        if menu_item(ui, has_sel, "Duplicate", "Ctrl+Shift+/") {
            *act = Some(MenuAct::DuplicateClip);
        }
        ui.menu_button("Label", |ui| {
            for col in LabelColor::ALL {
                if menu_item(ui, has_sel, col.name(), "") {
                    *act = Some(MenuAct::SetLabel(col));
                }
            }
        });
        ui.menu_button("Language", |ui| {
            for lang in [
                "English",
                "فارسی (Persian)",
                "Русский (Russian)",
                "Deutsch",
                "Français",
                "Español",
            ] {
                let prefix = if active_lang == lang { "✓ " } else { "" };
                if menu_item(ui, true, &format!("{prefix}{lang}"), "") {
                    *act = Some(MenuAct::SetLanguage(lang));
                }
            }
        });
        ui.separator();
        if menu_item(ui, true, "Command Palette…", "Ctrl+K") {
            *act = Some(MenuAct::OpenPalette);
        }
        if menu_item(
            ui,
            switch_ok,
            &format!(
                "Command Explorer ({})…",
                nw_domain::commands::active_registry().len()
            ),
            "",
        ) {
            *act = Some(MenuAct::OpenCommands);
        }
        if menu_item(ui, true, "Keyboard Shortcuts…", "Ctrl+Alt+K") {
            *act = Some(MenuAct::OpenShortcuts);
        }
        if menu_item(ui, true, "Preferences…", "Ctrl+,") {
            *act = Some(MenuAct::OpenPrefs);
        }
        if menu_item(ui, switch_ok, "GPU & Engine Status…", "") {
            *act = Some(MenuAct::GpuProbe);
        }
    });
}
