//! Visual interactive Keyboard Shortcuts dialog with color-coded ANSI keycaps and searchable command table.

use crate::theme::Tokens;
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke};

const SHORTCUT_TABLE: &[(&str, &str, &str)] = &[
    ("File", "New Project…", "Ctrl+Alt+N"),
    ("File", "New Sequence…", "Ctrl+N"),
    ("File", "New Bin", "Ctrl+B"),
    ("File", "Import Media…", "Ctrl+I"),
    ("File", "Export Media…", "Ctrl+M"),
    ("Edit", "Undo", "Ctrl+Z"),
    ("Edit", "Redo", "Ctrl+Shift+Z"),
    ("Edit", "Cut / Copy / Paste", "Ctrl+X / C / V"),
    ("Edit", "Paste Attributes…", "Ctrl+Alt+V"),
    ("Edit", "Ripple Delete", "Shift+Delete"),
    ("Edit", "Select All", "Ctrl+A"),
    ("Edit", "Find…", "Ctrl+F"),
    ("Edit", "Keyboard Shortcuts…", "Ctrl+Alt+K"),
    ("Edit", "Preferences…", "Ctrl+,"),
    ("Clip", "Speed / Duration…", "Ctrl+R"),
    ("Clip", "Audio Gain…", "G"),
    ("Clip", "Enable / Disable", "Shift+E"),
    ("Clip", "Link / Group", "Ctrl+L / Ctrl+G"),
    ("Sequence", "Add Edit at Playhead", "Ctrl+K"),
    ("Sequence", "Add Edit to All Tracks", "Ctrl+Shift+K"),
    ("Sequence", "Apply Video Transition", "Ctrl+D"),
    ("Sequence", "Lift / Extract", "; / '"),
    ("Sequence", "Snap in Timeline", "S"),
    ("Markers", "Mark In / Out", "I / O"),
    ("Markers", "Add Marker", "M"),
    ("Markers", "Next / Prev Marker", "Shift+M / Ctrl+Shift+M"),
    ("Graphics", "New Text Layer", "Ctrl+T"),
    ("Tools", "Selection / Track Select", "V / A"),
    ("Tools", "Ripple / Rolling / Rate", "B / N / R"),
    ("Tools", "Razor / Slip / Slide", "C / Y / U"),
    ("Tools", "Hand / Zoom", "H / Z"),
    ("Playback", "Play / Stop / Shuttle", "Space / J / K / L"),
];

pub(super) fn render_shortcuts_dialog(
    ctx: &egui::Context,
    t: Tokens,
    search: &mut String,
    selected_key: &mut String,
    preset: &mut String,
) -> bool {
    let mut open = true;
    egui::Window::new("Keyboard Shortcuts")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([920.0, 560.0])
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Preset:");
                egui::ComboBox::from_id_salt("nw-sc-preset")
                    .selected_text(preset.as_str())
                    .show_ui(ui, |ui| {
                        for p in ["Numera Wiz Default", "Classic Studio", "Custom"] {
                            ui.selectable_value(preset, p.into(), p);
                        }
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new("EN + FA physical keys supported")
                            .size(11.0)
                            .color(t.text_dim),
                    );
                });
            });
            ui.add_space(6.0);
            let purple = Color32::from_rgb(0x6b, 0x4f, 0xbb);
            let green = Color32::from_rgb(0x2d, 0x8a, 0x68);
            let rows: &[&[(&str, &str, bool)]] = &[
                &[
                    ("Q", "RipPrev", false),
                    ("W", "RipNext", false),
                    ("E", "Extend", false),
                    ("R", "Rate", false),
                    ("T", "Type", false),
                    ("Y", "Slip", false),
                    ("U", "Slide", false),
                    ("I", "In", false),
                    ("O", "Out", false),
                    ("P", "Pen", false),
                ],
                &[
                    ("A", "TrackSel", false),
                    ("S", "Snap", false),
                    ("D", "Trans", false),
                    ("F", "Match", false),
                    ("G", "Gain", false),
                    ("H", "Hand", false),
                    ("J", "Shut-", false),
                    ("K", "Stop", false),
                    ("L", "Shut+", false),
                    (";", "Lift", false),
                ],
                &[
                    ("Z", "Zoom", false),
                    ("X", "MarkClip", false),
                    ("C", "Razor", false),
                    ("V", "Select", false),
                    ("B", "Ripple", false),
                    ("N", "Roll", false),
                    ("M", "Marker", false),
                    (",", "Insert", false),
                    (".", "Over", false),
                    ("Space", "Play/Stop", true),
                ],
            ];
            for row in rows {
                ui.horizontal(|ui| {
                    for (k, lbl, wide) in *row {
                        let w = if *wide { 130.0 } else { 78.0 };
                        let fill = if *wide { green } else { purple };
                        let active = selected_key == k;
                        let (r, resp) =
                            ui.allocate_exact_size(egui::vec2(w, 34.0), egui::Sense::click());
                        ui.painter().rect_filled(r, CornerRadius::same(4), fill);
                        ui.painter().rect_stroke(
                            r,
                            CornerRadius::same(4),
                            Stroke::new(
                                if active { 2.0 } else { 1.0 },
                                if active {
                                    Color32::WHITE
                                } else {
                                    Color32::from_white_alpha(60)
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            r.min + egui::vec2(6.0, 4.0),
                            egui::Align2::LEFT_TOP,
                            *k,
                            egui::FontId::proportional(11.0),
                            Color32::WHITE,
                        );
                        ui.painter().text(
                            r.min + egui::vec2(6.0, 18.0),
                            egui::Align2::LEFT_TOP,
                            *lbl,
                            egui::FontId::proportional(9.5),
                            Color32::from_white_alpha(220),
                        );
                        if resp.clicked() {
                            *selected_key = (*k).into();
                        }
                    }
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Search:");
                ui.text_edit_singleline(search);
            });
            ui.separator();
            let q = search.trim().to_ascii_lowercase();
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    for (cat, cmd, sc) in SHORTCUT_TABLE {
                        if !q.is_empty()
                            && !cmd.to_ascii_lowercase().contains(&q)
                            && !sc.to_ascii_lowercase().contains(&q)
                            && !cat.to_ascii_lowercase().contains(&q)
                        {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(*cat).size(11.0).color(t.text_dim));
                            ui.label(*cmd);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(*sc)
                                            .color(Color32::from_rgb(0x40, 0x96, 0xf3)),
                                    );
                                },
                            );
                        });
                    }
                });
        });
    open
}
