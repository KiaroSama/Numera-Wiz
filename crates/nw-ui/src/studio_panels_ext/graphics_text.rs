//! Essential Graphics (Browse templates + Edit layers) and Text (Transcript / Captions / Graphics).

use crate::{
    WizApp,
    studio_engine::{
        GraphicsKind, GraphicsLayer,
        graphics_captions::{AlignAxis, CaptionSegment, export_captions_srt, export_captions_vtt},
    },
    theme::Tokens,
};
use eframe::egui::{self, RichText};

impl WizApp {
    pub(crate) fn render_ext_essential_graphics(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.horizontal(|ui| {
            if ui.small_button("+ Text").clicked() {
                let id = self.studio.alloc_id();
                self.studio
                    .data
                    .layers
                    .push(GraphicsLayer::new_default(id, GraphicsKind::Text));
                self.studio.data.selected_layer = Some(id);
                self.studio.record("New Text Layer");
                self.project_dirty = true;
            }
            if ui.small_button("+ Rect").clicked() {
                let id = self.studio.alloc_id();
                self.studio
                    .data
                    .layers
                    .push(GraphicsLayer::new_default(id, GraphicsKind::Rectangle));
                self.studio.data.selected_layer = Some(id);
                self.studio.record("New Rectangle Layer");
                self.project_dirty = true;
            }
            if ui.small_button("+ Ellipse").clicked() {
                let id = self.studio.alloc_id();
                self.studio
                    .data
                    .layers
                    .push(GraphicsLayer::new_default(id, GraphicsKind::Ellipse));
                self.studio.data.selected_layer = Some(id);
                self.studio.record("New Ellipse Layer");
                self.project_dirty = true;
            }
        });
        ui.separator();
        let mut del_idx = None;
        for (i, lyr) in self.studio.data.layers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut lyr.visible, "");
                let sel = self.studio.data.selected_layer == Some(lyr.id);
                if ui.selectable_label(sel, &lyr.name).clicked() {
                    self.studio.data.selected_layer = Some(lyr.id);
                }
                if ui.small_button("×").clicked() {
                    del_idx = Some(i);
                }
            });
        }
        if let Some(i) = del_idx {
            self.studio.data.layers.remove(i);
            self.studio.record("Delete Graphics Layer");
            self.project_dirty = true;
        }
        if let Some(sel_id) = self.studio.data.selected_layer {
            if let Some(lyr) = self.studio.data.layers.iter_mut().find(|l| l.id == sel_id) {
                ui.separator();
                if matches!(lyr.kind, GraphicsKind::Text | GraphicsKind::VerticalText) {
                    ui.label("Text:");
                    ui.text_edit_singleline(&mut lyr.text);
                    ui.add(egui::Slider::new(&mut lyr.font_size, 10.0..=96.0).text("Size"));
                }
                ui.add(egui::Slider::new(&mut lyr.x, 0.0..=1.0).text("X"));
                ui.add(egui::Slider::new(&mut lyr.y, 0.0..=1.0).text("Y"));
                ui.horizontal_wrapped(|ui| {
                    for (ax, lbl) in [
                        (AlignAxis::Left, "L"),
                        (AlignAxis::CenterH, "CH"),
                        (AlignAxis::Right, "R"),
                        (AlignAxis::Top, "T"),
                        (AlignAxis::CenterV, "CV"),
                        (AlignAxis::Bottom, "B"),
                    ] {
                        if ui.small_button(lbl).clicked() {
                            lyr.align_to_frame(ax);
                            self.project_dirty = true;
                        }
                    }
                });
            }
        } else if self.studio.data.layers.is_empty() {
            ui.label(
                RichText::new("Add a Text or Shape layer above to overlay on the Program monitor.")
                    .size(11.5)
                    .color(t.text_dim),
            );
        }
    }

    pub(crate) fn render_ext_text_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.horizontal(|ui| {
            if ui.small_button("+ Caption at Playhead").clicked() {
                let id = self.studio.alloc_id();
                let start = self.dock.playhead_frame;
                self.studio.data.captions.push(CaptionSegment {
                    id,
                    start_frame: start,
                    end_frame: start + 72,
                    text: "New caption line".into(),
                    speaker: "Speaker 1".into(),
                });
                self.studio.record("Add Caption");
                self.project_dirty = true;
            }
            if ui.small_button("Transcript → Captions").clicked() {
                let cues = self.studio.data.transcript.clone();
                for cue in cues {
                    let id = self.studio.alloc_id();
                    self.studio.data.captions.push(CaptionSegment {
                        id,
                        start_frame: cue.start_frame,
                        end_frame: cue.end_frame,
                        text: cue.text,
                        speaker: cue.speaker,
                    });
                }
                self.studio.record("Create Captions from Transcript");
                self.project_dirty = true;
            }
            if ui.small_button("Copy SRT").clicked() {
                let srt = export_captions_srt(&self.studio.data.captions, self.studio.data.seq.fps);
                ui.ctx().copy_text(srt);
                self.status = "Copied captions as SRT.".into();
            }
            if ui.small_button("Copy VTT").clicked() {
                let vtt = export_captions_vtt(&self.studio.data.captions, self.studio.data.seq.fps);
                ui.ctx().copy_text(vtt);
                self.status = "Copied captions as WebVTT.".into();
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if !self.studio.data.captions.is_empty() {
                ui.label(RichText::new("Captions").strong());
                let mut del = None;
                for (i, c) in self.studio.data.captions.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        if ui
                            .small_button(crate::demo_project::format_timecode_24(c.start_frame))
                            .clicked()
                        {
                            self.dock.playhead_frame = c.start_frame;
                        }
                        ui.text_edit_singleline(&mut c.text);
                        if ui.small_button("×").clicked() {
                            del = Some(i);
                        }
                    });
                }
                if let Some(i) = del {
                    self.studio.data.captions.remove(i);
                    self.studio.record("Delete Caption");
                }
                ui.separator();
            }
            ui.label(RichText::new("Transcript").strong());
            for cue in &self.studio.data.transcript {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(crate::demo_project::format_timecode_24(cue.start_frame))
                        .clicked()
                    {
                        self.dock.playhead_frame = cue.start_frame;
                    }
                    ui.label(
                        RichText::new(format!("{}: {}", cue.speaker, cue.text))
                            .size(11.5)
                            .color(t.text),
                    );
                });
            }
        });
    }
}
