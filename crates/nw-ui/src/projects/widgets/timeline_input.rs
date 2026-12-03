//! Handle the captured timeline and project history keyboard actions.
use super::*;
use nw_domain::projects::marker_navigation::Direction;
use nw_domain::shortcuts::Action as EditKey;

fn adjacent_edit(
    group: &Group,
    at: Rational,
    forward: bool,
    any_track: bool,
) -> Result<Option<Rational>, &'static str> {
    if any_track && !group.view.show_lanes {
        return Err("Show track lanes to navigate edit points on every track.");
    }
    let track_id = group
        .view
        .track
        .as_deref()
        .filter(|_| group.track.is_some());
    if !any_track && track_id.is_none() {
        return Err("Select a timeline track.");
    }
    let range = group.view.range;
    let viewport = &group.viewport;
    if viewport.next.is_some()
        || viewport.accuracy != "exact"
        || viewport.items.len() != viewport.total
    {
        return Err("Apply a smaller visible range to navigate edit points.");
    }
    if at < range.start || at >= range.end {
        return Err("Set the playhead inside the captured range to navigate edit points.");
    }
    let mut target: Option<Rational> = None;
    for clip in &viewport.items {
        if !any_track && Some(clip.track_id.as_str()) != track_id && group.view.show_lanes {
            continue;
        }
        if (!any_track && Some(clip.track_id.as_str()) != track_id)
            || clip.duration <= Rational::ZERO
        {
            return Err("Refresh the timeline before navigating edit points.");
        }
        let end = clip
            .sequence_start
            .checked_add(clip.duration)
            .map_err(|_| "Refresh the timeline before navigating edit points.")?;
        for edge in [clip.sequence_start, end] {
            if edge < range.start || edge >= range.end {
                continue;
            }
            if forward && edge > at {
                target = Some(target.map_or(edge, |current| current.min(edge)));
            } else if !forward && edge < at {
                target = Some(target.map_or(edge, |current| current.max(edge)));
            }
        }
    }
    Ok(target)
}

impl WizApp {
    pub(super) fn project_history_keys(&mut self, ctx: &egui::Context) {
        if !self.project_ready()
            || self.projects.sequence_form
            || self.projects.source_form
            || !self.projects.shortcuts.allows_keys(ctx)
        {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready project");
        if group.summary["history"]["can_undo"] == true
            && self.projects.shortcuts.pressed(ctx, EditKey::Undo)
        {
            self.mutate_project("history.undo", json!({}), ctx);
        } else if group.summary["history"]["can_redo"] == true
            && self.projects.shortcuts.pressed(ctx, EditKey::Redo)
        {
            self.mutate_project("history.redo", json!({}), ctx);
        }
    }

    pub(in crate::projects) fn timeline_keys(&mut self, ui: &egui::Ui, group: &Group) {
        let ctx = ui.ctx();
        if let Some(position) = ui.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.interact_pos())
                .flatten()
        }) {
            self.projects.timeline_key_scope = ui.max_rect().contains(position);
        }
        if !self.projects.timeline_key_scope
            || !self.project_ready()
            || self.projects.sequence_form
            || self.projects.source_form
            || !self.projects.shortcuts.allows_keys(ctx)
        {
            return;
        }
        let can_lift = self.has_project_clip_selection(group)
            || (group.clip.as_ref().is_some_and(|clip| !clip.locked)
                && group.track.as_ref().is_some_and(|track| !track.locked));
        if self.projects.shortcuts.pressed(ctx, EditKey::CopyClips) {
            self.project_copy_clips(ctx);
            return;
        }
        if self.projects.shortcuts.pressed(ctx, EditKey::PasteClips) {
            self.project_duplicate_clips(true, ctx);
            return;
        }
        if can_lift
            && (self.projects.shortcuts.pressed(ctx, EditKey::Lift)
                || self.projects.shortcuts.pressed(ctx, EditKey::LiftDelete))
        {
            self.project_edit_clips(ClipEdit::Lift, ctx);
            return;
        }
        for edit in [
            EditKey::MoveLeft,
            EditKey::MoveRight,
            EditKey::MoveLeftFive,
            EditKey::MoveRightFive,
            EditKey::SlipLeft,
            EditKey::SlipRight,
            EditKey::SlipLeftFive,
            EditKey::SlipRightFive,
            EditKey::TrackUp,
            EditKey::TrackDown,
        ] {
            if self.projects.shortcuts.pressed(ctx, edit) {
                self.nudge_project_clips(edit, group, ctx);
                return;
            }
        }
        if let Some(sequence) = &group.sequence {
            for (key, frames) in [
                (EditKey::BackFrame, -1),
                (EditKey::ForwardFrame, 1),
                (EditKey::BackFiveFrames, -5),
                (EditKey::ForwardFiveFrames, 5),
            ] {
                if self.projects.shortcuts.pressed(ctx, key) {
                    if let Ok(at) = self
                        .projects
                        .forms
                        .preview_at
                        .stepped_frame(sequence.settings.frame_rate, frames)
                    {
                        self.set_project_playhead(at);
                    }
                    return;
                }
            }
        }
        for (key, end) in [
            (EditKey::SelectedStart, false),
            (EditKey::SelectedEnd, true),
        ] {
            if self.projects.shortcuts.pressed(ctx, key) {
                match self.selected_clip_edge(group, end) {
                    Ok(Some(at)) => self.set_project_playhead(at),
                    Ok(None) => {}
                    Err(message) => self.status = message.into(),
                }
                return;
            }
        }
        if group.sequence.is_some() {
            for (key, direction) in [
                (EditKey::NextMarker, Direction::Next),
                (EditKey::PreviousMarker, Direction::Previous),
            ] {
                if self.projects.shortcuts.pressed(ctx, key) {
                    self.request_project_marker_navigation(group, direction, ctx);
                    return;
                }
            }
            for (key, direction) in [
                (EditKey::NextGap, Direction::Next),
                (EditKey::PreviousGap, Direction::Previous),
            ] {
                if self.projects.shortcuts.pressed(ctx, key) {
                    self.request_project_gap_navigation(group, direction, false, ctx);
                    return;
                }
            }
        }
        let Ok(at) = self.projects.forms.preview_at.value() else {
            return;
        };
        for (key, forward, any_track) in [
            (EditKey::NextEdit, true, false),
            (EditKey::PreviousEdit, false, false),
            (EditKey::NextAnyEdit, true, true),
            (EditKey::PreviousAnyEdit, false, true),
        ] {
            if self.projects.shortcuts.pressed(ctx, key) {
                self.seek_timeline_edit(group, at, forward, any_track);
                return;
            }
        }
        let Some(clip) = group.viewport.items.iter().find(|clip| {
            Some(clip.track_id.as_str()) == group.view.track.as_deref()
                && clip.sequence_start <= at
                && clip
                    .sequence_start
                    .checked_add(clip.duration)
                    .is_ok_and(|end| at < end)
        }) else {
            return;
        };
        if self
            .projects
            .shortcuts
            .pressed(ctx, EditKey::SelectAtPlayhead)
        {
            let mut view = group.view.clone();
            view.clip = Some(clip.id.to_string());
            self.project_reselect(view, ctx);
        } else if clip.sequence_start < at
            && group.track.as_ref().is_some_and(|track| {
                !track.locked && nw_domain::projects::grid_tick(at, track.grid).is_ok()
            })
            && self
                .projects
                .shortcuts
                .pressed(ctx, EditKey::SplitAtPlayhead)
        {
            self.mutate_project(
                "clips.split",
                json!({"clip_id":clip.id,"at_sequence":at,"link_policy":"expand"}),
                ctx,
            );
        }
    }

    fn seek_timeline_edit(&mut self, group: &Group, at: Rational, forward: bool, any_track: bool) {
        match adjacent_edit(group, at, forward, any_track) {
            Ok(Some(point)) => self.set_project_playhead(point),
            Ok(None) => {
                self.status = if forward {
                    "No later edit point in the captured range."
                } else {
                    "No earlier edit point in the captured range."
                }
                .into();
            }
            Err(message) => self.status = message.into(),
        }
    }
}
