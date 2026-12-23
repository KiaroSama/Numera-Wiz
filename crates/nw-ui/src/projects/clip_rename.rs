//! Edit only the single inspected clip at its captured project revision.
use super::*;
use nw_domain::projects::{EntityId, clip_rename as model, label};

pub(super) struct Draft {
    project: String,
    revision: String,
    clip: String,
    pub(super) name: String,
}

impl Draft {
    pub(super) fn new(group: &Group, clip: &str, name: String) -> Self {
        Self {
            project: group.key.project.clone(),
            revision: group.key.revision.clone(),
            clip: clip.into(),
            name,
        }
    }

    fn matches(&self, group: &Group, clip: &str) -> bool {
        self.project == group.key.project
            && self.revision == group.key.revision
            && self.clip == clip
    }
}

pub(super) fn captured_name(entity: &Value) -> Option<String> {
    let name = entity["name"].as_str()?;
    label(name).ok()?;
    Some(name.into())
}

pub(super) fn accepted_name(request: &Request, result: &Value) -> Result<String, String> {
    if identifier(&request.params, "clip_id")? != identifier(&result["created"], "clip_id")? {
        return Err("Accepted rename does not match the inspected clip".into());
    }
    text(&request.params, "name", 128)
}

impl WizApp {
    pub(super) fn clip_rename_control(&mut self, ui: &mut egui::Ui, group: &Group, ready: bool) {
        let (Some(clip), Some(name)) = (group.view.clip.as_deref(), group.clip_name.as_ref())
        else {
            return;
        };
        ui.label(name);
        ui.add_enabled_ui(ready, |ui| {
            ui.menu_button("Rename inspected clip", |ui| {
                let draft = &mut self.projects.forms.clip_rename;
                if draft
                    .as_ref()
                    .is_none_or(|draft| !draft.matches(group, clip))
                {
                    *draft = Some(Draft::new(group, clip, name.clone()));
                }
                if let Some(draft) = draft {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.name)
                            .hint_text("New clip name")
                            .char_limit(128),
                    );
                }
                if ui.button("Rename clip").clicked() && self.project_rename_clip(ui.ctx()) {
                    ui.close();
                }
            });
        });
    }

    pub(super) fn project_rename_clip(&mut self, ctx: &egui::Context) -> bool {
        if !self.project_ready() {
            return false;
        }
        let Some((group, clip, draft)) = self.projects.group.as_ref().and_then(|group| {
            let clip = group.view.clip.as_deref()?;
            let draft = self.projects.forms.clip_rename.as_ref()?;
            Some((group, clip, draft))
        }) else {
            return false;
        };
        if !draft.matches(group, clip)
            || group.clip_name.is_none()
            || group.clip.as_ref().is_none_or(|detail| detail.locked)
            || group.track.as_ref().is_none_or(|track| track.locked)
            || group
                .sequence
                .as_ref()
                .is_none_or(|sequence| sequence.locked)
        {
            return false;
        }
        let input = match label(&draft.name).and_then(|()| {
            Ok(model::Input {
                clip_id: EntityId::parse(clip)?,
                name: draft.name.clone(),
            })
        }) {
            Ok(input) => input,
            Err(error) => {
                self.error = Some(error.message);
                return false;
            }
        };
        self.mutate_project(model::COMMAND, json!(input), ctx);
        true
    }
}
