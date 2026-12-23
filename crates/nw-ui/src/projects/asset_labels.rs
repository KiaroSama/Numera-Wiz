//! Shared desktop and browser controls for project-local color labels.
use super::*;
use nw_domain::projects::asset_labels::{self as model, LabelId};

impl WizApp {
    pub(super) fn project_bin_item_label(&mut self, ui: &mut egui::Ui, item: &ProjectItemSummary) {
        if !model::supported_kind(&item.kind) {
            return;
        }
        if let Some(label_id) = label_menu(ui, "Project label", item.label_id, self.project_ready())
        {
            self.update_project_labels(vec![item.id.clone()], label_id, ui.ctx());
        }
    }

    pub(super) fn project_selected_clip_labels(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(ids) = self.project_clip_targets(false) else {
            if let Some(label) = group.clip_label {
                ui.label(format!("Timeline clip label: {}", label.name()));
            }
            return;
        };
        let (title, current) = if ids.len() == 1 {
            let current = if ids.first().map(String::as_str) == group.view.clip.as_deref() {
                group.clip_label
            } else {
                group
                    .viewport
                    .items
                    .iter()
                    .find(|row| row.id.as_str() == ids[0])
                    .and_then(|row| row.label_id)
            };
            ("Timeline clip label", current)
        } else {
            ("Label selected timeline clips", None)
        };
        if let Some(label_id) = label_menu(ui, title, current, true) {
            match ids
                .into_iter()
                .map(nw_domain::projects::EntityId::parse)
                .collect::<nw_domain::Result<_>>()
            {
                Ok(ids) => self.update_project_labels(ids, label_id, ui.ctx()),
                Err(error) => self.error = Some(error.message),
            }
        }
    }

    pub(super) fn update_project_labels(
        &mut self,
        target_ids: Vec<nw_domain::projects::EntityId>,
        label_id: LabelId,
        ctx: &egui::Context,
    ) {
        let input = model::UpdateInput {
            target_ids,
            label_id,
        };
        match input.validate() {
            Ok(()) => self.mutate_project(model::UPDATE, json!(input), ctx),
            Err(error) => self.error = Some(error.message),
        }
    }
}

fn label_menu(
    ui: &mut egui::Ui,
    title: &str,
    current: Option<LabelId>,
    ready: bool,
) -> Option<LabelId> {
    let title = current.map_or_else(
        || title.to_owned(),
        |label| format!("{title}: {}", label.name()),
    );
    ui.add_enabled_ui(ready, |ui| {
        ui.menu_button(title, |ui| {
            for id in LabelId::ALL {
                let selected = current == Some(*id) || (current.is_none() && *id == LabelId::None);
                if ui.selectable_label(selected, id.name()).clicked() {
                    ui.close();
                    return Some(*id);
                }
            }
            None
        })
        .inner
        .flatten()
    })
    .inner
}

pub(super) fn clip_color(label: LabelId) -> egui::Color32 {
    let [red, green, blue] = match label {
        LabelId::None => [66, 86, 115],
        LabelId::Violet => [134, 83, 192],
        LabelId::Iris => [101, 105, 207],
        LabelId::Caribbean => [37, 154, 153],
        LabelId::Lavender => [173, 130, 219],
        LabelId::Cerulean => [40, 139, 184],
        LabelId::Forest => [48, 113, 71],
        LabelId::Rose => [209, 113, 140],
        LabelId::Mango => [219, 136, 44],
        LabelId::Purple => [112, 62, 153],
        LabelId::Blue => [45, 99, 197],
        LabelId::Teal => [38, 121, 127],
        LabelId::Magenta => [170, 61, 143],
        LabelId::Tan => [163, 132, 93],
        LabelId::Green => [66, 147, 68],
        LabelId::Brown => [116, 79, 56],
        LabelId::Yellow => [187, 157, 41],
    };
    egui::Color32::from_rgb(red, green, blue)
}
