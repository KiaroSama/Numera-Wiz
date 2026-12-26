//! DPI-independent vector icons for timeline tools, transport controls, and studio chrome.
use super::studio_dock::TimelineTool;
use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2, pos2};
use std::f32::consts::TAU;

/// Paint a crisp 18x18-normalized vector icon for any timeline tool.
/// Matches the clean minimalist tool-rail silhouette with optional disclosure triangles.
pub(super) fn paint_tool_icon(
    p: &Painter,
    rect: Rect,
    tool: TimelineTool,
    color: Color32,
    alt_held: bool,
) {
    let c = rect.center();
    let s = (rect.width().min(rect.height()) * 0.41).max(6.0);
    let sw = (s * 0.16).clamp(1.2, 2.0);
    let stroke = Stroke::new(sw, color);
    let pt = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);

    match tool {
        TimelineTool::Select => {
            // Solid crisp pointer arrow
            let pts = vec![
                pt(-0.46, -0.82),
                pt(-0.46, 0.72),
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
            // Pointer arrow + double forward chevrons (`>>`)
            let pts = vec![
                pt(-0.62, -0.76),
                pt(-0.62, 0.56),
                pt(-0.34, 0.28),
                pt(-0.12, 0.68),
                pt(0.04, 0.58),
                pt(-0.18, 0.18),
                pt(0.18, 0.18),
            ];
            p.add(eframe::egui::Shape::convex_polygon(
                pts,
                color,
                Stroke::NONE,
            ));
            for dx in [0.16_f32, 0.48] {
                p.line_segment([pt(dx, -0.34), pt(dx + 0.26, -0.08)], stroke);
                p.line_segment([pt(dx + 0.26, -0.08), pt(dx, 0.18)], stroke);
            }
        }
        TimelineTool::Ripple => {
            // Square bracket `[` + trim arrow
            p.line_segment([pt(-0.28, -0.72), pt(-0.28, 0.72)], stroke);
            p.line_segment([pt(-0.28, -0.72), pt(-0.64, -0.72)], stroke);
            p.line_segment([pt(-0.28, 0.72), pt(-0.64, 0.72)], stroke);
            p.line_segment([pt(0.02, 0.0), pt(0.74, 0.0)], stroke);
            p.line_segment([pt(0.42, -0.32), pt(0.75, 0.0)], stroke);
            p.line_segment([pt(0.42, 0.32), pt(0.75, 0.0)], stroke);
        }
        TimelineTool::Roll => {
            // Center cut bar with opposing trim arrows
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
            p.line_segment([pt(-0.68, -0.70), pt(-0.68, 0.70)], stroke);
            p.line_segment([pt(0.68, -0.70), pt(0.68, 0.70)], stroke);
            p.line_segment([pt(-0.44, 0.0), pt(0.44, 0.0)], stroke);
            p.line_segment([pt(-0.20, -0.26), pt(-0.46, 0.0)], stroke);
            p.line_segment([pt(-0.20, 0.26), pt(-0.46, 0.0)], stroke);
            p.line_segment([pt(0.20, -0.26), pt(0.46, 0.0)], stroke);
            p.line_segment([pt(0.20, 0.26), pt(0.46, 0.0)], stroke);
        }
        TimelineTool::Razor => {
            // Horizontal double-edge razor blade with side notches and keyhole slot
            let blade = vec![
                pt(-0.78, -0.44),
                pt(0.78, -0.44),
                pt(0.78, -0.14),
                pt(0.62, -0.14),
                pt(0.62, 0.14),
                pt(0.78, 0.14),
                pt(0.78, 0.44),
                pt(-0.78, 0.44),
                pt(-0.78, 0.14),
                pt(-0.62, 0.14),
                pt(-0.62, -0.14),
                pt(-0.78, -0.14),
            ];
            p.add(eframe::egui::Shape::closed_line(blade, stroke));
            // Center keyhole slot
            p.line_segment([pt(-0.34, 0.0), pt(0.34, 0.0)], stroke);
            p.circle_stroke(pt(0.0, 0.0), s * 0.16, stroke);
        }
        TimelineTool::Slip => {
            // Vertical bounds `| [< >] |`
            p.line_segment([pt(-0.80, -0.64), pt(-0.80, 0.64)], stroke);
            p.line_segment([pt(0.80, -0.64), pt(0.80, 0.64)], stroke);
            let inner = Rect::from_min_max(pt(-0.52, -0.42), pt(0.52, 0.42));
            p.rect_stroke(inner, 1.0, stroke, eframe::egui::StrokeKind::Middle);
            p.line_segment([pt(-0.18, -0.20), pt(-0.34, 0.0)], stroke);
            p.line_segment([pt(-0.34, 0.0), pt(-0.18, 0.20)], stroke);
            p.line_segment([pt(0.18, -0.20), pt(0.34, 0.0)], stroke);
            p.line_segment([pt(0.34, 0.0), pt(0.18, 0.20)], stroke);
        }
        TimelineTool::Slide => {
            // Side bars with filled center box
            p.line_segment([pt(-0.74, -0.64), pt(-0.74, 0.64)], stroke);
            p.line_segment([pt(0.74, -0.64), pt(0.74, 0.64)], stroke);
            let inner = Rect::from_min_max(pt(-0.36, -0.42), pt(0.36, 0.42));
            p.rect_filled(inner, 1.0, color.gamma_multiply(0.30));
            p.rect_stroke(inner, 1.0, stroke, eframe::egui::StrokeKind::Middle);
        }
        TimelineTool::Hand => {
            // Outlined open 5-finger palm
            for (fx, top) in [(-0.34, -0.58), (-0.10, -0.80), (0.14, -0.76), (0.38, -0.52)] {
                p.line_segment([pt(fx, top), pt(fx, 0.08)], stroke);
                p.circle_stroke(pt(fx, top), sw * 0.55, Stroke::new(sw * 0.7, color));
            }
            p.line_segment([pt(-0.38, 0.16), pt(-0.68, -0.18)], stroke);
            let palm = vec![
                pt(-0.42, 0.06),
                pt(0.46, 0.06),
                pt(0.46, 0.46),
                pt(0.24, 0.76),
                pt(-0.22, 0.76),
                pt(-0.42, 0.44),
            ];
            p.add(eframe::egui::Shape::closed_line(palm, stroke));
        }
        TimelineTool::Zoom => {
            // Crisp magnifying lens with live `+` / `-` glyph toggled by `Alt`
            let center = pt(-0.14, -0.14);
            let r = s * 0.56;
            p.circle_stroke(center, r, Stroke::new(sw * 1.15, color));
            p.line_segment(
                [
                    pos2(center.x + r * 0.72, center.y + r * 0.72),
                    pt(0.78, 0.78),
                ],
                Stroke::new(sw * 1.45, color),
            );
            let arm = r * 0.50;
            p.line_segment(
                [
                    pos2(center.x - arm, center.y),
                    pos2(center.x + arm, center.y),
                ],
                Stroke::new(sw * 1.15, color),
            );
            if !alt_held {
                p.line_segment(
                    [
                        pos2(center.x, center.y - arm),
                        pos2(center.x, center.y + arm),
                    ],
                    Stroke::new(sw * 1.15, color),
                );
            }
        }
    }

    // Bottom-right corner disclosure triangle for expandable tools
    if matches!(
        tool,
        TimelineTool::TrackSelect | TimelineTool::Ripple | TimelineTool::Razor | TimelineTool::Slip
    ) {
        let br = rect.max - Vec2::new(2.5, 2.5);
        p.add(eframe::egui::Shape::convex_polygon(
            vec![br, br - Vec2::new(4.0, 0.0), br - Vec2::new(0.0, 4.0)],
            color.gamma_multiply(0.72),
            Stroke::NONE,
        ));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChromeIcon {
    Sun,
    Moon,
    Gear,
    Help,
}

/// Crisp header chrome icons matching the clean minimalist toolbar language.
pub(super) fn paint_chrome_icon(p: &Painter, rect: Rect, icon: ChromeIcon, color: Color32) {
    let c = rect.center();
    let s = (rect.width().min(rect.height()) * 0.36).max(5.0);
    let sw = (s * 0.22).clamp(1.2, 1.8);
    let stroke = Stroke::new(sw, color);
    match icon {
        ChromeIcon::Sun => {
            p.circle_stroke(c, s * 0.48, stroke);
            for i in 0..8 {
                let a = (i as f32 / 8.0) * TAU;
                let dir = Vec2::new(a.cos(), a.sin());
                p.line_segment([c + dir * (s * 0.72), c + dir * (s * 1.02)], stroke);
            }
        }
        ChromeIcon::Moon => {
            let pts: Vec<Pos2> = (0..12)
                .map(|i| {
                    let a = -1.2 + (i as f32 / 11.0) * 4.4;
                    c + Vec2::new(a.cos(), a.sin()) * (s * 0.80)
                })
                .collect();
            p.add(eframe::egui::Shape::line(pts, stroke));
            let inner: Vec<Pos2> = (0..10)
                .map(|i| {
                    let a = -0.9 + (i as f32 / 9.0) * 3.8;
                    c + Vec2::new(s * 0.30, -s * 0.14) + Vec2::new(a.cos(), a.sin()) * (s * 0.56)
                })
                .collect();
            p.add(eframe::egui::Shape::line(
                inner,
                Stroke::new(sw * 0.9, color),
            ));
        }
        ChromeIcon::Gear => {
            p.circle_stroke(c, s * 0.56, stroke);
            p.circle_stroke(c, s * 0.22, stroke);
            for i in 0..8 {
                let a = (i as f32 / 8.0) * TAU;
                let dir = Vec2::new(a.cos(), a.sin());
                p.line_segment([c + dir * (s * 0.56), c + dir * (s * 0.92)], stroke);
            }
        }
        ChromeIcon::Help => {
            p.circle_stroke(c, s * 0.88, stroke);
            p.text(
                c,
                eframe::egui::Align2::CENTER_CENTER,
                "?",
                eframe::egui::FontId::new(
                    s * 1.45,
                    eframe::egui::FontFamily::Name("SemiBold".into()),
                ),
                color,
            );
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
