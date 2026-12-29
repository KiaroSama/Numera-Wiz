//! Clip Speed/Duration, Audio Gain, Audio Channels, Marker, Attributes, Find, and Export Frame dialogs.

use super::{StudioDialog, dialog_buttons};
use crate::{
    WizApp,
    studio_engine::{LabelColor, TimeInterpolation},
    theme::Tokens,
};
use eframe::egui;

pub(super) fn render_clip_marker_dialog(
    app: &mut WizApp,
    ctx: &egui::Context,
    _t: Tokens,
    dlg: &mut StudioDialog,
) -> bool {
    let title = match dlg {
        StudioDialog::SpeedDuration { .. } => "Clip Speed / Duration",
        StudioDialog::AudioGain { .. } => "Audio Gain",
        StudioDialog::AudioChannels { .. } => "Audio Channels",
        StudioDialog::EditMarker { .. } => "Marker",
        StudioDialog::PasteAttributes { .. } => "Paste Attributes",
        StudioDialog::RemoveAttributes { .. } => "Remove Attributes",
        StudioDialog::Find { .. } => "Find",
        StudioDialog::ExportFrame { .. } => "Export Frame",
        _ => "Dialog",
    };
    let mut keep = true;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .min_width(400.0)
        .show(ctx, |ui| match dlg {
            StudioDialog::SpeedDuration {
                speed_pct,
                reverse,
                maintain_pitch,
                ripple,
                interp,
            } => {
                ui.horizontal(|ui| {
                    ui.label("Speed:");
                    ui.add(
                        egui::DragValue::new(speed_pct)
                            .range(5.0..=1600.0)
                            .suffix(" %"),
                    );
                });
                ui.checkbox(reverse, "Reverse Speed");
                ui.checkbox(maintain_pitch, "Maintain Audio Pitch");
                ui.checkbox(ripple, "Ripple Edit, Shifting Trailing Clips");
                ui.separator();
                ui.label("Time Interpolation");
                for opt in TimeInterpolation::ALL {
                    ui.radio_value(interp, opt, opt.label());
                }
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    if let Some(id) = app.studio.primary_selected() {
                        let p = app.studio.props_mut(id);
                        p.speed_pct = *speed_pct;
                        p.reverse = *reverse;
                        p.maintain_pitch = *maintain_pitch;
                        p.time_interp = *interp;
                        app.studio
                            .record(format!("Speed/Duration ({speed_pct:.0}%)"));
                        app.project_dirty = true;
                        app.status = format!("Updated clip speed to {speed_pct:.0}%.");
                    }
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::AudioGain { mode, db } => {
                ui.radio_value(mode, 0, "Set Gain to (dB):");
                ui.radio_value(mode, 1, "Adjust Gain by (dB):");
                ui.radio_value(mode, 2, "Normalize Max Peak to (dB):");
                ui.radio_value(mode, 3, "Normalize All Peaks to (dB):");
                ui.add(
                    egui::DragValue::new(db)
                        .range(-60.0..=24.0)
                        .speed(0.5)
                        .suffix(" dB"),
                );
                ui.label("Peak Amplitude: -0.3 dB");
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    if let Some(id) = app.studio.primary_selected() {
                        let p = app.studio.props_mut(id);
                        let next_db = match *mode {
                            0 => *db,
                            1 => (p.gain_db + *db).clamp(-60.0, 24.0),
                            _ => *db,
                        };
                        p.gain_db = next_db;
                        app.studio.record(format!("Audio Gain ({next_db:.1} dB)"));
                        app.project_dirty = true;
                        app.status = format!("Set clip audio gain to {next_db:.1} dB.");
                    }
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::AudioChannels { channels } => {
                ui.label("Clip Channel Format:");
                egui::ComboBox::from_id_salt("nw-audio-ch")
                    .selected_text(match *channels {
                        1 => "Mono (1 ch)",
                        6 => "5.1 Surround (6 ch)",
                        _ => "Stereo (2 ch)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(channels, 1, "Mono (1 ch)");
                        ui.selectable_value(channels, 2, "Stereo (2 ch)");
                        ui.selectable_value(channels, 6, "5.1 Surround (6 ch)");
                    });
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    app.studio.data.seq.channels = *channels;
                    app.studio.record(format!("Audio Channels ({channels})"));
                    app.project_dirty = true;
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::EditMarker {
                name,
                comment,
                kind,
                duration_frames,
                color_idx,
            } => {
                ui.label("Name:");
                ui.text_edit_singleline(name);
                ui.label("Comment:");
                ui.text_edit_multiline(comment);
                ui.horizontal(|ui| {
                    ui.label("Duration (frames):");
                    ui.add(egui::DragValue::new(duration_frames).range(0..=10_000));
                });
                ui.horizontal_wrapped(|ui| {
                    for (i, lbl) in LabelColor::ALL.iter().take(8).enumerate() {
                        if ui.selectable_label(*color_idx == i, lbl.name()).clicked() {
                            *color_idx = i;
                        }
                    }
                });
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    let col = LabelColor::ALL[(*color_idx) % LabelColor::ALL.len()].color();
                    app.studio.add_marker(
                        app.dock.playhead_frame,
                        if name.trim().is_empty() {
                            "Marker".into()
                        } else {
                            name.trim().to_string()
                        },
                        comment.clone(),
                        kind,
                        col,
                        *duration_frames,
                    );
                    app.project_dirty = true;
                    app.status = format!("Added {kind} marker.");
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::PasteAttributes { mask } => {
                ui.checkbox(&mut mask.motion, "Motion");
                ui.checkbox(&mut mask.opacity, "Opacity");
                ui.checkbox(&mut mask.speed, "Time Remapping");
                ui.checkbox(&mut mask.color, "Color Grading");
                ui.checkbox(&mut mask.effects, "Video/Audio Effects");
                ui.checkbox(&mut mask.audio, "Audio Volume / Pan");
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    let n = app.studio.apply_paste_attributes(*mask);
                    app.project_dirty = n > 0;
                    app.status = format!("Pasted attributes onto {n} clip(s).");
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::RemoveAttributes { mask } => {
                ui.checkbox(&mut mask.motion, "Motion");
                ui.checkbox(&mut mask.opacity, "Opacity");
                ui.checkbox(&mut mask.speed, "Time Remapping");
                ui.checkbox(&mut mask.color, "Color Grading");
                ui.checkbox(&mut mask.effects, "Video/Audio Effects");
                ui.checkbox(&mut mask.audio, "Audio Volume / Pan");
                let (ok, cancel) = dialog_buttons(ui, "Remove");
                if ok {
                    let n = app.studio.apply_remove_attributes(*mask);
                    app.project_dirty = n > 0;
                    app.status = format!("Removed attributes from {n} clip(s).");
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::Find { query } => {
                ui.label("Search clips, bins, markers, and effects:");
                ui.text_edit_singleline(query);
                let (ok, cancel) = dialog_buttons(ui, "Find Next");
                if ok {
                    app.studio.find_query = query.clone();
                    let q = query.trim().to_ascii_lowercase();
                    if let Some(c) = app
                        .demo
                        .clips
                        .iter()
                        .find(|c| c.name.to_ascii_lowercase().contains(&q))
                    {
                        app.studio.data.selected_ids = vec![c.id];
                        app.demo.selected_clip_id = Some(c.id);
                        app.dock.playhead_frame = (c.start_s * 24.0) as i64;
                        app.status = format!("Found clip '{}'.", c.name);
                    } else {
                        app.status = format!("No match for '{query}'.");
                    }
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::ExportFrame { path, format } => {
                ui.label("Output Path:");
                ui.text_edit_singleline(path);
                ui.horizontal(|ui| {
                    for f in ["PNG", "JPEG", "TIFF", "BMP"] {
                        ui.radio_value(format, f, f);
                    }
                });
                let (ok, cancel) = dialog_buttons(ui, "Export");
                if ok {
                    app.status = format!("Queued frame export ({format}) -> {path}");
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            _ => keep = false,
        });
    keep
}
