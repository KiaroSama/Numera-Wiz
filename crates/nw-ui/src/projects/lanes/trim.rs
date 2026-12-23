//! Capture one clip edge and translate its inward motion to the canonical trim command.
use super::*;
use nw_domain::projects::{EntityId, LinkPolicy, TrimInput};

const HANDLE_WIDTH: f32 = 9.0;
const HANDLE_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 192, 92);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::projects) enum Edge {
    Head,
    Tail,
}

#[derive(Default)]
pub(in crate::projects) struct TrimHandles {
    head: Option<egui::Rect>,
    tail: Option<egui::Rect>,
}

fn allow_trim(group: &Group, clip: &ClipSummary) -> bool {
    group.view.clip.as_deref() == Some(clip.id.as_str())
        && group.view.track.as_deref() == Some(clip.track_id.as_str())
        && group
            .sequence
            .as_ref()
            .is_some_and(|sequence| !sequence.locked)
        && group.track.as_ref().is_some_and(|track| !track.locked)
        && group.clip.as_ref().is_some_and(|accepted| {
            !accepted.locked
                && accepted.track_id == clip.track_id
                && accepted.sequence_start == clip.sequence_start
                && accepted.duration == clip.duration
        })
}

impl TrimHandles {
    pub(in crate::projects) fn new(
        group: &Group,
        clip: &ClipSummary,
        end: Rational,
        rect: egui::Rect,
        allow_edit: bool,
    ) -> Self {
        if !allow_edit || rect.width() < HANDLE_WIDTH * 3.0 || !allow_trim(group, clip) {
            return Self::default();
        }
        let head = (clip.sequence_start >= group.view.range.start).then(|| {
            egui::Rect::from_min_max(
                rect.left_top(),
                egui::pos2(rect.left() + HANDLE_WIDTH, rect.bottom()),
            )
        });
        let tail = (end <= group.view.range.end).then(|| {
            egui::Rect::from_min_max(
                egui::pos2(rect.right() - HANDLE_WIDTH, rect.top()),
                rect.right_bottom(),
            )
        });
        Self { head, tail }
    }

    pub(in crate::projects) fn at(&self, position: egui::Pos2) -> Option<Edge> {
        if self.head.is_some_and(|rect| rect.contains(position)) {
            Some(Edge::Head)
        } else if self.tail.is_some_and(|rect| rect.contains(position)) {
            Some(Edge::Tail)
        } else {
            None
        }
    }

    pub(super) fn paint(&self, painter: &egui::Painter, ui: &egui::Ui) {
        for handle in [self.head, self.tail].into_iter().flatten() {
            painter.rect_filled(
                egui::Rect::from_center_size(handle.center(), egui::vec2(3.0, 14.0)),
                egui::CornerRadius::same(1),
                HANDLE_COLOR,
            );
        }
        if [self.head, self.tail]
            .into_iter()
            .flatten()
            .any(|handle| ui.rect_contains_pointer(handle))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }
}

#[derive(Clone)]
pub(in crate::projects) struct LaneTrim {
    track: EntityId,
    clip: EntityId,
    duration: Rational,
    edge: Edge,
    pressed: f64,
}

impl LaneTrim {
    pub(in crate::projects) fn new(clip: &ClipSummary, edge: Edge, pressed: f64) -> Self {
        Self {
            track: clip.track_id.clone(),
            clip: clip.id.clone(),
            duration: clip.duration,
            edge,
            pressed,
        }
    }

    pub(in crate::projects) fn targets(&self, group: &Group, track: &TrackSummary) -> bool {
        self.track == track.id
            && group.viewport.items.iter().any(|clip| {
                clip.id == self.clip && clip.duration == self.duration && allow_trim(group, clip)
            })
    }

    pub(super) fn input_for_group(
        &self,
        group: &Group,
        rate: Rational,
        released: f64,
    ) -> Result<TrimInput, String> {
        if group.clip_trim_unavailable
            || (group.clip_trim_grids.is_empty()
                && group
                    .clip
                    .as_ref()
                    .is_some_and(|clip| clip.link_group_id.is_some()))
        {
            return Err("The linked track grids are unavailable. Refresh before trimming.".into());
        }
        let input = self.input(group.view.range, rate, released)?;
        let amount = input.head.max(input.tail);
        if group
            .clip_trim_grids
            .iter()
            .any(|grid| grid_tick(amount, *grid).is_err())
        {
            return Err(
                "This trim falls between ticks on a linked track. Use a shared tick to trim."
                    .into(),
            );
        }
        Ok(input)
    }

    pub(in crate::projects) fn input(
        &self,
        range: TimeRange,
        rate: Rational,
        released: f64,
    ) -> Result<TrimInput, String> {
        if !(0.0..=1.0).contains(&released) {
            return Err("Release the trim inside the same visible track.".into());
        }
        let delta = drag_delta(range, rate, released - self.pressed)?;
        let amount = match self.edge {
            Edge::Head => delta,
            Edge::Tail => Rational::ZERO
                .checked_sub(delta)
                .map_err(|error| error.message)?,
        };
        if amount <= Rational::ZERO || amount >= self.duration {
            return Err(
                "Drag the clip edge inward by at least one tick and leave a nonempty clip.".into(),
            );
        }
        let (head, tail) = match self.edge {
            Edge::Head => (amount, Rational::ZERO),
            Edge::Tail => (Rational::ZERO, amount),
        };
        Ok(TrimInput {
            clip_ids: vec![self.clip.clone()],
            head,
            tail,
            link_policy: LinkPolicy::Expand,
        })
    }
}
