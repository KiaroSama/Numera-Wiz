//! Monitor rulers, draggable horizontal/vertical guides, magnetic snapping, and crop overlay.
use super::theme::Tokens;
use eframe::egui::{self, Color32, CursorIcon, FontId, Rect, Sense, Stroke, Vec2, pos2};

#[derive(Clone, Debug, Default)]
pub(super) struct MonitorGuidesState {
    pub(super) horizontal_norm: Vec<f32>,
    pub(super) vertical_norm: Vec<f32>,
    pub(super) crop_enabled: bool,
    pub(super) crop_norm: [f32; 4], // [x0, y0, x1, y1]
}

impl MonitorGuidesState {
    pub(super) fn add_horizontal_center(&mut self) {
        let pos = 0.5;
        if self.horizontal_norm.iter().all(|v| (*v - pos).abs() > 0.01) {
            self.horizontal_norm.push(pos);
        } else {
            self.horizontal_norm.push(0.333);
        }
    }

    pub(super) fn add_vertical_center(&mut self) {
        let pos = 0.5;
        if self.vertical_norm.iter().all(|v| (*v - pos).abs() > 0.01) {
            self.vertical_norm.push(pos);
        } else {
            self.vertical_norm.push(0.333);
        }
    }

    pub(super) fn clear(&mut self) {
        self.horizontal_norm.clear();
        self.vertical_norm.clear();
    }

    pub(super) fn snap_value(
        &self,
        val_px: f32,
        origin_px: f32,
        span_px: f32,
        horizontal: bool,
    ) -> f32 {
        let list = if horizontal {
            &self.horizontal_norm
        } else {
            &self.vertical_norm
        };
        let threshold = 8.0_f32;
        for &g in list {
            let gp = origin_px + g * span_px;
            if (val_px - gp).abs() <= threshold {
                return gp;
            }
        }
        val_px
    }

    pub(super) fn paint_and_interact(
        &mut self,
        ui: &mut egui::Ui,
        monitor_rect: Rect,
        t: Tokens,
        show_rulers: bool,
        snap_enabled: bool,
        id_prefix: &str,
    ) {
        let guide_color = Color32::from_rgb(0x22, 0xD3, 0xEE);
        let ruler_bg = t.header_bg.gamma_multiply(0.92);
        let painter = ui.painter_at(monitor_rect);

        if show_rulers && monitor_rect.width() > 60.0 && monitor_rect.height() > 60.0 {
            let r_size = 16.0;
            let top_ruler = Rect::from_min_max(
                monitor_rect.min,
                pos2(monitor_rect.max.x, monitor_rect.min.y + r_size),
            );
            let left_ruler = Rect::from_min_max(
                monitor_rect.min,
                pos2(monitor_rect.min.x + r_size, monitor_rect.max.y),
            );
            painter.rect_filled(top_ruler, 0.0, ruler_bg);
            painter.rect_filled(left_ruler, 0.0, ruler_bg);
            for pct in (0..=100).step_by(10) {
                let frac = pct as f32 / 100.0;
                let tx = monitor_rect.min.x + frac * monitor_rect.width();
                painter.line_segment(
                    [pos2(tx, top_ruler.max.y - 5.0), pos2(tx, top_ruler.max.y)],
                    Stroke::new(1.0, t.border_strong),
                );
                if pct % 20 == 0 && pct > 0 && pct < 100 {
                    painter.text(
                        pos2(tx + 2.0, top_ruler.center().y),
                        egui::Align2::LEFT_CENTER,
                        format!("{pct}%"),
                        FontId::monospace(8.5),
                        t.text_faint,
                    );
                }
                let ty = monitor_rect.min.y + frac * monitor_rect.height();
                painter.line_segment(
                    [pos2(left_ruler.max.x - 5.0, ty), pos2(left_ruler.max.x, ty)],
                    Stroke::new(1.0, t.border_strong),
                );
            }
            painter.line_segment(
                [top_ruler.left_bottom(), top_ruler.right_bottom()],
                Stroke::new(1.0, t.border_subtle),
            );
            painter.line_segment(
                [left_ruler.right_top(), left_ruler.right_bottom()],
                Stroke::new(1.0, t.border_subtle),
            );
        }

        // Draggable horizontal guides
        for (idx, norm) in self.horizontal_norm.iter_mut().enumerate() {
            let y = monitor_rect.min.y + (*norm).clamp(0.0, 1.0) * monitor_rect.height();
            let hit = Rect::from_min_max(
                pos2(monitor_rect.min.x, y - 4.0),
                pos2(monitor_rect.max.x, y + 4.0),
            );
            let resp = ui
                .interact(
                    hit,
                    egui::Id::unique((id_prefix, "hguide", idx)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeVertical);
            if resp.dragged() {
                *norm = (*norm + resp.drag_delta().y / monitor_rect.height().max(1.0))
                    .clamp(0.02, 0.98);
                if snap_enabled && (*norm - 0.5).abs() < 0.015 {
                    *norm = 0.5;
                }
            }
            let stroke_w = if resp.hovered() || resp.dragged() {
                2.0
            } else {
                1.0
            };
            painter.line_segment(
                [pos2(monitor_rect.min.x, y), pos2(monitor_rect.max.x, y)],
                Stroke::new(stroke_w, guide_color),
            );
        }

        // Draggable vertical guides
        for (idx, norm) in self.vertical_norm.iter_mut().enumerate() {
            let x = monitor_rect.min.x + (*norm).clamp(0.0, 1.0) * monitor_rect.width();
            let hit = Rect::from_min_max(
                pos2(x - 4.0, monitor_rect.min.y),
                pos2(x + 4.0, monitor_rect.max.y),
            );
            let resp = ui
                .interact(
                    hit,
                    egui::Id::unique((id_prefix, "vguide", idx)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            if resp.dragged() {
                *norm =
                    (*norm + resp.drag_delta().x / monitor_rect.width().max(1.0)).clamp(0.02, 0.98);
                if snap_enabled && (*norm - 0.5).abs() < 0.015 {
                    *norm = 0.5;
                }
            }
            let stroke_w = if resp.hovered() || resp.dragged() {
                2.0
            } else {
                1.0
            };
            painter.line_segment(
                [pos2(x, monitor_rect.min.y), pos2(x, monitor_rect.max.y)],
                Stroke::new(stroke_w, guide_color),
            );
        }

        // Interactive Crop Overlay (`FFmWiz` GUI editor parity)
        if self.crop_enabled {
            if self.crop_norm[2] <= self.crop_norm[0] || self.crop_norm[3] <= self.crop_norm[1] {
                self.crop_norm = [0.1, 0.1, 0.9, 0.9];
            }
            let crop_rect = Rect::from_min_max(
                pos2(
                    monitor_rect.min.x + self.crop_norm[0] * monitor_rect.width(),
                    monitor_rect.min.y + self.crop_norm[1] * monitor_rect.height(),
                ),
                pos2(
                    monitor_rect.min.x + self.crop_norm[2] * monitor_rect.width(),
                    monitor_rect.min.y + self.crop_norm[3] * monitor_rect.height(),
                ),
            );
            painter.rect_stroke(
                crop_rect,
                0.0,
                Stroke::new(2.0, t.warning),
                egui::StrokeKind::Inside,
            );
            // Corner drag handle (bottom-right resize with snap-to-guides!)
            let br_handle = Rect::from_center_size(crop_rect.max, Vec2::splat(12.0));
            let br_resp = ui
                .interact(
                    br_handle,
                    egui::Id::unique((id_prefix, "crop-br")),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeNwSe);
            if br_resp.dragged() {
                let mut nx = crop_rect.max.x + br_resp.drag_delta().x;
                let mut ny = crop_rect.max.y + br_resp.drag_delta().y;
                if snap_enabled {
                    nx = self.snap_value(nx, monitor_rect.min.x, monitor_rect.width(), false);
                    ny = self.snap_value(ny, monitor_rect.min.y, monitor_rect.height(), true);
                }
                self.crop_norm[2] =
                    ((nx - monitor_rect.min.x) / monitor_rect.width().max(1.0)).clamp(0.1, 1.0);
                self.crop_norm[3] =
                    ((ny - monitor_rect.min.y) / monitor_rect.height().max(1.0)).clamp(0.1, 1.0);
            }
            painter.rect_filled(br_handle, 2.0, t.warning);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_to_guides_clamps_within_threshold() {
        let g = MonitorGuidesState {
            horizontal_norm: vec![0.5],
            vertical_norm: vec![0.25],
            crop_enabled: false,
            crop_norm: [0.0; 4],
        };
        assert_eq!(g.snap_value(104.0, 0.0, 200.0, true), 100.0);
        assert_eq!(g.snap_value(120.0, 0.0, 200.0, true), 120.0);
        assert_eq!(g.snap_value(48.0, 0.0, 200.0, false), 50.0);
    }
}
