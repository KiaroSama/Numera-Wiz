//! Project, Sequence, Tracks, Generated Item, and System Compatibility dialogs.

use super::{StudioDialog, dialog_buttons};
use crate::{
    WizApp,
    studio_engine::bins_assets::{ProjectItem, TrackMeta},
    theme::Tokens,
};
use eframe::egui::{self, RichText};

pub(super) fn render_project_seq_dialog(
    app: &mut WizApp,
    ctx: &egui::Context,
    t: Tokens,
    dlg: &mut StudioDialog,
) -> bool {
    let title = match dlg {
        StudioDialog::NewProject { .. } => "New Project",
        StudioDialog::NewSequence { .. } => "New Sequence",
        StudioDialog::SequenceSettings { .. } => "Sequence Settings",
        StudioDialog::ProjectSettings { .. } => "Project Settings",
        StudioDialog::ProjectManager => "Project Manager",
        StudioDialog::AddTracks { .. } => "Add Tracks",
        StudioDialog::DeleteTracks { .. } => "Delete Tracks",
        StudioDialog::GeneratedItem { kind, .. } => kind.label(),
        StudioDialog::SystemReport => "System Compatibility Report",
        _ => "Studio",
    };
    let mut keep = true;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .min_width(480.0)
        .show(ctx, |ui| match dlg {
            StudioDialog::NewProject { name } => {
                ui.label("Project Name:");
                ui.text_edit_singleline(name);
                let (ok, cancel) = dialog_buttons(ui, "Create");
                if ok && !name.trim().is_empty() {
                    app.demo = crate::demo_project::DemoProjectState::default();
                    app.demo.title = name.trim().to_string();
                    app.studio.recent_projects.insert(0, format!("{}.nwproj", app.demo.title));
                    app.studio.recent_projects.truncate(8);
                    app.studio.record(format!("New Project: {}", app.demo.title));
                    app.project_dirty = false;
                    app.status = format!("Created project '{}'.", app.demo.title);
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::NewSequence {
                name,
                width,
                height,
                fps,
            } => {
                egui::Grid::new("nw-new-seq-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("Sequence Name");
                    ui.text_edit_singleline(name);
                    ui.end_row();
                    ui.label("Frame Width");
                    ui.add(egui::DragValue::new(width).range(320..=7680));
                    ui.end_row();
                    ui.label("Frame Height");
                    ui.add(egui::DragValue::new(height).range(240..=4320));
                    ui.end_row();
                    ui.label("Timebase (fps)");
                    egui::ComboBox::from_id_salt("nw-new-seq-fps")
                        .selected_text(format!("{fps:.3} fps"))
                        .show_ui(ui, |ui| {
                            for v in [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0] {
                                ui.selectable_value(fps, v, format!("{v:.3} fps"));
                            }
                        });
                    ui.end_row();
                });
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    let id = app.studio.alloc_id();
                    let label = if name.trim().is_empty() {
                        format!("Sequence {id}")
                    } else {
                        name.trim().to_string()
                    };
                    app.studio.data.seq.name = label.clone();
                    app.studio.data.seq.width = *width;
                    app.studio.data.seq.height = *height;
                    app.studio.data.seq.fps = *fps;
                    app.studio.data.project_items.push(ProjectItem {
                        id,
                        name: label.clone(),
                        bin: "Sequences".into(),
                        kind: "Sequence".into(),
                        label: crate::studio_engine::LabelColor::Forest,
                        duration_s: 0.0,
                        offline: false,
                    });
                    app.studio.record(format!("New Sequence: {label}"));
                    app.project_dirty = true;
                    app.status = format!("Created sequence '{label}' ({width}×{height} @ {fps:.3} fps).");
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::SequenceSettings { tab } => {
                ui.horizontal(|ui| {
                    for (idx, lbl) in [(0u8, "General"), (1, "Color Management"), (2, "VR Properties")] {
                        ui.selectable_value(tab, idx, lbl);
                    }
                });
                ui.separator();
                let seq = &mut app.studio.data.seq;
                match *tab {
                    0 => {
                        egui::Grid::new("nw-seq-set-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                            ui.label("Sequence Name");
                            ui.text_edit_singleline(&mut seq.name);
                            ui.end_row();
                            ui.label("Frame Size");
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(&mut seq.width).range(320..=7680));
                                ui.label("×");
                                ui.add(egui::DragValue::new(&mut seq.height).range(240..=4320));
                            });
                            ui.end_row();
                            ui.label("Timebase");
                            egui::ComboBox::from_id_salt("nw-seq-fps")
                                .selected_text(format!("{:.3} frames/second", seq.fps))
                                .show_ui(ui, |ui| {
                                    for v in [23.976, 24.0, 25.0, 29.97, 30.0, 60.0] {
                                        ui.selectable_value(&mut seq.fps, v, format!("{v:.3} frames/second"));
                                    }
                                });
                            ui.end_row();
                            ui.label("Audio Sample Rate");
                            egui::ComboBox::from_id_salt("nw-seq-sr")
                                .selected_text(format!("{} Hz", seq.sample_rate))
                                .show_ui(ui, |ui| {
                                    for sr in [44_100u32, 48_000, 96_000] {
                                        ui.selectable_value(&mut seq.sample_rate, sr, format!("{sr} Hz"));
                                    }
                                });
                            ui.end_row();
                            ui.label("Preview Codec");
                            ui.text_edit_singleline(&mut seq.preview_codec);
                            ui.end_row();
                        });
                        ui.checkbox(&mut seq.max_bit_depth, "Maximum Bit Depth");
                        ui.checkbox(&mut seq.max_render_quality, "Maximum Render Quality");
                        ui.checkbox(&mut seq.linear_color, "Composite in Linear Color");
                    }
                    1 => {
                        ui.label("Working Color Space:");
                        egui::ComboBox::from_id_salt("nw-seq-cs")
                            .selected_text(seq.color_space.as_str())
                            .show_ui(ui, |ui| {
                                for cs in ["Rec. 709", "Rec. 2100 HLG", "Rec. 2100 PQ", "sRGB"] {
                                    ui.selectable_value(&mut seq.color_space, cs.into(), cs);
                                }
                            });
                    }
                    _ => {
                        ui.label(RichText::new("Equirectangular VR projection disabled (standard 2D sequence).").color(t.text_dim));
                    }
                }
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    app.studio.record("Sequence Settings");
                    app.project_dirty = true;
                    app.status = "Updated sequence settings.".into();
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::ProjectSettings { tab } => {
                ui.horizontal(|ui| {
                    for (idx, lbl) in [(0u8, "General"), (1, "Scratch Disks"), (2, "Ingest Settings")] {
                        ui.selectable_value(tab, idx, lbl);
                    }
                });
                ui.separator();
                match *tab {
                    0 => {
                        ui.label(format!("Project: {}", app.demo.title));
                        ui.label("Renderer: Hardware-accelerated GPU (Vulkan / DirectX 12 / OpenGL fallback)");
                        ui.label("Timecode Display: 24 fps Non-Drop");
                    }
                    1 => {
                        ui.label("Cache / Scratch Directory:");
                        ui.text_edit_singleline(&mut app.prefs.cache_dir);
                        ui.label(RichText::new("Leave empty for app default. Never locks C:\\.").size(11.0).color(t.text_dim));
                    }
                    _ => {
                        ui.checkbox(&mut app.studio.proxies_enabled, "Create proxies on ingest");
                        ui.label(RichText::new("Imported media stays linked at original location.").size(11.0).color(t.text_dim));
                    }
                }
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok || cancel {
                    if ok {
                        app.apply_preferences(ctx);
                        app.status = "Updated project settings.".into();
                    }
                    keep = false;
                }
            }
            StudioDialog::ProjectManager => {
                ui.label(format!("Active clips on timeline: {}", app.demo.clips.len()));
                ui.label(format!("Project items in bins: {}", app.studio.data.project_items.len()));
                ui.label(format!("History steps recorded: {}", app.studio.history.entries().len()));
                let (ok, cancel) = dialog_buttons(ui, "Close");
                if ok || cancel {
                    keep = false;
                }
            }
            StudioDialog::AddTracks { video, audio } => {
                ui.horizontal(|ui| {
                    ui.label("Video Tracks:");
                    ui.add(egui::DragValue::new(video).range(0..=8));
                });
                ui.horizontal(|ui| {
                    ui.label("Audio Tracks:");
                    ui.add(egui::DragValue::new(audio).range(0..=8));
                });
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    for _ in 0..*video {
                        let idx = app.studio.data.tracks_video.len() + 1;
                        app.studio.data.tracks_video.push(TrackMeta {
                            name: format!("V{idx}"),
                            locked: false,
                            sync_lock: true,
                            muted_or_hidden: false,
                            solo: false,
                            gain_db: 0.0,
                            pan: 0.0,
                            automation: "Read",
                        });
                    }
                    for _ in 0..*audio {
                        let idx = app.studio.data.tracks_audio.len() + 1;
                        app.studio.data.tracks_audio.push(TrackMeta {
                            name: format!("A{idx}"),
                            locked: false,
                            sync_lock: true,
                            muted_or_hidden: false,
                            solo: false,
                            gain_db: 0.0,
                            pan: 0.0,
                            automation: "Read",
                        });
                    }
                    app.studio.record(format!("Add Tracks (+{video}V, +{audio}A)"));
                    app.project_dirty = true;
                    app.status = format!("Added {video} video and {audio} audio track(s).");
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::DeleteTracks {
                empty_video,
                empty_audio,
            } => {
                ui.checkbox(empty_video, "Delete empty video tracks (above V2)");
                ui.checkbox(empty_audio, "Delete empty audio tracks (above A2)");
                let (ok, cancel) = dialog_buttons(ui, "OK");
                if ok {
                    if *empty_video && app.studio.data.tracks_video.len() > 2 {
                        app.studio.data.tracks_video.truncate(2);
                    }
                    if *empty_audio && app.studio.data.tracks_audio.len() > 2 {
                        app.studio.data.tracks_audio.truncate(2);
                    }
                    app.studio.record("Delete Empty Tracks");
                    app.project_dirty = true;
                    app.status = "Removed empty tracks.".into();
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::GeneratedItem {
                kind,
                name,
                seconds,
            } => {
                ui.label("Name:");
                ui.text_edit_singleline(name);
                ui.horizontal(|ui| {
                    ui.label("Duration (s):");
                    ui.add(egui::DragValue::new(seconds).range(0.5..=600.0).speed(0.5));
                });
                let (ok, cancel) = dialog_buttons(ui, "Create");
                if ok {
                    let id = app.studio.alloc_id();
                    let final_name = if name.trim().is_empty() {
                        format!("{} {id}", kind.label())
                    } else {
                        name.trim().to_string()
                    };
                    app.studio.data.project_items.push(ProjectItem {
                        id,
                        name: final_name.clone(),
                        bin: if matches!(kind, crate::studio_engine::GeneratedItemKind::Bin | crate::studio_engine::GeneratedItemKind::SearchBin) {
                            "".into()
                        } else {
                            "Graphics".into()
                        },
                        kind: kind.label().into(),
                        label: crate::studio_engine::LabelColor::Lavender,
                        duration_s: *seconds,
                        offline: *kind == crate::studio_engine::GeneratedItemKind::OfflineFile,
                    });
                    app.studio.record(format!("New {}: {final_name}", kind.label()));
                    app.project_dirty = true;
                    app.status = format!("Created '{}' ({}).", final_name, kind.label());
                    keep = false;
                } else if cancel {
                    keep = false;
                }
            }
            StudioDialog::SystemReport => {
                ui.label("OS & Architecture: desktop native runtime");
                ui.label(format!("Active FFmpeg Path: {}", if app.prefs.ffmpeg_path.is_empty() { "Auto-detected" } else { &app.prefs.ffmpeg_path }));
                ui.label(format!("Active Theme Palette: {}", app.prefs.palette.label()));
                ui.label(format!("GPU Backend: {}", if cfg!(windows) { "wgpu (Vulkan / DX12)" } else { "OpenGL / Glow" }));
                let (ok, cancel) = dialog_buttons(ui, "Close");
                if ok || cancel {
                    keep = false;
                }
            }
            _ => keep = false,
        });
    keep
}
