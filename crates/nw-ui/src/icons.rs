//! DPI-independent vector icons for timeline tools, transport controls, and studio chrome.
use super::filmcraft_dock::TimelineTool;
use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2, pos2};

/// Paint a crisp 18x18-normalized vector icon for any timeline tool.
/// When `tool == TimelineTool::Zoom`, `alt_held` switches the lens glyph between `+` and `-`.
pub(super) fn paint_tool_icon(
    p: &Painter,
    rect: Rect,
    tool: TimelineTool,
    color: Color32,
    alt_held: bool,
) {
    let c = rect.center();
    let s = (rect.width().min(rect.height()) * 0.42).max(6.0);
    let sw = (s * 0.16).clamp(1.2, 2.0);
    let stroke = Stroke::new(sw, color);
    let pt = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);

    match tool {
        TimelineTool::Select => {
            let pts = vec![
                pt(-0.45, -0.82),
                pt(-0.45, 0.72),
                pt(-0.08, 0.36),
                pt(0.22, 0.85),
                pt(0.42, 0.74),
                pt(0.14, 0.25),
                pt(0.58, 0.25),
            ];
            p.add(eframe::egui::Shape::convex_polygon(
                pts,
                color,
                Stroke::NONE,
            ));
        }
        TimelineTool::TrackSelect => {
            // Double forward arrow bars
            for dx in [-0.36_f32, 0.18] {
                p.add(eframe::egui::Shape::convex_polygon(
                    vec![
                        pt(dx - 0.15, -0.58),
                        pt(dx + 0.42, 0.0),
                        pt(dx - 0.15, 0.58),
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
            p.line_segment([pt(-0.72, -0.68), pt(-0.72, 0.68)], stroke);
        }
        TimelineTool::Ripple => {
            // Bracket bar + left/right trim arrow
            p.line_segment([pt(-0.22, -0.72), pt(-0.22, 0.72)], stroke);
            p.line_segment([pt(-0.22, -0.72), pt(-0.62, -0.72)], stroke);
            p.line_segment([pt(-0.22, 0.72), pt(-0.62, 0.72)], stroke);
            p.line_segment([pt(0.05, 0.0), pt(0.75, 0.0)], stroke);
            p.line_segment([pt(0.45, -0.32), pt(0.76, 0.0)], stroke);
            p.line_segment([pt(0.45, 0.32), pt(0.76, 0.0)], stroke);
        }
        TimelineTool::Roll => {
            // Center split bar with arrows pushing both sides
            p.line_segment([pt(0.0, -0.75), pt(0.0, 0.75)], stroke);
            p.line_segment([pt(-0.78, 0.0), pt(-0.20, 0.0)], stroke);
            p.line_segment([pt(-0.48, -0.28), pt(-0.78, 0.0)], stroke);
            p.line_segment([pt(-0.48, 0.28), pt(-0.78, 0.0)], stroke);
            p.line_segment([pt(0.20, 0.0), pt(0.78, 0.0)], stroke);
            p.line_segment([pt(0.48, -0.28), pt(0.78, 0.0)], stroke);
            p.line_segment([pt(0.48, 0.28), pt(0.78, 0.0)], stroke);
        }
        TimelineTool::RateStretch => {
            // Vertical bounds + horizontal stretch arrow
            p.line_segment([pt(-0.68, -0.7), pt(-0.68, 0.7)], stroke);
            p.line_segment([pt(0.68, -0.7), pt(0.68, 0.7)], stroke);
            p.line_segment([pt(-0.44, 0.0), pt(0.44, 0.0)], stroke);
            p.line_segment([pt(-0.20, -0.26), pt(-0.46, 0.0)], stroke);
            p.line_segment([pt(-0.20, 0.26), pt(-0.46, 0.0)], stroke);
            p.line_segment([pt(0.20, -0.26), pt(0.46, 0.0)], stroke);
            p.line_segment([pt(0.20, 0.26), pt(0.46, 0.0)], stroke);
        }
        TimelineTool::Razor => {
            // Diagonal razor blade with center notch
            let blade = vec![
                pt(-0.55, -0.72),
                pt(0.55, -0.72),
                pt(0.55, 0.72),
                pt(-0.55, 0.72),
            ];
            p.add(eframe::egui::Shape::closed_line(blade, stroke));
            p.line_segment([pt(-0.32, 0.0), pt(0.32, 0.0)], stroke);
            p.circle_filled(pt(-0.28, 0.0), s * 0.12, color);
            p.circle_filled(pt(0.28, 0.0), s * 0.12, color);
            p.line_segment([pt(0.0, -0.45), pt(0.0, 0.45)], stroke);
        }
        TimelineTool::Slip => {
            // Clip frame with sliding inner arrows
            let frame = Rect::from_min_max(pt(-0.66, -0.56), pt(0.66, 0.56));
            p.rect_stroke(frame, 1.0, stroke, eframe::egui::StrokeKind::Middle);
            p.line_segment([pt(-0.38, 0.0), pt(0.38, 0.0)], stroke);
            p.line_segment([pt(-0.18, -0.22), pt(-0.40, 0.0)], stroke);
            p.line_segment([pt(-0.18, 0.22), pt(-0.40, 0.0)], stroke);
            p.line_segment([pt(0.18, -0.22), pt(0.40, 0.0)], stroke);
            p.line_segment([pt(0.18, 0.22), pt(0.40, 0.0)], stroke);
        }
        TimelineTool::Slide => {
            // Side bars with sliding center box
            p.line_segment([pt(-0.74, -0.64), pt(-0.74, 0.64)], stroke);
            p.line_segment([pt(0.74, -0.64), pt(0.74, 0.64)], stroke);
            let inner = Rect::from_min_max(pt(-0.36, -0.42), pt(0.36, 0.42));
            p.rect_filled(inner, 1.0, color.gamma_multiply(0.32));
            p.rect_stroke(inner, 1.0, stroke, eframe::egui::StrokeKind::Middle);
        }
        TimelineTool::Hand => {
            // Clean palm + four fingers
            for (fx, top) in [(-0.42, -0.58), (-0.14, -0.78), (0.14, -0.72), (0.42, -0.52)] {
                p.line_segment([pt(fx, top), pt(fx, 0.16)], Stroke::new(sw * 1.05, color));
            }
            p.line_segment([pt(-0.42, 0.12), pt(-0.68, -0.18)], stroke);
            let palm = Rect::from_min_max(pt(-0.45, 0.04), pt(0.46, 0.70));
            p.rect_filled(palm, 2.5, color);
        }
        TimelineTool::Zoom => {
            let center = pt(-0.14, -0.14);
            let r = s * 0.56;
            p.circle_stroke(center, r, Stroke::new(sw * 1.15, color));
            // Handle
            p.line_segment(
                [
                    pos2(center.x + r * 0.72, center.y + r * 0.72),
                    pt(0.78, 0.78),
                ],
                Stroke::new(sw * 1.45, color),
            );
            // Live `+` (zoom in) or `-` (Alt held: zoom out) inside the lens!
            let arm = r * 0.52;
            p.line_segment(
                [
                    pos2(center.x - arm, center.y),
                    pos2(center.x + arm, center.y),
                ],
                Stroke::new(sw * 1.1, color),
            );
            if !alt_held {
                p.line_segment(
                    [
                        pos2(center.x, center.y - arm),
                        pos2(center.x, center.y + arm),
                    ],
                    Stroke::new(sw * 1.1, color),
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TransportIcon {
    First,
    StepBack,
    Play,
    Pause,
    StepForward,
    Last,
    MarkIn,
    MarkOut,
    SafeMargins,
}

pub(super) fn paint_transport_icon(p: &Painter, rect: Rect, icon: TransportIcon, color: Color32) {
    let c = rect.center();
    let s = (rect.width().min(rect.height()) * 0.36).max(5.0);
    let sw = (s * 0.24).clamp(1.2, 2.0);
    let stroke = Stroke::new(sw, color);
    let pt = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);

    match icon {
        TransportIcon::First => {
            p.line_segment([pt(-0.62, -0.7), pt(-0.62, 0.7)], stroke);
            p.add(eframe::egui::Shape::convex_polygon(
                vec![pt(0.58, -0.68), pt(-0.38, 0.0), pt(0.58, 0.68)],
                color,
                Stroke::NONE,
            ));
        }
        TransportIcon::StepBack => {
            p.line_segment([pt(-0.48, -0.65), pt(-0.48, 0.65)], stroke);
            p.add(eframe::egui::Shape::convex_polygon(
                vec![pt(0.50, -0.62), pt(-0.22, 0.0), pt(0.50, 0.62)],
                color,
                Stroke::NONE,
            ));
        }
        TransportIcon::Play => {
            p.add(eframe::egui::Shape::convex_polygon(
                vec![pt(-0.46, -0.75), pt(0.68, 0.0), pt(-0.46, 0.75)],
                color,
                Stroke::NONE,
            ));
        }
        TransportIcon::Pause => {
            let l = Rect::from_min_max(pt(-0.56, -0.72), pt(-0.14, 0.72));
            let r = Rect::from_min_max(pt(0.14, -0.72), pt(0.56, 0.72));
            p.rect_filled(l, 1.0, color);
            p.rect_filled(r, 1.0, color);
        }
        TransportIcon::StepForward => {
            p.line_segment([pt(0.48, -0.65), pt(0.48, 0.65)], stroke);
            p.add(eframe::egui::Shape::convex_polygon(
                vec![pt(-0.50, -0.62), pt(0.22, 0.0), pt(-0.50, 0.62)],
                color,
                Stroke::NONE,
            ));
        }
        TransportIcon::Last => {
            p.line_segment([pt(0.62, -0.7), pt(0.62, 0.7)], stroke);
            p.add(eframe::egui::Shape::convex_polygon(
                vec![pt(-0.58, -0.68), pt(0.38, 0.0), pt(-0.58, 0.68)],
                color,
                Stroke::NONE,
            ));
        }
        TransportIcon::MarkIn => {
            p.line_segment([pt(0.35, -0.75), pt(-0.30, -0.75)], stroke);
            p.line_segment([pt(-0.30, -0.75), pt(-0.30, 0.75)], stroke);
            p.line_segment([pt(-0.30, 0.75), pt(0.35, 0.75)], stroke);
        }
        TransportIcon::MarkOut => {
            p.line_segment([pt(-0.35, -0.75), pt(0.30, -0.75)], stroke);
            p.line_segment([pt(0.30, -0.75), pt(0.30, 0.75)], stroke);
            p.line_segment([pt(0.30, 0.75), pt(-0.35, 0.75)], stroke);
        }
        TransportIcon::SafeMargins => {
            let outer = Rect::from_min_max(pt(-0.78, -0.62), pt(0.78, 0.62));
            let inner = Rect::from_min_max(pt(-0.46, -0.38), pt(0.46, 0.38));
            p.rect_stroke(outer, 1.0, stroke, eframe::egui::StrokeKind::Middle);
            p.rect_stroke(inner, 0.5, stroke, eframe::egui::StrokeKind::Middle);
        }
    }
}

/// Floating magnifying glass cursor badge painted near the pointer when Zoom tool is active.
pub(super) fn paint_zoom_cursor_badge(p: &Painter, pointer: Pos2, alt_held: bool, accent: Color32) {
    let badge = Rect::from_center_size(pointer + Vec2::new(16.0, 16.0), Vec2::splat(24.0));
    p.circle_filled(
        badge.center(),
        12.0,
        Color32::from_rgba_unmultiplied(16, 18, 24, 235),
    );
    p.circle_stroke(badge.center(), 12.0, Stroke::new(1.5, accent));
    paint_tool_icon(
        p,
        badge.shrink(3.0),
        TimelineTool::Zoom,
        Color32::WHITE,
        alt_held,
    );
}
