//! The append review shares the ordinary plan and execution controls.
use super::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    commands,
    mux::StreamKind,
    records::Asset,
    track_append::{
        Addition, AppendInput, Conversion, MAX_ADDED_INPUTS, MAX_ADDED_TRACKS, Metadata, Removal,
        ReplaceInput, Selection, avc_mp4_source_timescale,
    },
};
use std::{collections::BTreeSet, path::Path};

#[derive(Default)]
pub(super) struct TrackAppendUi {
    sources: Vec<String>,
    explicit: String,
    remove: BTreeSet<u32>,
    strip_global: bool,
}

impl TrackAppendUi {
    fn removal_controls(&mut self, ui: &mut egui::Ui, primary: &Asset) -> bool {
        let mut changed = false;
        ui.collapsing("Remove original tracks", |ui| {
            for track in primary
                .probe
                .streams
                .iter()
                .filter(|track| matches!(track.kind, StreamKind::Audio | StreamKind::Subtitle))
            {
                let mut selected = self.remove.contains(&track.index);
                let label = format!("Remove {:?} stream {}", track.kind, track.index);
                let enabled = selected || self.remove.len() < MAX_ADDED_TRACKS;
                if ui
                    .add_enabled(enabled, egui::Checkbox::new(&mut selected, label))
                    .changed()
                {
                    if selected {
                        self.remove.insert(track.index);
                    } else {
                        self.remove.remove(&track.index);
                    }
                    changed = true;
                }
            }
        });
        changed
            | ui.checkbox(&mut self.strip_global, "Strip global metadata")
                .changed()
    }
}

impl WizApp {
    pub(super) fn track_append_panel(&mut self, ui: &mut egui::Ui, primary: &Asset) {
        let Some(profile) = AppendProfile::for_source(primary) else {
            return;
        };
        let idle = self.request_idle();
        let mut changed = false;
        let mut review = false;
        let is_avc = profile == AppendProfile::AvcMp4;
        let title = if is_avc {
            "Append AAC audio"
        } else {
            "Add or replace audio and subtitles"
        };
        ui.collapsing(title, |ui| {
            ui.add_enabled_ui(idle, |ui| {
                if !is_avc {
                    changed |= self.track_append.removal_controls(ui, primary);
                    ui.label("Choose registered sources in the order they should be appended.");
                } else {
                    ui.label("Choose one registered AAC-LC M4A source and a new .mp4 output.");
                }
                egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                    for asset in self.assets.iter().filter(|asset| {
                        asset.id != primary.id && (!is_avc || asset.stream_count == 1)
                    }) {
                        let order = self.track_append.sources.iter().position(|id| id == &asset.id);
                        let mut selected = order.is_some();
                        let label = order.map_or_else(|| asset.display_name.clone(), |index| format!("{}. {}", index + 1, asset.display_name));
                        if ui.add_enabled(selected || self.track_append.sources.len() < profile.max_inputs(),
                            egui::Checkbox::new(&mut selected, label)).changed() {
                            if let Some(index) = order {
                                self.track_append.sources.remove(index);
                            } else {
                                self.track_append.sources.push(asset.id.clone());
                            }
                            changed = true;
                        }
                    }
                });
                ui.collapsing("Explicit track selectors", |ui| {
                    ui.label("Paste an additions array to select individual streams and set their tags. Leave it empty to use the checked sources.");
                    changed |= ui.add(egui::TextEdit::multiline(&mut self.track_append.explicit).code_editor().desired_rows(4)).changed();
                });
                review = ui.add_enabled(
                    !self.output.trim().is_empty()
                      && (!self.track_append.sources.is_empty() || !self.track_append.explicit.trim().is_empty()
                          || !self.track_append.remove.is_empty() || self.track_append.strip_global),
                    egui::Button::new("Review track changes"),
                ).clicked();
            });
        });
        if changed || review {
            self.changed();
        }
        if !review {
            return;
        }
        self.prepare_track_changes(primary, ui.ctx());
    }

    fn prepare_track_changes(&mut self, primary: &Asset, ctx: &egui::Context) {
        let Some(profile) = AppendProfile::for_source(primary) else {
            return;
        };
        let additions: Vec<Addition> = if self.track_append.explicit.trim().is_empty() {
            self.track_append
                .sources
                .iter()
                .map(|asset| Addition {
                    asset_id: asset.clone(),
                    selector: Selection::All {},
                })
                .collect()
        } else {
            match commands::decode_json(self.track_append.explicit.as_bytes())
                .and_then(commands::parse)
            {
                Ok(additions) => additions,
                Err(error) => {
                    self.error = Some(error.message);
                    return;
                }
            }
        };
        if profile == AppendProfile::AvcMp4
            && (additions.len() != 1
                || !Path::new(&self.output)
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| value.eq_ignore_ascii_case("mp4")))
        {
            self.error = Some("Choose one registered M4A source and a new .mp4 output".into());
            return;
        }
        let (command, params) = if profile == AppendProfile::AvcMp4
            || (self.track_append.remove.is_empty() && !self.track_append.strip_global)
        {
            (
                "streams.add",
                serde_json::json!(AppendInput {
                    target: primary.id.clone(),
                    additions,
                    output: self.output.clone(),
                    conversion: Conversion::Forbid,
                }),
            )
        } else {
            (
                "streams.replace",
                serde_json::json!(ReplaceInput {
                    target: primary.id.clone(),
                    additions,
                    remove: self
                        .track_append
                        .remove
                        .iter()
                        .map(|index| Removal::OriginalIndex { index: *index })
                        .collect(),
                    metadata: if self.track_append.strip_global {
                        Metadata::StripGlobal
                    } else {
                        Metadata::Preserve
                    },
                    output: self.output.clone(),
                    conversion: Conversion::Forbid,
                }),
            )
        };
        self.query(command, params, Action::Plan(self.generation), ctx);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AppendProfile {
    Matroska,
    AvcMp4,
}

impl AppendProfile {
    fn for_source(primary: &Asset) -> Option<Self> {
        if primary
            .probe
            .format
            .split(',')
            .any(|format| format == "matroska")
        {
            Some(Self::Matroska)
        } else if avc_mp4_source_timescale(primary).is_ok() {
            Some(Self::AvcMp4)
        } else {
            None
        }
    }

    fn max_inputs(self) -> usize {
        match self {
            Self::Matroska => MAX_ADDED_INPUTS,
            Self::AvcMp4 => 1,
        }
    }
}

#[cfg(test)]
pub(super) fn exercise_avc_append_form(app: &mut WizApp, ctx: &egui::Context, mut primary: Asset) {
    use std::collections::BTreeMap;

    primary.identity.path = "/controller-unit/picture.mp4".into();
    primary.probe.format = "mov".into();
    primary.probe.global_tags = BTreeMap::from([
        ("major_brand".into(), "isom".into()),
        ("minor_version".into(), "512".into()),
        ("compatible_brands".into(), "isomiso2avc1mp41".into()),
    ]);
    primary.probe.streams = vec![nw_domain::mux::Stream {
        index: 0,
        kind: StreamKind::Video,
        codec: "h264".into(),
        tags: BTreeMap::from([("language".into(), "und".into())]),
        dispositions: BTreeSet::from(["default".into()]),
    }];
    primary.probe.stream_details.insert(
        0,
        serde_json::json!({
            "id":"0x1","profile":"High","codec_tag_string":"avc1","pix_fmt":"yuv420p",
            "is_avc":"true","nal_length_size":"4","time_base":"1/30000"
        }),
    );
    app.select_asset(&primary, ctx);
    app.track_append.sources = vec!["registered-aac".into()];
    app.output = "/controller-unit/rejected.m4v".into();
    app.prepare_track_changes(&primary, ctx);
    assert!(
        app.error
            .as_deref()
            .is_some_and(|message| message.contains(".mp4"))
    );
    assert!(app.request_idle());

    let mut extra_track = primary.probe.streams[0].clone();
    extra_track.index = 1;
    extra_track.kind = StreamKind::Audio;
    extra_track.codec = "aac".into();
    let mut with_audio = primary.clone();
    with_audio.probe.streams.push(extra_track);
    assert!(AppendProfile::for_source(&with_audio).is_none());

    app.output = "/controller-unit/with-sound.mp4".into();
    app.prepare_track_changes(&primary, ctx);
}
