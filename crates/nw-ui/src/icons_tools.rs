//! Exact vector icon renderer for the 17 grouped NLE tools, amber bin folders, and header chrome glyphs.

use eframe::egui::{Color32, CornerRadius, Painter, Rect, Stroke, StrokeKind, Vec2, pos2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolId {
    Selection,
    TrackSelectForward,
    TrackSelectBackward,
    Ripple,
    Rolling,
    RateStretch,
    Remix,
    Razor,
    Slip,
    Slide,
    Pen,
    Rectangle,
    Ellipse,
    Hand,
    Zoom,
    Type,
    VerticalType,
}

impl ToolId {
    pub(super) const GROUPS: [&'static [Self]; 9] = [
        &[Self::Selection],
        &[Self::TrackSelectForward, Self::TrackSelectBackward],
        &[Self::Ripple, Self::Rolling, Self::RateStretch, Self::Remix],
        &[Self::Razor],
        &[Self::Slip, Self::Slide],
        &[Self::Pen],
        &[Self::Rectangle, Self::Ellipse],
        &[Self::Hand, Self::Zoom],
        &[Self::Type, Self::VerticalType],
    ];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Selection => "Selection Tool",
            Self::TrackSelectForward => "Track Select Forward Tool",
            Self::TrackSelectBackward => "Track Select Backward Tool",
            Self::Ripple => "Ripple Edit Tool",
            Self::Rolling => "Rolling Edit Tool",
            Self::RateStretch => "Rate Stretch Tool",
            Self::Remix => "Remix Tool",
            Self::Razor => "Razor Tool",
            Self::Slip => "Slip Tool",
            Self::Slide => "Slide Tool",
            Self::Pen => "Pen Tool",
            Self::Rectangle => "Rectangle Tool",
            Self::Ellipse => "Ellipse Tool",
            Self::Hand => "Hand Tool",
            Self::Zoom => "Zoom Tool",
            Self::Type => "Type Tool",
            Self::VerticalType => "Vertical Type Tool",
        }
    }

    pub(super) const fn shortcut(self) -> &'static str {
        match self {
            Self::Selection => "V",
            Self::TrackSelectForward => "A",
            Self::TrackSelectBackward => "Shift+A",
            Self::Ripple => "B",
            Self::Rolling => "N",
            Self::RateStretch => "R",
            Self::Remix => "",
            Self::Razor => "C",
            Self::Slip => "Y",
            Self::Slide => "U",
            Self::Pen => "P",
            Self::Rectangle => "",
            Self::Ellipse => "",
            Self::Hand => "H",
            Self::Zoom => "Z",
            Self::Type => "T",
            Self::VerticalType => "",
        }
    }

    pub(super) const fn hint(self) -> &'static str {
        match self {
            Self::Selection => {
                "Click to select, or click in empty space and drag to marquee select. Use Shift, Alt, and Ctrl for other options."
            }
            Self::TrackSelectForward => {
                "Click to select all clips from that point forward on every unlocked track. Hold Shift for one track."
            }
            Self::TrackSelectBackward => {
                "Click to select all clips from that point backward on every unlocked track."
            }
            Self::Ripple => {
                "Drag a clip edge to trim and ripple downstream clips to close or open gaps."
            }
            Self::Rolling => "Drag the cut between two adjacent clips to move the edit point.",
            Self::RateStretch => {
                "Drag a clip edge to speed up or slow down the clip to fit the new duration."
            }
            Self::Remix => "Drag an audio clip edge to retarget its duration smoothly.",
            Self::Razor => {
                "Click a clip on the timeline to split it at that frame. Hold Shift to split all tracks."
            }
            Self::Slip => {
                "Drag inside a clip to shift its source In/Out points without moving it on the timeline."
            }
            Self::Slide => "Drag a clip horizontally to move it while trimming neighboring clips.",
            Self::Pen => "Click to add mask or opacity keyframes and adjust rubber-band curves.",
            Self::Rectangle => "Drag on the Program monitor to add a rectangle graphic layer.",
            Self::Ellipse => "Drag on the Program monitor to add an ellipse graphic layer.",
            Self::Hand => "Drag horizontally or vertically to pan the timeline viewport.",
            Self::Zoom => "Click to zoom in around the pointer. Hold Alt to zoom out (-).",
            Self::Type => "Click on the Program monitor to add horizontal title text.",
            Self::VerticalType => "Click on the Program monitor to add vertical title text.",
        }
    }
}

pub(super) fn paint_tool_glyph(
    painter: &Painter,
    rect: Rect,
    tool: ToolId,
    color: Color32,
    alt_held: bool,
) {
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.42).max(5.0);
    let pt = |x: f32, y: f32| pos2(c.x + x * r, c.y + y * r);
    let st = Stroke::new(1.35, color);
    let thin = Stroke::new(1.1, color);

    match tool {
        ToolId::Selection => {
            // Crisp Premiere/NLE angled arrow pointer
            let arrow = vec![
                pt(-0.42, -0.78),
                pt(-0.42, 0.56),
                pt(-0.08, 0.25),
                pt(0.18, 0.78),
                pt(0.40, 0.67),
                pt(0.14, 0.14),
                pt(0.56, 0.14),
            ];
            painter.add(eframe::egui::Shape::convex_polygon(
                arrow,
                color,
                Stroke::NONE,
            ));
        }
        ToolId::TrackSelectForward => {
            // Vertical bar + double right chevrons
            painter.line_segment([pt(-0.78, -0.58), pt(-0.78, 0.58)], st);
            painter.line_segment([pt(-0.78, 0.0), pt(0.08, 0.0)], st);
            painter.line_segment([pt(-0.22, -0.34), pt(0.12, 0.0)], st);
            painter.line_segment([pt(-0.22, 0.34), pt(0.12, 0.0)], st);
            painter.line_segment([pt(0.28, -0.44), pt(0.72, 0.0)], st);
            painter.line_segment([pt(0.28, 0.44), pt(0.72, 0.0)], st);
        }
        ToolId::TrackSelectBackward => {
            painter.line_segment([pt(0.78, -0.58), pt(0.78, 0.58)], st);
            painter.line_segment([pt(0.78, 0.0), pt(-0.08, 0.0)], st);
            painter.line_segment([pt(0.22, -0.34), pt(-0.12, 0.0)], st);
            painter.line_segment([pt(0.22, 0.34), pt(-0.12, 0.0)], st);
            painter.line_segment([pt(-0.28, -0.44), pt(-0.72, 0.0)], st);
            painter.line_segment([pt(-0.28, 0.44), pt(-0.72, 0.0)], st);
        }
        ToolId::Ripple => {
            // Vertical bar + left bracket + right arrow
            painter.line_segment([pt(-0.15, -0.72), pt(-0.15, 0.72)], st);
            painter.line_segment([pt(-0.15, -0.72), pt(-0.55, -0.72)], st);
            painter.line_segment([pt(-0.15, 0.72), pt(-0.55, 0.72)], st);
            painter.line_segment([pt(0.12, 0.0), pt(0.72, 0.0)], st);
            painter.line_segment([pt(0.42, -0.30), pt(0.72, 0.0)], st);
            painter.line_segment([pt(0.42, 0.30), pt(0.72, 0.0)], st);
        }
        ToolId::Rolling => {
            // Vertical edit line + opposing arrows
            painter.line_segment([pt(0.0, -0.74), pt(0.0, 0.74)], st);
            painter.line_segment([pt(-0.22, 0.0), pt(-0.72, 0.0)], thin);
            painter.line_segment([pt(-0.46, -0.26), pt(-0.72, 0.0)], thin);
            painter.line_segment([pt(-0.46, 0.26), pt(-0.72, 0.0)], thin);
            painter.line_segment([pt(0.22, 0.0), pt(0.72, 0.0)], thin);
            painter.line_segment([pt(0.46, -0.26), pt(0.72, 0.0)], thin);
            painter.line_segment([pt(0.46, 0.26), pt(0.72, 0.0)], thin);
        }
        ToolId::RateStretch => {
            // Left/right arrows + speed bars
            painter.line_segment([pt(-0.72, -0.58), pt(-0.72, 0.58)], st);
            painter.line_segment([pt(0.72, -0.58), pt(0.72, 0.58)], st);
            painter.line_segment([pt(-0.48, 0.0), pt(0.48, 0.0)], thin);
            painter.line_segment([pt(-0.24, -0.26), pt(-0.50, 0.0)], thin);
            painter.line_segment([pt(-0.24, 0.26), pt(-0.50, 0.0)], thin);
            painter.line_segment([pt(0.24, -0.26), pt(0.50, 0.0)], thin);
            painter.line_segment([pt(0.24, 0.26), pt(0.50, 0.0)], thin);
        }
        ToolId::Remix => {
            // Audio waveform bars with bracket
            for (x, h) in [
                (-0.55, 0.35),
                (-0.25, 0.65),
                (0.05, 0.45),
                (0.35, 0.72),
                (0.62, 0.3),
            ] {
                painter.line_segment([pt(x, -h), pt(x, h)], st);
            }
        }
        ToolId::Razor => {
            // Double-edge razor blade outline with central slot (matching reference rail)
            let box_r = Rect::from_min_max(pt(-0.72, -0.44), pt(0.72, 0.44));
            painter.rect_stroke(box_r, CornerRadius::same(1), st, StrokeKind::Middle);
            painter.line_segment([pt(-0.44, 0.0), pt(0.44, 0.0)], thin);
            painter.circle_filled(pt(-0.44, 0.0), r * 0.10, color);
            painter.circle_filled(pt(0.44, 0.0), r * 0.10, color);
        }
        ToolId::Slip => {
            // ][ brackets around inner arrows
            painter.line_segment([pt(-0.62, -0.62), pt(-0.62, 0.62)], st);
            painter.line_segment([pt(-0.62, -0.62), pt(-0.82, -0.62)], st);
            painter.line_segment([pt(-0.62, 0.62), pt(-0.82, 0.62)], st);
            painter.line_segment([pt(0.62, -0.62), pt(0.62, 0.62)], st);
            painter.line_segment([pt(0.62, -0.62), pt(0.82, -0.62)], st);
            painter.line_segment([pt(0.62, 0.62), pt(0.82, 0.62)], st);
            painter.line_segment([pt(-0.40, 0.0), pt(0.40, 0.0)], thin);
            painter.line_segment([pt(-0.18, -0.22), pt(-0.40, 0.0)], thin);
            painter.line_segment([pt(-0.18, 0.22), pt(-0.40, 0.0)], thin);
            painter.line_segment([pt(0.18, -0.22), pt(0.40, 0.0)], thin);
            painter.line_segment([pt(0.18, 0.22), pt(0.40, 0.0)], thin);
        }
        ToolId::Slide => {
            let box_r = Rect::from_min_max(pt(-0.42, -0.44), pt(0.42, 0.44));
            painter.rect_stroke(box_r, CornerRadius::ZERO, st, StrokeKind::Middle);
            painter.line_segment([pt(-0.78, 0.0), pt(-0.56, 0.0)], st);
            painter.line_segment([pt(-0.64, -0.18), pt(-0.80, 0.0)], thin);
            painter.line_segment([pt(-0.64, 0.18), pt(-0.80, 0.0)], thin);
            painter.line_segment([pt(0.78, 0.0), pt(0.56, 0.0)], st);
            painter.line_segment([pt(0.64, -0.18), pt(0.80, 0.0)], thin);
            painter.line_segment([pt(0.64, 0.18), pt(0.80, 0.0)], thin);
        }
        ToolId::Pen => {
            // Fountain pen nib silhouette
            let nib = vec![
                pt(0.0, -0.82),
                pt(0.46, 0.10),
                pt(0.24, 0.56),
                pt(-0.24, 0.56),
                pt(-0.46, 0.10),
            ];
            painter.add(eframe::egui::Shape::closed_line(nib, st));
            painter.line_segment([pt(0.0, -0.82), pt(0.0, -0.05)], thin);
            painter.circle_stroke(pt(0.0, 0.06), r * 0.16, thin);
            painter.line_segment([pt(-0.32, 0.78), pt(0.32, 0.78)], st);
        }
        ToolId::Rectangle => {
            let box_r = Rect::from_min_max(pt(-0.64, -0.48), pt(0.64, 0.48));
            painter.rect_stroke(box_r, CornerRadius::same(1), st, StrokeKind::Middle);
        }
        ToolId::Ellipse => {
            painter.circle_stroke(c, r * 0.58, st);
        }
        ToolId::Hand => {
            // Clean 5-finger open hand
            let palm = Rect::from_min_max(pt(-0.40, -0.05), pt(0.42, 0.68));
            painter.rect_stroke(palm, CornerRadius::same(3), st, StrokeKind::Middle);
            painter.line_segment([pt(-0.34, -0.05), pt(-0.38, -0.60)], st);
            painter.line_segment([pt(-0.08, -0.05), pt(-0.08, -0.78)], st);
            painter.line_segment([pt(0.18, -0.05), pt(0.20, -0.68)], st);
            painter.line_segment([pt(0.40, 0.10), pt(0.64, -0.28)], st);
            painter.line_segment([pt(-0.40, 0.34), pt(-0.66, 0.06)], st);
        }
        ToolId::Zoom => {
            let lc = pt(-0.14, -0.14);
            let lr = r * 0.52;
            painter.circle_stroke(lc, lr, st);
            painter.line_segment(
                [pos2(lc.x + lr * 0.72, lc.y + lr * 0.72), pt(0.76, 0.76)],
                Stroke::new(1.9, color),
            );
            // Dynamic minus when Alt is held, plus otherwise
            painter.line_segment(
                [pos2(lc.x - lr * 0.46, lc.y), pos2(lc.x + lr * 0.46, lc.y)],
                st,
            );
            if !alt_held {
                painter.line_segment(
                    [pos2(lc.x, lc.y - lr * 0.46), pos2(lc.x, lc.y + lr * 0.46)],
                    st,
                );
            }
        }
        ToolId::Type | ToolId::VerticalType => {
            // Crisp serif T
            painter.line_segment([pt(-0.56, -0.68), pt(0.56, -0.68)], Stroke::new(1.6, color));
            painter.line_segment([pt(-0.56, -0.68), pt(-0.56, -0.44)], thin);
            painter.line_segment([pt(0.56, -0.68), pt(0.56, -0.44)], thin);
            painter.line_segment([pt(0.0, -0.68), pt(0.0, 0.68)], Stroke::new(1.6, color));
            painter.line_segment([pt(-0.28, 0.68), pt(0.28, 0.68)], st);
            if tool == ToolId::VerticalType {
                painter.line_segment([pt(0.58, -0.18), pt(0.58, 0.56)], thin);
                painter.line_segment([pt(0.44, 0.40), pt(0.58, 0.58)], thin);
                painter.line_segment([pt(0.72, 0.40), pt(0.58, 0.58)], thin);
            }
        }
    }
}

/// Draw the tiny bottom-right triangle on grouped tool slots.
pub(super) fn paint_flyout_triangle(painter: &Painter, rect: Rect, color: Color32) {
    let br = rect.max - Vec2::new(3.0, 3.0);
    painter.add(eframe::egui::Shape::convex_polygon(
        vec![br, pos2(br.x - 4.0, br.y), pos2(br.x, br.y - 4.0)],
        color,
        Stroke::NONE,
    ));
}

/// Warm amber outline folder matching reference Project bins.
pub(super) fn paint_amber_folder(painter: &Painter, rect: Rect) {
    let stroke = Stroke::new(1.9, Color32::from_rgb(218, 134, 48));
    let w = rect.width().min(rect.height() * 1.25);
    let h = w * 0.76;
    let r = Rect::from_center_size(rect.center(), Vec2::new(w, h));
    let tab_y = r.min.y + h * 0.22;
    let pts = vec![
        pos2(r.min.x, r.min.y + 3.0),
        pos2(r.min.x + w * 0.36, r.min.y + 3.0),
        pos2(r.min.x + w * 0.46, tab_y),
        pos2(r.max.x, tab_y),
        pos2(r.max.x, r.max.y),
        pos2(r.min.x, r.max.y),
    ];
    painter.add(eframe::egui::Shape::closed_line(pts, stroke));
}

/// Subtle 3-line panel menu icon `≡`.
pub(super) fn paint_hamburger(painter: &Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let half = 5.0;
    let st = Stroke::new(1.2, color);
    for dy in [-3.5, 0.0, 3.5] {
        painter.line_segment([pos2(c.x - half, c.y + dy), pos2(c.x + half, c.y + dy)], st);
    }
}

pub(super) use super::icons_chrome::{
    paint_bell_icon, paint_camera_icon, paint_export_icon, paint_eye_icon, paint_fullscreen_icon,
    paint_link_icon, paint_lock_icon, paint_loop_icon, paint_magnet_icon, paint_marker_icon,
    paint_mic_icon, paint_view_mode_icon, paint_volume_icon,
};
