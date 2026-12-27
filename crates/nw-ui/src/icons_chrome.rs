//! Vector UI glyph helpers for the custom titlebar, track headers, timeline toolbar, and bin footer.
//! Zero Unicode emojis/dingbats — crisp DPI-independent strokes in Inter/JetBrains environments.

use eframe::egui::{Color32, CornerRadius, Painter, Rect, Shape, Stroke, StrokeKind, Vec2, pos2};

pub(super) fn paint_bell_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let st = Stroke::new(1.2, col);
    let dome = vec![
        pos2(c.x - 4.5, c.y + 3.0),
        pos2(c.x - 3.6, c.y - 2.0),
        pos2(c.x, c.y - 5.2),
        pos2(c.x + 3.6, c.y - 2.0),
        pos2(c.x + 4.5, c.y + 3.0),
    ];
    p.add(Shape::closed_line(dome, st));
    p.line_segment([pos2(c.x - 5.6, c.y + 3.0), pos2(c.x + 5.6, c.y + 3.0)], st);
    p.circle_filled(pos2(c.x, c.y + 4.8), 1.3, col);
}

pub(super) fn paint_export_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let st = Stroke::new(1.25, col);
    p.line_segment([pos2(c.x - 5.0, c.y + 0.5), pos2(c.x - 5.0, c.y + 5.0)], st);
    p.line_segment([pos2(c.x - 5.0, c.y + 5.0), pos2(c.x + 5.0, c.y + 5.0)], st);
    p.line_segment([pos2(c.x + 5.0, c.y + 5.0), pos2(c.x + 5.0, c.y + 0.5)], st);
    p.line_segment([pos2(c.x, c.y + 2.0), pos2(c.x, c.y - 5.2)], st);
    p.line_segment([pos2(c.x - 3.2, c.y - 2.2), pos2(c.x, c.y - 5.2)], st);
    p.line_segment([pos2(c.x + 3.2, c.y - 2.2), pos2(c.x, c.y - 5.2)], st);
}

pub(super) fn paint_fullscreen_icon(p: &Painter, r: Rect, col: Color32) {
    let st = Stroke::new(1.2, col);
    let b = r.shrink(7.5);
    let l = 3.5;
    p.line_segment([b.left_top(), pos2(b.min.x + l, b.min.y)], st);
    p.line_segment([b.left_top(), pos2(b.min.x, b.min.y + l)], st);
    p.line_segment([b.right_top(), pos2(b.max.x - l, b.min.y)], st);
    p.line_segment([b.right_top(), pos2(b.max.x, b.min.y + l)], st);
    p.line_segment([b.left_bottom(), pos2(b.min.x + l, b.max.y)], st);
    p.line_segment([b.left_bottom(), pos2(b.min.x, b.max.y - l)], st);
    p.line_segment([b.right_bottom(), pos2(b.max.x - l, b.max.y)], st);
    p.line_segment([b.right_bottom(), pos2(b.max.x, b.max.y - l)], st);
}

pub(super) fn paint_volume_icon(p: &Painter, r: Rect, col: Color32, muted: bool, danger: Color32) {
    let c = r.center();
    let poly = vec![
        pos2(c.x - 5.5, c.y - 2.0),
        pos2(c.x - 2.5, c.y - 2.0),
        pos2(c.x + 1.0, c.y - 5.0),
        pos2(c.x + 1.0, c.y + 5.0),
        pos2(c.x - 2.5, c.y + 2.0),
        pos2(c.x - 5.5, c.y + 2.0),
    ];
    p.add(Shape::convex_polygon(poly, col, Stroke::NONE));
    if muted {
        p.line_segment(
            [pos2(c.x + 3.0, c.y - 3.0), pos2(c.x + 6.5, c.y + 3.0)],
            Stroke::new(1.25, danger),
        );
    } else {
        p.line_segment(
            [pos2(c.x + 3.5, c.y - 2.5), pos2(c.x + 4.8, c.y)],
            Stroke::new(1.2, col),
        );
        p.line_segment(
            [pos2(c.x + 4.8, c.y), pos2(c.x + 3.5, c.y + 2.5)],
            Stroke::new(1.2, col),
        );
    }
}

pub(super) fn paint_lock_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let body = Rect::from_center_size(pos2(c.x, c.y + 1.8), Vec2::new(7.0, 5.5));
    p.rect_stroke(
        body,
        CornerRadius::same(1),
        Stroke::new(1.1, col),
        StrokeKind::Inside,
    );
    p.circle_stroke(pos2(c.x, c.y - 1.5), 2.1, Stroke::new(1.0, col));
}

pub(super) fn paint_eye_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let pts = vec![
        pos2(c.x - 5.5, c.y),
        pos2(c.x - 2.5, c.y - 3.2),
        pos2(c.x + 2.5, c.y - 3.2),
        pos2(c.x + 5.5, c.y),
        pos2(c.x + 2.5, c.y + 3.2),
        pos2(c.x - 2.5, c.y + 3.2),
    ];
    p.add(Shape::closed_line(pts, Stroke::new(1.1, col)));
    p.circle_filled(c, 1.5, col);
}

pub(super) fn paint_mic_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let cap = Rect::from_center_size(pos2(c.x, c.y - 1.5), Vec2::new(4.2, 6.2));
    p.rect_stroke(
        cap,
        CornerRadius::same(2),
        Stroke::new(1.1, col),
        StrokeKind::Inside,
    );
    p.line_segment(
        [pos2(c.x, c.y + 2.2), pos2(c.x, c.y + 4.8)],
        Stroke::new(1.1, col),
    );
    p.line_segment(
        [pos2(c.x - 2.8, c.y + 4.8), pos2(c.x + 2.8, c.y + 4.8)],
        Stroke::new(1.1, col),
    );
}

pub(super) fn paint_magnet_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let st = Stroke::new(1.3, col);
    p.line_segment([pos2(c.x - 3.8, c.y - 4.0), pos2(c.x - 3.8, c.y + 1.5)], st);
    p.line_segment([pos2(c.x + 3.8, c.y - 4.0), pos2(c.x + 3.8, c.y + 1.5)], st);
    p.line_segment([pos2(c.x - 3.8, c.y + 1.5), pos2(c.x - 2.0, c.y + 4.0)], st);
    p.line_segment([pos2(c.x - 2.0, c.y + 4.0), pos2(c.x + 2.0, c.y + 4.0)], st);
    p.line_segment([pos2(c.x + 2.0, c.y + 4.0), pos2(c.x + 3.8, c.y + 1.5)], st);
    p.line_segment([pos2(c.x - 4.6, c.y - 4.0), pos2(c.x - 3.0, c.y - 4.0)], st);
    p.line_segment([pos2(c.x + 3.0, c.y - 4.0), pos2(c.x + 4.6, c.y - 4.0)], st);
}

pub(super) fn paint_link_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let st = Stroke::new(1.2, col);
    p.rect_stroke(
        Rect::from_center_size(pos2(c.x - 2.4, c.y), Vec2::new(6.0, 3.6)),
        CornerRadius::same(2),
        st,
        StrokeKind::Inside,
    );
    p.rect_stroke(
        Rect::from_center_size(pos2(c.x + 2.4, c.y), Vec2::new(6.0, 3.6)),
        CornerRadius::same(2),
        st,
        StrokeKind::Inside,
    );
}

pub(super) fn paint_marker_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let poly = vec![
        pos2(c.x - 3.5, c.y - 4.5),
        pos2(c.x + 3.5, c.y - 4.5),
        pos2(c.x + 3.5, c.y + 1.0),
        pos2(c.x, c.y + 5.0),
        pos2(c.x - 3.5, c.y + 1.0),
    ];
    p.add(Shape::closed_line(poly, Stroke::new(1.2, col)));
}

pub(super) fn paint_loop_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let st = Stroke::new(1.25, col);
    p.rect_stroke(
        Rect::from_center_size(c, Vec2::new(10.0, 6.5)),
        CornerRadius::same(3),
        st,
        StrokeKind::Inside,
    );
    p.line_segment([pos2(c.x + 1.5, c.y - 5.2), pos2(c.x + 4.0, c.y - 3.2)], st);
    p.line_segment([pos2(c.x + 1.5, c.y - 1.2), pos2(c.x + 4.0, c.y - 3.2)], st);
}

pub(super) fn paint_view_mode_icon(p: &Painter, r: Rect, col: Color32, mode: u8) {
    let c = r.center();
    let st = Stroke::new(1.15, col);
    match mode {
        0 => {
            for dy in [-3.5, 0.0, 3.5] {
                p.line_segment([pos2(c.x - 5.0, c.y + dy), pos2(c.x + 5.0, c.y + dy)], st);
            }
        }
        1 => {
            for dx in [-3.2, 1.0] {
                for dy in [-3.2, 1.0] {
                    p.rect_stroke(
                        Rect::from_min_size(pos2(c.x + dx, c.y + dy), Vec2::splat(3.0)),
                        CornerRadius::ZERO,
                        st,
                        StrokeKind::Inside,
                    );
                }
            }
        }
        _ => {
            p.rect_stroke(
                Rect::from_min_size(pos2(c.x - 4.5, c.y - 3.5), Vec2::new(4.5, 4.0)),
                CornerRadius::ZERO,
                st,
                StrokeKind::Inside,
            );
            p.rect_stroke(
                Rect::from_min_size(pos2(c.x - 0.5, c.y - 0.5), Vec2::new(5.0, 4.0)),
                CornerRadius::ZERO,
                st,
                StrokeKind::Inside,
            );
        }
    }
}

pub(super) fn paint_camera_icon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let st = Stroke::new(1.15, col);
    p.rect_stroke(
        Rect::from_center_size(pos2(c.x, c.y + 0.8), Vec2::new(11.0, 7.2)),
        CornerRadius::same(1),
        st,
        StrokeKind::Inside,
    );
    p.circle_stroke(pos2(c.x, c.y + 0.8), 2.1, st);
    p.line_segment([pos2(c.x - 2.4, c.y - 3.0), pos2(c.x + 2.4, c.y - 3.0)], st);
}
