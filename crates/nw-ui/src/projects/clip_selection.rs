//! Build linked edit intents from the captured project revision and selection.
use super::*;
use nw_domain::projects::{EntityId, add_edit, clip_gain, clip_participation};

pub(super) fn captured_gain(entity: &Value, track: Option<TrackKind>) -> Result<i16, String> {
    let gain = entity
        .get("gain_centidb")
        .map(|value| serde_json::from_value::<i16>(value.clone()))
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    clip_gain::validate_clip_gain(gain).map_err(|error| error.message)?;
    if gain != 0 && track != Some(TrackKind::Audio) {
        return Err("Clip gain requires an audio track".into());
    }
    Ok(gain)
}

#[derive(Clone, Copy)]
pub(super) enum ClipEdit {
    Move(Rational),
    Slip(Rational),
    Trim { head: Rational, tail: Rational },
    Lift,
    SetLocked(bool),
    UpdateEnabled(clip_participation::Enabled),
}

impl WizApp {
    pub(super) fn project_add_edit_input(&self) -> Option<add_edit::Input> {
        if !self.project_ready() {
            return None;
        }
        let group = self.projects.group.as_ref()?;
        if group.sequence.as_ref()?.locked
            || self
                .projects
                .clip_selection
                .as_ref()
                .is_some_and(|selection| !selection.matches(group))
        {
            return None;
        }
        let at_sequence = self.projects.forms.preview_at.value().ok()?;
        if at_sequence < group.view.range.start || at_sequence >= group.view.range.end {
            return None;
        }
        let input = add_edit::Input {
            sequence_id: EntityId::parse(group.view.sequence.as_deref()?).ok()?,
            at_sequence,
            selected_clip_ids: self
                .project_clip_ids_for_navigation(group)
                .unwrap_or_default()
                .into_iter()
                .map(EntityId::parse)
                .collect::<nw_domain::Result<_>>()
                .ok()?,
            target_track_id: group
                .view
                .track
                .as_deref()
                .map(EntityId::parse)
                .transpose()
                .ok()?,
        };
        input.validate().ok()?;
        Some(input)
    }

    pub(super) fn project_add_edit(&mut self, ctx: &egui::Context) {
        if let Some(input) = self.project_add_edit_input() {
            self.mutate_project(add_edit::COMMAND, json!(input), ctx);
        }
    }

    pub(super) fn has_project_clip_selection(&self, group: &Group) -> bool {
        self.projects
            .clip_selection
            .as_ref()
            .is_some_and(|selection| selection.matches(group) && !selection.seeds.is_empty())
    }
    pub(super) fn project_edit_clips(&mut self, edit: ClipEdit, ctx: &egui::Context) {
        let Some(clip_ids) = self.project_clip_targets(matches!(edit, ClipEdit::SetLocked(_)))
        else {
            return;
        };
        // The owner validates the exact track and link closure for the captured IDs.
        let (command, mut params) = match edit {
            ClipEdit::Move(delta) => ("clips.move", json!({"delta":delta,"collision":"reject"})),
            ClipEdit::Slip(delta) => ("clips.slip", json!({"delta":delta})),
            ClipEdit::Trim { head, tail } => ("clips.trim", json!({"head":head,"tail":tail})),
            ClipEdit::Lift => ("clips.remove", json!({"mode":"lift"})),
            ClipEdit::SetLocked(locked) => ("clips.set_locked", json!({"locked":locked})),
            ClipEdit::UpdateEnabled(enabled) => {
                (clip_participation::COMMAND, json!({"enabled":enabled}))
            }
        };
        params["clip_ids"] = json!(clip_ids);
        params["link_policy"] = json!("expand");
        self.mutate_project(command, params, ctx);
    }
    pub(super) fn project_clip_targets(&self, allow_clip_lock: bool) -> Option<Vec<String>> {
        if !self.project_ready() {
            return None;
        }
        let group = self.projects.group.as_ref()?;
        if self.has_project_clip_selection(group) {
            return self.project_clip_ids_for_navigation(group);
        }
        let clip = group.clip.as_ref()?;
        if group.track.as_ref().is_none_or(|track| track.locked)
            || group
                .sequence
                .as_ref()
                .is_none_or(|sequence| sequence.locked)
            || (clip.locked && !allow_clip_lock)
        {
            return None;
        }
        self.project_clip_ids_for_navigation(group)
    }
    pub(super) fn project_clip_gain_targets(&self, group: &Group) -> Option<Vec<EntityId>> {
        if !self.project_ready()
            || group
                .sequence
                .as_ref()
                .is_none_or(|sequence| sequence.locked)
        {
            return None;
        }
        let ids = self.project_clip_ids_for_navigation(group)?;
        for id in &ids {
            let blocked = if group.view.clip.as_ref() == Some(id)
                && let Some(clip) = &group.clip
            {
                clip.locked
                    || group
                        .track
                        .as_ref()
                        .is_none_or(|track| track.locked || track.kind != TrackKind::Audio)
            } else {
                group
                    .viewport
                    .items
                    .iter()
                    .find(|clip| clip.id.as_str() == id.as_str())
                    .and_then(|clip| {
                        group
                            .tracks
                            .items
                            .iter()
                            .find(|track| track.id == clip.track_id)
                    })
                    .is_some_and(|track| track.locked || track.kind != TrackKind::Audio)
            };
            if blocked {
                return None;
            }
        }
        ids.into_iter()
            .map(EntityId::parse)
            .collect::<nw_domain::Result<_>>()
            .ok()
    }
    pub(super) fn apply_project_clip_gain(
        &mut self,
        mode: clip_gain::Mode,
        value_centidb: i16,
        ctx: &egui::Context,
    ) {
        let Some(clip_ids) = self
            .projects
            .group
            .as_ref()
            .and_then(|group| self.project_clip_gain_targets(group))
        else {
            return;
        };
        if let Err(error) = clip_gain::validate_value(mode, value_centidb) {
            self.error = Some(error.message);
            return;
        }
        self.mutate_project(
            clip_gain::COMMAND,
            json!(clip_gain::Input {
                clip_ids,
                mode,
                value_centidb
            }),
            ctx,
        );
    }
    pub(super) fn project_clip_ids_for_navigation(&self, group: &Group) -> Option<Vec<String>> {
        match &self.projects.clip_selection {
            Some(selection) if !selection.matches(group) => None,
            Some(selection) if !selection.seeds.is_empty() => {
                Some(selection.seeds.iter().cloned().collect())
            }
            _ if group.clip.is_some() => group.view.clip.clone().map(|id| vec![id]),
            _ => None,
        }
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
