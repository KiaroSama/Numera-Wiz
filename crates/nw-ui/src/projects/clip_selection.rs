//! Build linked edit intents from the captured project revision and selection.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum ClipEdit {
    Move(Rational),
    Trim { head: Rational, tail: Rational },
    Lift,
    SetLocked(bool),
}

impl WizApp {
    pub(super) fn has_project_clip_selection(&self, group: &Group) -> bool {
        self.projects
            .clip_selection
            .as_ref()
            .is_some_and(|selection| selection.matches(group) && !selection.seeds.is_empty())
    }
    pub(super) fn project_edit_clips(&mut self, edit: ClipEdit, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let clip_ids: Vec<String> = match &self.projects.clip_selection {
            Some(selection) if !selection.matches(group) => return,
            Some(selection) if !selection.seeds.is_empty() => {
                selection.seeds.iter().cloned().collect()
            }
            _ => {
                let (Some(id), Some(clip)) = (&group.view.clip, &group.clip) else {
                    return;
                };
                if group.track.as_ref().is_none_or(|track| track.locked)
                    || group
                        .sequence
                        .as_ref()
                        .is_none_or(|sequence| sequence.locked)
                    || (clip.locked && !matches!(edit, ClipEdit::SetLocked(_)))
                {
                    return;
                }
                vec![id.clone()]
            }
        };
        // The owner validates the exact track and link closure for the captured IDs.
        let (command, mut params) = match edit {
            ClipEdit::Move(delta) => ("clips.move", json!({"delta":delta,"collision":"reject"})),
            ClipEdit::Trim { head, tail } => ("clips.trim", json!({"head":head,"tail":tail})),
            ClipEdit::Lift => ("clips.remove", json!({"mode":"lift"})),
            ClipEdit::SetLocked(locked) => ("clips.set_locked", json!({"locked":locked})),
        };
        params["clip_ids"] = json!(clip_ids);
        params["link_policy"] = json!("expand");
        self.mutate_project(command, params, ctx);
    }
    pub(super) fn project_toggle_clip_seed(&mut self, id: &str) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let Some(sequence) = &group.view.sequence else {
            return;
        };
        if !group.viewport.items.iter().any(|row| row.id.as_str() == id) {
            return;
        }
        if self
            .projects
            .clip_selection
            .as_ref()
            .is_none_or(|selection| !selection.matches(group))
        {
            self.projects.clip_selection = Some(ClipSelection {
                project: group.key.project.clone(),
                sequence: sequence.clone(),
                revision: group.key.revision.clone(),
                seeds: BTreeSet::new(),
            });
        }
        let selection = self
            .projects
            .clip_selection
            .as_mut()
            .expect("Captured selection");
        if selection.seeds.remove(id) {
            return;
        }
        if selection.seeds.len() >= PAGE {
            self.error = Some("Select at most 128 clips; clear or deselect a clip first.".into());
            return;
        }
        selection.seeds.insert(id.into());
    }
    pub(super) fn project_link_params(&self, unlink: bool) -> Option<Value> {
        if !self.project_ready() {
            return None;
        }
        let group = self.projects.group.as_ref()?;
        let mut seeds: Vec<String> = match &self.projects.clip_selection {
            Some(selection) if !selection.matches(group) => return None,
            Some(selection) => selection.seeds.iter().cloned().collect(),
            None => Vec::new(),
        };
        if unlink && seeds.is_empty() {
            let clip = group.clip.as_ref()?;
            if clip.link_group_id.is_none()
                || Some(clip.sequence_id.as_str()) != group.view.sequence.as_deref()
                || Some(clip.track_id.as_str()) != group.view.track.as_deref()
            {
                return None;
            }
            // The canonical entity read correlated this captured ID with the
            // inspected payload. Clip itself has no entity identity field.
            let id = group.view.clip.as_deref()?;
            nw_domain::projects::validate_id(id).ok()?;
            seeds.push(id.to_owned());
        }
        let minimum = if unlink { 1 } else { 2 };
        if seeds.len() < minimum || seeds.len() > PAGE {
            return None;
        }
        Some(json!({"clip_ids":seeds,"link_policy":"expand"}))
    }
    pub(super) fn project_link_selection(&mut self, unlink: bool, ctx: &egui::Context) {
        if let Some(params) = self.project_link_params(unlink) {
            self.mutate_project(
                if unlink { "clips.unlink" } else { "clips.link" },
                params,
                ctx,
            );
        }
    }
}
