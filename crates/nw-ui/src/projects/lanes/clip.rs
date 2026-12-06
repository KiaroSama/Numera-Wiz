//! Render the shared lane clip and capture its body or trim input.
use super::*;

impl WizApp {
    pub(super) fn track_lane_clip(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
        clip: &ClipSummary,
        painter: &egui::Painter,
        rail: egui::Rect,
        allow_edit: bool,
    ) -> bool {
        let Ok(end) = clip.sequence_start.checked_add(clip.duration) else {
            return false;
        };
        let Ok(width) = width_in_seconds(group.view.range) else {
            return false;
        };
        let x = |at: Rational| {
            at.checked_sub(group.view.range.start).ok().map(|offset| {
                rail.left() + (seconds(offset) / width).clamp(0.0, 1.0) as f32 * rail.width()
            })
        };
        let (Some(left), Some(right)) = (x(clip.sequence_start), x(end)) else {
            return false;
        };
        if right <= left {
            return false;
        }
        let rect = egui::Rect::from_min_max(
            egui::pos2(left, rail.top() + 3.0),
            egui::pos2(right, rail.bottom() - 3.0),
        );
        let inspected = group.view.clip.as_deref() == Some(clip.id.as_str());
        let seeds = self
            .projects
            .clip_selection
            .as_ref()
            .filter(|selection| selection.matches(group));
        let seed = seeds.is_some_and(|selection| selection.seeds.contains(clip.id.as_str()));
        let fill = if seed || inspected {
            ui.visuals().selection.bg_fill
        } else {
            ui.visuals().widgets.active.bg_fill
        };
        painter.rect_filled(rect, egui::CornerRadius::same(4), fill);
        if let Some(label_id) = clip.label_id {
            let band = egui::Rect::from_min_max(
                rect.left_top(),
                egui::pos2((rect.left() + 4.0).min(rect.right()), rect.bottom()),
            );
            painter.rect_filled(
                band,
                egui::CornerRadius::same(2),
                asset_labels::clip_color(label_id),
            );
        }
        let trims = trim::TrimHandles::new(group, clip, end, rect, allow_edit);
        if rect.width() > 72.0 {
            let left_padding = if trims.at(rect.left_center()).is_some() {
                15.0
            } else {
                5.0
            };
            painter.with_clip_rect(rect).text(
                rect.left_center() + egui::vec2(left_padding, 0.0),
                egui::Align2::LEFT_CENTER,
                {
                    let short_id = clip.id.as_str().get(..8).unwrap_or(clip.id.as_str());
                    clip.label_id.map_or_else(
                        || format!("Clip {short_id}"),
                        |label| format!("Clip {short_id} · {}", label.name()),
                    )
                },
                egui::FontId::proportional(12.0),
                ui.visuals().text_color(),
            );
        }
        trims.paint(painter, ui);
        let hit = ui.interact(
            rect,
            ui.scope_id().with(("lane-clip", clip.id.as_str())),
            if allow_edit {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::click()
            },
        );
        if allow_edit
            && hit.drag_started_by(egui::PointerButton::Primary)
            && let Some(press) = ui.input(|input| input.pointer.press_origin())
            && let Some(track) = group
                .tracks
                .items
                .iter()
                .find(|track| track.id == clip.track_id)
        {
            let start_fraction = rail_fraction(rail, press.x);
            let edit = if let Some(edge) = trims.at(press) {
                LaneEdit::Trim(trim::LaneTrim::new(clip, edge, start_fraction))
            } else {
                let ids = if seed {
                    seeds
                        .expect("Selected clip seeds")
                        .seeds
                        .iter()
                        .cloned()
                        .collect()
                } else {
                    vec![clip.id.to_string()]
                };
                LaneEdit::Move {
                    track: clip.track_id.to_string(),
                    kind: track.kind,
                    ids,
                    start_fraction,
                }
            };
            if let Some(drag) = LaneDrag::capture(group, edit, Some(rail)) {
                egui::DragAndDrop::set_payload(ui.ctx(), drag);
            }
        }
        let clicked = self.project_ready() && hit.clicked();
        if clicked && ui.input(|input| input.modifiers.shift) {
            self.project_toggle_clip_seed(clip.id.as_str());
            return false;
        }
        clicked
    }
}
