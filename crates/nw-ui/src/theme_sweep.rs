//! Glimm 0.4.1 (MIT) horizontal metallic silver theme sweep transition.
//!
//! Ported from Numera Browser's `dashboard/rust/theme_sweep.rs`:
//! - Duration: 680 ms with CSS cubic-bezier(0.25, 0.1, 0.25, 1.0) easing
//! - Dark/Medium -> Light sweeps right-to-left (`direction = -1.0`, `brightness = 0.85`)
//! - Light -> Dark/Medium sweeps left-to-right (`direction = +1.0`, `brightness = 1.0`)
//! - Respects reduced-motion preference (instant swap, zero overlay)

use super::theme::{ThemeKind, Tokens};
use eframe::egui::{self, Color32, LayerId, Mesh, Order, Rect, pos2};
use std::f32::consts::TAU;
use web_time::Instant;

pub const SWEEP_MS: f64 = 680.0;

#[derive(Clone, Debug)]
pub struct ActiveSweep {
    pub from: ThemeKind,
    pub started: Instant,
    pub from_dark: bool,
}

#[derive(Default)]
pub struct ThemeSweep {
    pub active: Option<ActiveSweep>,
    pub reduced_motion: bool,
}

impl ThemeSweep {
    pub fn trigger(&mut self, from: ThemeKind, to: ThemeKind) -> bool {
        if from == to {
            return false;
        }
        if self.reduced_motion {
            self.active = None;
            return false;
        }
        self.active = Some(ActiveSweep {
            from,
            started: Instant::now(),
            from_dark: from.is_dark(),
        });
        true
    }

    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    #[cfg(test)]
    pub fn direction(&self) -> Option<f32> {
        self.active
            .as_ref()
            .map(|s| if s.from_dark { -1.0 } else { 1.0 })
    }

    pub fn paint(&mut self, ctx: &egui::Context) {
        let Some(sweep) = self.active.clone() else {
            return;
        };
        if self.reduced_motion {
            self.active = None;
            return;
        }
        let elapsed_ms = sweep.started.elapsed().as_secs_f64() * 1000.0;
        let factor = (elapsed_ms / SWEEP_MS).clamp(0.0, 1.0);
        if factor >= 1.0 {
            self.active = None;
            return;
        }

        let rect = ctx.content_rect();
        if rect.width() < 2.0 || rect.height() < 2.0 {
            ctx.request_repaint();
            return;
        }

        let progress = ease(factor) as f32;
        let cut = sweep_cut(progress);
        let direction = if sweep.from_dark { -1.0_f32 } else { 1.0_f32 };
        let brightness = if sweep.from_dark { 0.85_f32 } else { 1.0_f32 };
        let seconds = (elapsed_ms / 1000.0) as f32;

        let painter = ctx.layer_painter(LayerId::new(
            Order::Foreground,
            egui::Id::unique("numera-theme-sweep"),
        ));

        // Draw opaque clipped old-theme surface on the unrevealed side so the silver ribbon sweeps cleanly across it.
        let old_tokens = Tokens::for_kind(sweep.from);
        let curtain_rect = if sweep.from_dark {
            // RTL sweep: new light theme enters from right, old dark recedes on left.
            Rect::from_min_max(rect.min, pos2(rect.max.x - rect.width() * cut, rect.max.y))
        } else {
            // LTR sweep: new dark theme enters from left, old light recedes on right.
            Rect::from_min_max(pos2(rect.min.x + rect.width() * cut, rect.min.y), rect.max)
        };
        if curtain_rect.width() > 1.0 {
            let clipped = painter.with_clip_rect(curtain_rect);
            clipped.rect_filled(curtain_rect, egui::CornerRadius::ZERO, old_tokens.panel_bg);
            let top_band = Rect::from_min_size(rect.min, egui::vec2(rect.width(), 68.0));
            let bot_band = Rect::from_min_size(
                pos2(rect.min.x, (rect.max.y - 30.0).max(rect.min.y)),
                egui::vec2(rect.width(), 30.0),
            );
            clipped.rect_filled(top_band, egui::CornerRadius::ZERO, old_tokens.header_bg);
            clipped.rect_filled(bot_band, egui::CornerRadius::ZERO, old_tokens.header_bg);
        }

        // Render Glimm metallic silver ribbon mesh over viewport.
        let mesh = build_silver_mesh(rect, direction, brightness, progress, seconds);
        painter.add(mesh);

        // Request next frame strictly while the sweep is running (zero idle CPU).
        ctx.request_repaint();
    }
}

/// Invert the x component of CSS `ease` cubic-bezier(0.25, 0.1, 0.25, 1.0).
pub fn ease(progress: f64) -> f64 {
    if progress <= 0.0 || progress >= 1.0 {
        return progress.clamp(0.0, 1.0);
    }
    let (mut low, mut high) = (0.0_f64, 1.0_f64);
    for _ in 0..12 {
        let t = (low + high) * 0.5;
        let x = 0.75 * (1.0 - t) * t + t * t * t;
        if x < progress {
            low = t;
        } else {
            high = t;
        }
    }
    let t = (low + high) * 0.5;
    0.3 * (1.0 - t) * (1.0 - t) * t + 3.0 * (1.0 - t) * t * t + t * t * t
}

pub fn sweep_cut(eased_progress: f32) -> f32 {
    (eased_progress * 1.4 - 0.2).clamp(0.0, 1.0)
}

fn silver_palette(t: f32) -> [f32; 3] {
    [
        0.74 + 0.24 * (TAU * (t + 0.00)).cos(),
        0.75 + 0.24 * (TAU * (t + 0.02)).cos(),
        0.78 + 0.24 * (TAU * (t + 0.05)).cos(),
    ]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn build_silver_mesh(
    rect: Rect,
    direction: f32,
    brightness: f32,
    progress: f32,
    seconds: f32,
) -> Mesh {
    const COLS: usize = 48;
    const ROWS: usize = 10;
    let mut mesh = Mesh::default();
    let focus = 4.0 * progress * (1.0 - progress);
    let center = 0.5 + direction * (1.4 * progress - 0.7);
    let light_dir = normalize3([0.35, 0.55, 0.9]);
    let half_light = normalize3([light_dir[0], light_dir[1], light_dir[2] + 1.0]);

    for row in 0..=ROWS {
        let v = row as f32 / ROWS as f32;
        let y = rect.min.y + v * rect.height();
        let wave = (v * 4.2 + seconds * 0.08 + 0.3).sin() * 0.0016;
        for col in 0..=COLS {
            let u = col as f32 / COLS as f32;
            let x = rect.min.x + u * rect.width();
            let d = u - center - wave;
            let band = (-d * d * 14.0).exp();
            let normal = normalize3([5.04 * d * band, 0.0, 1.0]);
            let behind = (-d * direction).max(0.0);
            let wake =
                smoothstep(0.0, 0.08, behind) * (1.0 - smoothstep(0.12, 0.65, behind)) * 0.10;
            let halo = (-d * d * 2.5).exp() * 0.05 * focus;
            let intensity = (band.max(wake) + halo * (1.0 - band)).clamp(0.0, 1.0);
            let ripple = (v * 12.0 + u * 3.0 + seconds * 0.40).sin() * 0.015;
            let t = normal[0] * 0.12 + u * 0.90 + v * 0.16 + ripple + 0.08 + seconds * 0.04;
            let s0 = silver_palette(t);
            let s1 = silver_palette(t - 0.18);
            let s2 = silver_palette(t + 0.18);
            let base = [
                (s0[0] * 0.50 + s1[0] * 0.25 + s2[0] * 0.25) * brightness,
                (s0[1] * 0.50 + s1[1] * 0.25 + s2[1] * 0.25) * brightness,
                (s0[2] * 0.50 + s1[2] * 0.25 + s2[2] * 0.25) * brightness,
            ];
            let fresnel = (1.0 - normal[2].clamp(0.0, 1.0)).powi(3);
            let dot_nh =
                (normal[0] * half_light[0] + normal[1] * half_light[1] + normal[2] * half_light[2])
                    .clamp(0.0, 1.0);
            let specular = dot_nh.powi(80);
            let visibility = 0.2 + (1.0 - 0.2) * focus;
            let body = intensity * visibility;
            let highlight = band * visibility * 0.55;
            let r = (base[0] * body + (base[0] * fresnel * 0.55 + specular * 1.1) * highlight)
                .clamp(0.0, 1.0);
            let g = (base[1] * body + (base[1] * fresnel * 0.55 + specular * 1.1) * highlight)
                .clamp(0.0, 1.0);
            let b = (base[2] * body + (base[2] * fresnel * 0.55 + specular * 1.1) * highlight)
                .clamp(0.0, 1.0);
            let a = (body + (fresnel * 0.4 + specular * 0.9) * highlight).clamp(0.0, 1.0) * 0.72;
            mesh.colored_vertex(
                pos2(x, y),
                Color32::from_rgba_premultiplied(
                    (r * a * 255.0) as u8,
                    (g * a * 255.0) as u8,
                    (b * a * 255.0) as u8,
                    (a * 255.0) as u8,
                ),
            );
        }
    }

    let stride = (COLS + 1) as u32;
    for row in 0..ROWS as u32 {
        for col in 0..COLS as u32 {
            let a = row * stride + col;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, c);
        }
    }
    mesh
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / len, v[1] / len, v[2] / len]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_curve_is_monotonic_and_bounded() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        let mut prev = 0.0;
        for step in 1..=10 {
            let v = ease(step as f64 / 10.0);
            assert!(v >= prev && v <= 1.0);
            prev = v;
        }
    }

    #[test]
    fn sweep_direction_matches_numera_browser_and_respects_reduced_motion() {
        let mut sweep = ThemeSweep::default();
        assert!(sweep.trigger(ThemeKind::Dark, ThemeKind::Light));
        assert_eq!(sweep.direction(), Some(-1.0));
        assert!(sweep.trigger(ThemeKind::Light, ThemeKind::Dark));
        assert_eq!(sweep.direction(), Some(1.0));
        assert!(!sweep.trigger(ThemeKind::Dark, ThemeKind::Dark));

        sweep.reduced_motion = true;
        assert!(!sweep.trigger(ThemeKind::Dark, ThemeKind::Light));
        assert!(!sweep.is_active());
    }

    #[test]
    fn sweep_cut_clamps_to_unit_interval() {
        assert_eq!(sweep_cut(0.0), 0.0);
        assert!((sweep_cut(0.5) - 0.5).abs() < 1e-4);
        assert_eq!(sweep_cut(1.0), 1.0);
    }
}
