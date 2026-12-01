//! Review a source-clock packet interval through the shared copy plan.
use super::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    mux::StreamKind,
    packet_cut::{
        AccuratePicture, ChapterPolicy, CutInput, CutStrategy, SplitInput, SplitOutput,
        SplitRemoval,
    },
    records::Asset,
    time::{Rational, TimeRange},
    video_retime::AudioPolicy,
};

pub(super) struct CutForm {
    start: String,
    end: String,
    parts: Vec<SplitFields>,
    cut_strategy: CutStrategy,
    accurate_stream: Option<u32>,
    drop_other_streams: bool,
    remove_intervals: bool,
    removal_start: String,
    removal_end: String,
    removal_ranges: String,
    removal_destinations: String,
}

#[derive(Default)]
struct SplitFields {
    start: String,
    end: String,
    output: String,
}

impl Default for CutForm {
    fn default() -> Self {
        Self {
            start: "0".into(),
            end: "1".into(),
            cut_strategy: CutStrategy::Copy,
            accurate_stream: None,
            drop_other_streams: false,
            remove_intervals: false,
            removal_start: "0".into(),
            removal_end: "2".into(),
            removal_ranges: String::new(),
            removal_destinations: String::new(),
            parts: vec![
                SplitFields {
                    start: "0".into(),
                    end: "1".into(),
                    ..Default::default()
                },
                SplitFields {
                    start: "1".into(),
                    end: "2".into(),
                    ..Default::default()
                },
            ],
        }
    }
}

fn seconds(text: &str) -> Result<Rational, String> {
    let text = text.trim();
    let (num, den) = text.split_once('/').unwrap_or((text, "1"));
    Rational::new(
        num.parse()
            .map_err(|_| "Use an integer or fraction for the packet-cut time")?,
        den.parse()
            .map_err(|_| "Use a positive denominator for the packet-cut time")?,
    )
    .map_err(|error| error.message)
}

impl CutForm {
    fn split_input(&self, source: &Asset) -> Result<SplitInput, String> {
        let mut input = SplitInput {
            asset_id: source.id.clone(),
            outputs: Vec::new(),
            removed_ranges: None,
            chapters: ChapterPolicy::Drop,
        };
        if self.remove_intervals {
            let ranges = self
                .removal_ranges
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| {
                    let (start, end) = line
                        .split_once(',')
                        .ok_or("Enter each removal as start, end")?;
                    Ok::<_, String>(TimeRange {
                        start: seconds(start)?,
                        end: seconds(end)?,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            input.removed_ranges = Some(SplitRemoval {
                window: TimeRange {
                    start: seconds(&self.removal_start)?,
                    end: seconds(&self.removal_end)?,
                },
                ranges,
                destinations: self
                    .removal_destinations
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect(),
            });
        } else {
            input.outputs = self
                .parts
                .iter()
                .map(|part| {
                    Ok::<_, String>(SplitOutput {
                        output: part.output.trim().to_owned(),
                        range: TimeRange {
                            start: seconds(&part.start)?,
                            end: seconds(&part.end)?,
                        },
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
        }
        input.resolve().map_err(|error| error.message)
    }
}

impl WizApp {
    fn packet_split_panel(&mut self, ui: &mut egui::Ui, source: &Asset, idle: bool) {
        let mut review = false;
        let mut changed = false;
        ui.collapsing("Split into separate packet-copy files", |ui| {
            ui.add_enabled_ui(idle, |ui| {
                ui.small("Enter source times as integers or fractions. Each retained start must be an original keyframe. Chapters are dropped.");
                changed |= ui.checkbox(&mut self.packet_cut.remove_intervals, "Enter intervals to remove").changed();
                if self.packet_cut.remove_intervals {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Window start");
                        changed |= ui.add(egui::TextEdit::singleline(&mut self.packet_cut.removal_start).desired_width(64.0)).changed();
                        ui.label("Window end");
                        changed |= ui.add(egui::TextEdit::singleline(&mut self.packet_cut.removal_end).desired_width(64.0)).changed();
                    });
                    ui.label("Intervals to remove (start, end on each line)");
                    changed |= ui.add(egui::TextEdit::multiline(&mut self.packet_cut.removal_ranges).desired_rows(3).char_limit(4096)).changed();
                    ui.label("Retained .mkv destinations (one per line, in source order)");
                    changed |= ui.add(egui::TextEdit::multiline(&mut self.packet_cut.removal_destinations).desired_rows(3).char_limit(32768)).changed();
                    review = ui.add_enabled(!self.packet_cut.removal_ranges.trim().is_empty() && !self.packet_cut.removal_destinations.trim().is_empty(),
                        egui::Button::new("Review packet split")).clicked();
                    return;
                }
                let mut remove = None;
                let removable = self.packet_cut.parts.len() > 2;
                for (index, part) in self.packet_cut.parts.iter_mut().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Start");
                            changed |= ui.add(egui::TextEdit::singleline(&mut part.start).desired_width(64.0)).changed();
                            ui.label("End (exclusive)");
                            changed |= ui.add(egui::TextEdit::singleline(&mut part.end).desired_width(64.0)).changed();
                            ui.label("Output .mkv");
                            changed |= ui.text_edit_singleline(&mut part.output).changed();
                            if ui.add_enabled(removable, egui::Button::new("Remove")).clicked() {
                                remove = Some(index);
                            }
                        });
                    });
                }
                if let Some(index) = remove {
                    self.packet_cut.parts.remove(index);
                    changed = true;
                }
                if ui.add_enabled(self.packet_cut.parts.len() < 16, egui::Button::new("Add part")).clicked() {
                    let start = self.packet_cut.parts.last().map_or(String::new(), |part| part.end.clone());
                    self.packet_cut.parts.push(SplitFields { start, ..Default::default() });
                    changed = true;
                }
                review = ui.add_enabled(self.packet_cut.parts.iter().all(|part| !part.output.trim().is_empty()),
                    egui::Button::new("Review packet split")).clicked();
            });
        });
        if changed {
            self.invalidate_packet_split();
        }
        if review {
            match self.packet_cut.split_input(source) {
                Ok(input) => self.review_packet_split(input, ui.ctx()),
                Err(error) => self.error = Some(error),
            }
        }
    }

    pub(super) fn packet_cut_panel(&mut self, ui: &mut egui::Ui, source: &Asset) {
        if !source
            .probe
            .format
            .split(',')
            .any(|format| format == "matroska")
        {
            return;
        }
        let idle = self.request_idle();
        let mut changed = false;
        let mut review = false;
        let pictures: Vec<_> = source
            .probe
            .streams
            .iter()
            .filter(|stream| {
                stream.kind == StreamKind::Video
                    && !stream.attached_picture()
                    && stream.codec == "ffv1"
            })
            .map(|stream| stream.index)
            .collect();
        if pictures.is_empty() {
            self.packet_cut.cut_strategy = CutStrategy::Copy;
        } else if self
            .packet_cut
            .accurate_stream
            .is_none_or(|index| !pictures.contains(&index))
        {
            self.packet_cut.accurate_stream = pictures.first().copied();
        }
        ui.collapsing("Cut a Matroska source", |ui| {
            ui.add_enabled_ui(idle, |ui| {
                if !pictures.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        changed |= ui.radio_value(&mut self.packet_cut.cut_strategy, CutStrategy::Copy, "Packet copy").changed();
                        changed |= ui.radio_value(&mut self.packet_cut.cut_strategy, CutStrategy::Accurate, "Accurate FFV1 picture").changed();
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Original start (seconds)");
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.packet_cut.start).desired_width(74.0)).changed();
                    ui.label("End (exclusive)");
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.packet_cut.end).desired_width(74.0)).changed();
                });
                let accurate = self.packet_cut.cut_strategy == CutStrategy::Accurate;
                if accurate {
                    ui.small("Choose the original frame time as the start. The clip can contain up to 64 decoded frames.");
                    egui::ComboBox::from_id_salt("accurate-cut-picture")
                        .selected_text(format!("Picture {}", self.packet_cut.accurate_stream.unwrap_or_default()))
                        .show_ui(ui, |ui| {
                            for index in pictures.iter().copied() {
                                changed |= ui.selectable_value(&mut self.packet_cut.accurate_stream, Some(index), format!("Picture {index}")).changed();
                            }
                        });
                    changed |= ui.checkbox(&mut self.packet_cut.drop_other_streams, "Drop audio, subtitles, attachments and chapters").changed();
                } else {
                    ui.small("Use integers or fractions and choose an original keyframe for the start. This command drops chapters.");
                }
                review = ui.add_enabled(
                    !self.output.trim().is_empty() && (!accurate || self.packet_cut.drop_other_streams),
                    egui::Button::new(if accurate { "Review accurate cut" } else { "Review packet cut" }),
                ).clicked();
            });
        });
        if changed || review {
            self.changed();
        }
        self.packet_split_panel(ui, source, idle);
        if !review {
            return;
        }
        let cut = (|| {
            let strategy = self.packet_cut.cut_strategy;
            let cut = CutInput {
                asset_id: source.id.clone(),
                output: self.output.clone(),
                range: TimeRange {
                    start: seconds(&self.packet_cut.start)?,
                    end: seconds(&self.packet_cut.end)?,
                },
                chapters: ChapterPolicy::Drop,
                strategy,
                picture: if strategy == CutStrategy::Accurate {
                    self.packet_cut
                        .accurate_stream
                        .map(|stream_index| AccuratePicture {
                            stream_index,
                            audio: AudioPolicy::Drop,
                        })
                } else {
                    None
                },
            };
            cut.picture_retime().map_err(|error| error.message)?;
            Ok::<_, String>(cut)
        })();
        match cut {
            Ok(cut) => self.query(
                "media.cut",
                serde_json::json!(cut),
                Action::Plan(self.generation),
                ui.ctx(),
            ),
            Err(error) => self.error = Some(error),
        }
    }
}
