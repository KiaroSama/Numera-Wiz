//! FilmCraft-inspired multi-track timeline ruler, headers, and clipped lane rails.
use super::*;
use crate::theme::{self, Tone};

impl WizApp {
    pub(in crate::projects) fn track_lanes(&mut self, ui: &mut egui::Ui, group: &Group) {
        let t = self.current_tokens();
        let allow_edit = self.project_ready()
            && !self.projects.source_form
            && group
                .sequence
                .as_ref()
                .is_some_and(|sequence| !sequence.locked)
            && group.viewport.next.is_none()
            && group.viewport.accuracy == "exact"
            && group.viewport.items.len() == group.viewport.total;
        if !allow_edit && group.viewport.next.is_some() {
            theme::status_pill(
                ui,
                t,
                "Apply a shorter visible range to edit across these tracks.",
                Tone::Warning,
            );
        }
        if let Some(source) = &self.projects.armed_source {
            let clear = ui
                .horizontal_wrapped(|ui| {
                    let handle = ui.add_enabled(
                        allow_edit,
                        egui::Label::new(
                            egui::RichText::new(format!("Drag {}", source.label))
                                .color(t.focus)
                                .strong(),
                        )
                        .sense(egui::Sense::drag()),
                    );
                    if handle.drag_started_by(egui::PointerButton::Primary)
                        && let Some(drag) = LaneDrag::capture(group, source.edit.clone(), None)
                    {
                        egui::DragAndDrop::set_payload(ui.ctx(), drag);
                    }
                    ui.button("Clear source").clicked()
                })
                .inner;
            if clear {
                self.projects.armed_source = None;
            }
        }
        let mut selection = None;
        let mut drop = None;
        egui::ScrollArea::vertical()
            .id_salt("project-track-lanes")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                if width < 130.0 {
                    ui.label(
                        egui::RichText::new("Widen the timeline to edit track lanes.")
                            .color(t.text_dim),
                    );
                    return;
                }
                let label_width = (width * 0.28).clamp(94.0, 160.0);
                let (ruler, painter) =
                    ui.allocate_painter(egui::vec2(width, 26.0), egui::Sense::hover());
                let ruler_clip = ruler.rect;
                let ruler_rail = egui::Rect::from_min_max(
                    egui::pos2(ruler.rect.left() + label_width, ruler.rect.top()),
                    ruler.rect.right_bottom(),
                );
                let rp = painter.with_clip_rect(ruler_clip);
                rp.rect_filled(ruler.rect, egui::CornerRadius::same(4), t.header_bg);
                rp.line_segment(
                    [ruler.rect.left_bottom(), ruler.rect.right_bottom()],
                    egui::Stroke::new(1.0, t.border),
                );
                // Header corner label
                let corner = egui::Rect::from_min_max(
                    ruler.rect.min,
                    egui::pos2(ruler.rect.left() + label_width, ruler.rect.bottom()),
                );
                painter.with_clip_rect(corner).text(
                    corner.left_center() + egui::vec2(8.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    "TRACKS",
                    egui::FontId::new(10.5, egui::FontFamily::Name("Bold".into())),
                    t.text_faint,
                );
                // Subtle ruler ticks across the time rail
                let rail_p = painter.with_clip_rect(ruler_rail);
                for step in 0..=4 {
                    let tx = ruler_rail.left() + (step as f32 / 4.0) * ruler_rail.width();
                    let tick_h = if step % 2 == 0 { 7.0 } else { 4.0 };
                    rail_p.line_segment(
                        [
                            egui::pos2(tx, ruler_rail.bottom() - tick_h),
                            egui::pos2(tx, ruler_rail.bottom()),
                        ],
                        egui::Stroke::new(1.0, t.border),
                    );
                }
                // Split ruler text into disjoint left/right clip rects so long rationals never collide.
                let mid_x = ruler_rail.center().x;
                let start_rect = egui::Rect::from_min_max(
                    egui::pos2(ruler_rail.left() + 4.0, ruler_rail.top()),
                    egui::pos2(
                        (mid_x - 4.0).max(ruler_rail.left() + 4.0),
                        ruler_rail.bottom(),
                    ),
                );
                let end_rect = egui::Rect::from_min_max(
                    egui::pos2(
                        (mid_x + 4.0).min(ruler_rail.right() - 4.0),
                        ruler_rail.top(),
                    ),
                    egui::pos2(ruler_rail.right() - 4.0, ruler_rail.bottom()),
                );
                let start_text = format!("{} s", exact(group.view.range.start));
                let end_text = format!("{} s", exact(group.view.range.end));
                painter.with_clip_rect(start_rect).text(
                    egui::pos2(start_rect.left(), start_rect.center().y - 1.0),
                    egui::Align2::LEFT_CENTER,
                    &start_text,
                    egui::FontId::monospace(11.0),
                    t.text_dim,
                );
                painter.with_clip_rect(end_rect).text(
                    egui::pos2(end_rect.right(), end_rect.center().y - 1.0),
                    egui::Align2::RIGHT_CENTER,
                    &end_text,
                    egui::FontId::monospace(11.0),
                    t.text_dim,
                );

                for (row_idx, track) in group.tracks.items.iter().enumerate() {
                    ui.add_space(2.0);
                    let height = self
                        .projects
                        .viewport_session
                        .lane_height(group, track.kind);
                    let (row, painter) =
                        ui.allocate_painter(egui::vec2(width, height), egui::Sense::hover());
                    let split = row.rect.left() + label_width;
                    let rail = egui::Rect::from_min_max(
                        egui::pos2(split, row.rect.top()),
                        row.rect.right_bottom(),
                    );
                    let header = egui::Rect::from_min_max(
                        row.rect.min,
                        egui::pos2((split - 2.0).max(row.rect.left()), row.rect.bottom()),
                    );
                    let header_hit = ui.interact(
                        header,
                        ui.scope_id().with(("lane-track", track.id.as_str())),
                        egui::Sense::click(),
                    );
                    let track_selected = group.view.track.as_deref() == Some(track.id.as_str());
                    let pointer_in_lane = ui.rect_contains_pointer(rail);
                    let target = allow_edit
                        && pointer_in_lane
                        && egui::DragAndDrop::payload::<LaneDrag>(ui.ctx())
                            .is_some_and(|drag| drag.targets(group, track));

                    let header_bg = if track_selected {
                        t.row_selected
                    } else if header_hit.hovered() {
                        t.elevated_bg
                    } else {
                        t.card_bg
                    };
                    let header_stroke = egui::Stroke::new(
                        1.0,
                        if track_selected {
                            t.focus
                        } else {
                            t.border_subtle
                        },
                    );
                    let hp = painter.with_clip_rect(header);
                    hp.rect(
                        header,
                        egui::CornerRadius::same(4),
                        header_bg,
                        header_stroke,
                        egui::StrokeKind::Inside,
                    );
                    let kind_bar = match track.kind {
                        TrackKind::Video => t.info,
                        TrackKind::Audio => t.success,
                    };
                    hp.rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(header.left() + 2.0, header.top() + 5.0),
                            egui::pos2(header.left() + 5.0, header.bottom() - 5.0),
                        ),
                        egui::CornerRadius::same(2),
                        kind_bar,
                    );
                    let mark = if track.locked {
                        " · locked"
                    } else if !track.enabled {
                        " · off"
                    } else {
                        ""
                    };
                    let header_text_rect = egui::Rect::from_min_max(
                        egui::pos2(header.left() + 10.0, header.top()),
                        egui::pos2(
                            (header.right() - 4.0).max(header.left() + 10.0),
                            header.bottom(),
                        ),
                    );
                    painter.with_clip_rect(header_text_rect).text(
                        header_text_rect.left_center(),
                        egui::Align2::LEFT_CENTER,
                        format!("{}{}", track.name, mark),
                        egui::FontId::new(12.5, egui::FontFamily::Name("Medium".into())),
                        if track_selected { t.text } else { t.text_dim },
                    );
                    header_hit.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            self.project_ready(),
                            format!("Track {}{}", track.name, mark),
                        )
                    });
                    if self.project_ready() && header_hit.clicked() {
                        selection = Some((track.id.to_string(), None));
                    }

                    let rail_bg = if target {
                        t.row_selected
                    } else if row_idx % 2 == 0 {
                        t.field_bg
                    } else {
                        t.row_alt
                    };
                    let rail_stroke =
                        egui::Stroke::new(1.0, if target { t.focus } else { t.border_subtle });
                    let clipped_rail = painter.with_clip_rect(rail);
                    clipped_rail.rect(
                        rail,
                        egui::CornerRadius::same(4),
                        rail_bg,
                        rail_stroke,
                        egui::StrokeKind::Inside,
                    );
                    for clip in group
                        .viewport
                        .items
                        .iter()
                        .filter(|clip| clip.track_id == track.id)
                    {
                        if self.track_lane_clip(
                            ui,
                            group,
                            clip,
                            &clipped_rail,
                            rail,
                            allow_edit && !track.locked,
                        ) {
                            selection = Some((track.id.to_string(), Some(clip.id.to_string())));
                        }
                    }
                    if allow_edit
                        && pointer_in_lane
                        && egui::DragAndDrop::has_payload_of_type::<LaneDrag>(ui.ctx())
                        && ui.input(|input| {
                            input.pointer.button_released(egui::PointerButton::Primary)
                        })
                        && let Some(drag) = egui::DragAndDrop::take_payload::<LaneDrag>(ui.ctx())
                        && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                    {
                        drop = Some(drag.intent(group, track, rail, pointer.x));
                    }
                }
            });
        match (drop, selection) {
            (Some(Ok((command, params))), _) => self.mutate_project(command, params, ui.ctx()),
            (Some(Err(error)), _) => self.error = Some(error),
            (None, Some((track, clip))) => {
                let mut view = group.view.clone();
                view.track = Some(track);
                view.clip = clip;
                self.project_reselect(view, ui.ctx());
            }
            _ => {}
        }
    }
}
