//! Original stream disposition controls and their standalone plan review.
use crate::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    dispositions::{PATCH_FLAGS, Patch as DispositionPatch},
    mux::StreamKind,
    records::Asset,
};
use serde_json::json;

fn single_patch<'a>(
    asset: &Asset,
    patches: &'a [DispositionPatch],
) -> Option<&'a DispositionPatch> {
    let [patch] = patches else { return None };
    patch.validate().ok()?;
    asset
        .probe
        .streams
        .iter()
        .any(|stream| {
            stream.index == patch.stream
                && matches!(stream.kind, StreamKind::Audio | StreamKind::Subtitle)
        })
        .then_some(patch)
}

fn disposition_flags(ui: &mut egui::Ui, label: &str, selected: &mut Vec<String>) -> bool {
    let mut changed = false;
    ui.menu_button(label, |ui| {
        for &name in PATCH_FLAGS {
            let mut checked = selected.iter().any(|value| value == name);
            if ui.checkbox(&mut checked, name).changed() {
                if checked {
                    selected.push(name.into());
                } else {
                    selected.retain(|value| value != name);
                }
                changed = true;
            }
        }
    });
    if !selected.is_empty() {
        ui.label(selected.join(", "));
    }
    changed
}

pub(super) fn controls(
    ui: &mut egui::Ui,
    asset: &Asset,
    patches: &mut Vec<DispositionPatch>,
    ready: bool,
) -> (bool, bool) {
    let targets = asset
        .probe
        .streams
        .iter()
        .filter(|stream| matches!(stream.kind, StreamKind::Audio | StreamKind::Subtitle))
        .collect::<Vec<_>>();
    let Some(first) = targets.first() else {
        return (false, false);
    };
    let mut changed = false;
    let mut review = false;
    ui.collapsing("Disposition changes", |ui| {
        let mut deleted = None;
        for (index, patch) in patches.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("disposition-stream")
                        .selected_text(format!("Stream {}", patch.stream))
                        .show_ui(ui, |ui| {
                            for stream in &targets {
                                let label = format!("{} {:?}", stream.index, stream.kind);
                                changed |= ui
                                    .selectable_value(&mut patch.stream, stream.index, label)
                                    .changed();
                            }
                        });
                    changed |= ui
                        .checkbox(&mut patch.exclusive_default, "Only default of this type")
                        .changed();
                    changed |= ui
                        .checkbox(&mut patch.clear_all, "Clear all target flags")
                        .changed();
                    if ui.small_button("Remove change").clicked() {
                        deleted = Some(index);
                    }
                });
                if let Some(original) = targets.iter().find(|stream| stream.index == patch.stream) {
                    let flags = original
                        .dispositions
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>();
                    if flags.is_empty() {
                        ui.small("Current flags: none");
                    } else {
                        ui.small(format!("Current flags: {}", flags.join(", ")));
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    changed |= disposition_flags(ui, "Add flags", &mut patch.add);
                    changed |= disposition_flags(ui, "Remove flags", &mut patch.remove);
                });
            });
        }
        if let Some(index) = deleted {
            patches.remove(index);
            changed = true;
        }
        if ui
            .add_enabled(
                patches.len() < 256,
                egui::Button::new("Add disposition change"),
            )
            .clicked()
        {
            patches.push(DispositionPatch {
                stream: first.index,
                add: Vec::new(),
                remove: Vec::new(),
                clear_all: false,
                exclusive_default: false,
            });
            changed = true;
        }
        if single_patch(asset, patches).is_some() {
            review = ui
                .add_enabled(ready, egui::Button::new("Review disposition"))
                .clicked();
        }
    });
    (changed, review)
}

impl WizApp {
    pub(crate) fn review_disposition(&mut self, ctx: &egui::Context) {
        if !self.cleanup_actions_allowed(ctx)
            || !self.workspace_switch_allowed()
            || self.output.trim().is_empty()
        {
            return;
        }
        let Some(asset) = self.selected_asset() else {
            return;
        };
        let Some(patch) = single_patch(&asset, &self.intent.disposition_patches) else {
            return;
        };
        let params = json!({"asset_id":asset.id,"output":self.output,"patch":patch});
        self.changed();
        self.query(
            "disposition.patch",
            params,
            Action::Plan(self.generation),
            ctx,
        );
    }
}
