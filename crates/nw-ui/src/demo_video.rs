//! Deterministic procedural video/audio scenes and cached RGB frames for the built-in Demo Project.
//! Optimized with precomputed row/aspect factors and reusable output buffers so playback stays lightweight.

use eframe::egui::ColorImage;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DemoScene {
    OceanSunset,
    Aurora,
    CityNight,
    Dunes,
    Forest,
    Plasma,
}

impl DemoScene {
    pub(super) const ALL: [Self; 6] = [
        Self::OceanSunset,
        Self::Aurora,
        Self::CityNight,
        Self::Dunes,
        Self::Forest,
        Self::Plasma,
    ];

    pub(super) const fn file_name(self) -> &'static str {
        match self {
            Self::OceanSunset => "Ocean_Sunset.mp4",
            Self::Aurora => "Aurora_Timelapse.mp4",
            Self::CityNight => "City_Night_Drive.mp4",
            Self::Dunes => "Desert_Dunes.mp4",
            Self::Forest => "Misty_Forest.mp4",
            Self::Plasma => "Neon_Loop.mov",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DemoGraphic {
    BarsAndTone,
    CountingLeader,
    ColorMatte,
}

impl DemoGraphic {
    pub(super) const ALL: [Self; 3] = [Self::BarsAndTone, Self::CountingLeader, Self::ColorMatte];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::BarsAndTone => "Bars and Tone",
            Self::CountingLeader => "Universal Counting Leader",
            Self::ColorMatte => "Color Matte",
        }
    }
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let k = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn hash(n: i64) -> f32 {
    let mut x = (n as u64) ^ 0x9E37_79B9_7F4A_7C15;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    ((x >> 40) as f32) * (1.0 / (1u64 << 24) as f32) * 2.0 - 1.0
}

#[inline]
fn vnoise(x: f32, y: f32) -> f32 {
    let ix = x.floor();
    let iy = y.floor();
    let fx = x - ix;
    let fy = y - iy;
    let u = fx * fx * (3.0 - 2.0 * fx);
    let v = fy * fy * (3.0 - 2.0 * fy);
    let (xi, yi) = (ix as i64, iy as i64);
    let a = hash(xi + yi * 57);
    let b = hash(xi + 1 + yi * 57);
    let c = hash(xi + (yi + 1) * 57);
    let d = hash(xi + 1 + (yi + 1) * 57);
    (a + (b - a) * u) + ((c + (d - c) * u) - (a + (b - a) * u)) * v
}

#[inline]
fn fbm(x: f32, y: f32, oct: u32) -> f32 {
    let mut s = 0.0;
    let mut a = 0.5;
    let (mut fx, mut fy) = (x, y);
    for _ in 0..oct {
        s += a * vnoise(fx, fy);
        fx = fx * 2.03 + 1.7;
        fy = fy * 2.01 + 9.2;
        a *= 0.5;
    }
    s
}

#[inline]
fn to_rgba8(c: [f32; 3]) -> [u8; 4] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8,
        255,
    ]
}

#[inline]
pub(super) fn demo_pixel(scene: DemoScene, u: f32, v: f32, aspect: f32, t: f32) -> [f32; 3] {
    match scene {
        DemoScene::OceanSunset => {
            let horizon = 0.58;
            let sun = [0.5 + 0.02 * (t * 0.05).sin(), 0.42 + t * 0.006];
            if v < horizon {
                let k = v / horizon;
                let mut c = lerp3([0.16, 0.10, 0.32], [0.98, 0.52, 0.28], k.powf(1.6));
                c = lerp3(c, [1.0, 0.82, 0.55], smoothstep(0.75, 1.0, k) * 0.6);
                let dx = (u - sun[0]) * aspect;
                let dy = v - sun[1];
                let d = (dx * dx + dy * dy).sqrt();
                let glow = (-d * 9.0).exp();
                c = lerp3(c, [1.0, 0.93, 0.75], glow * 0.8);
                if d < 0.055 {
                    c = [1.0, 0.95, 0.82];
                }
                let cl = fbm(u * 4.0 + t * 0.02, v * 14.0, 4);
                let cm = smoothstep(0.15, 0.45, cl)
                    * smoothstep(0.1, 0.45, v)
                    * (1.0 - smoothstep(0.45, 0.55, v));
                lerp3(c, [0.55, 0.28, 0.35], cm * 0.55)
            } else {
                let k = (v - horizon) / (1.0 - horizon);
                let mut c = lerp3([0.35, 0.18, 0.28], [0.03, 0.05, 0.12], k.powf(0.7));
                let wave = fbm(
                    u * 18.0 * (1.0 - k * 0.6) + t * 0.3,
                    (v - horizon) * 90.0 / (0.3 + k) - t * 1.4,
                    3,
                );
                let dx = (u - sun[0]) * aspect;
                let path = (-dx * dx * 160.0 / (0.2 + k * 2.0)).exp();
                let sparkle = smoothstep(0.05, 0.4, wave) * path;
                c = lerp3(c, [1.0, 0.78, 0.5], sparkle * (1.0 - k * 0.5));
                lerp3(c, [0.9, 0.5, 0.35], path * 0.25 * (1.0 - k))
            }
        }
        DemoScene::Aurora => {
            let mut c = lerp3([0.01, 0.02, 0.08], [0.02, 0.10, 0.18], v);
            let sx = (u * 900.0).floor();
            let sy = (v * 500.0).floor();
            let st = hash((sx as i64) * 7919 + (sy as i64) * 104_729);
            if st > 0.994 && v < 0.7 {
                let tw = 0.6 + 0.4 * (t * 3.0 + st * 100.0).sin();
                c = lerp3(c, [0.9, 0.95, 1.0], tw);
            }
            let curtains = [[0.2, 1.0, 0.55], [0.55, 0.3, 1.0], [0.1, 0.9, 0.8]];
            for (i, col) in curtains.iter().enumerate() {
                let fi = i as f32;
                let base = 0.28
                    + 0.08 * fi
                    + 0.06 * (u * 3.0 + t * 0.15 + fi).sin()
                    + 0.05 * fbm(u * 3.0 + t * 0.05, fi, 3);
                let dy = v - base;
                let ray = 0.5 + 0.5 * fbm(u * 40.0 + t * 0.4 + fi * 10.0, fi, 2);
                let a =
                    (-dy * dy * 90.0).exp() * if dy > 0.0 { 1.0 } else { (dy * 12.0).exp() } * ray;
                c = lerp3(c, *col, (a * 0.8).min(1.0));
            }
            let m = 0.72 + 0.08 * fbm(u * 3.0, 3.3, 5) + 0.05 * (u * 5.0).sin();
            if v > m {
                let snow = smoothstep(0.02, 0.0, v - m) * 0.3;
                c = lerp3([0.02, 0.03, 0.05], [0.4, 0.5, 0.6], snow);
            }
            if v > 0.9 {
                let ripple = 0.3 * (1.0 + (v * 400.0 + t * 4.0).sin()) * 0.5;
                c = lerp3(c, [0.05, 0.25, 0.2], ripple);
            }
            c
        }
        DemoScene::CityNight => {
            let mut c = lerp3([0.05, 0.02, 0.15], [0.55, 0.2, 0.35], v.powf(2.2));
            let layers = [
                (0.15f32, 0.55f32, [0.12, 0.08, 0.2], 0.02f32),
                (0.28, 0.62, [0.07, 0.05, 0.12], 0.05),
                (0.45, 0.70, [0.03, 0.02, 0.06], 0.12),
            ];
            for (li, (bw, base, col, speed)) in layers.iter().enumerate() {
                let x = u * aspect / bw + t * speed;
                let bi = x.floor();
                let hgt = base - 0.32 * (0.5 + 0.5 * hash(bi as i64 * 31 + li as i64));
                if v > hgt {
                    c = *col;
                    let fx = x.fract();
                    let wx = (fx * 6.0).floor();
                    let wy = ((v - hgt) * 70.0).floor();
                    let lit =
                        hash((bi as i64) * 1000 + wx as i64 * 37 + wy as i64 * 101 + li as i64);
                    if (fx * 6.0).fract() < 0.55
                        && ((v - hgt) * 70.0).fract() < 0.5
                        && lit > 0.35
                        && fx > 0.08
                        && fx < 0.92
                    {
                        let warm = [1.0, 0.8 + 0.1 * lit, 0.45];
                        c = lerp3(c, warm, 0.35 + 0.35 * (li as f32 * 0.5));
                    }
                }
            }
            if v > 0.86 {
                c = [0.04, 0.03, 0.06];
                for k in 0..6 {
                    let lane = 0.88 + k as f32 * 0.02;
                    let d = (v - lane).abs();
                    let streak = (u * 6.0 - t * (1.5 + k as f32 * 0.4) + k as f32).fract();
                    let col = if k % 2 == 0 {
                        [1.0, 0.25, 0.2]
                    } else {
                        [1.0, 0.9, 0.7]
                    };
                    c = lerp3(c, col, (-d * 900.0).exp() * smoothstep(0.0, 0.8, streak));
                }
            }
            c
        }
        DemoScene::Dunes => {
            let mut c = lerp3(
                [0.35, 0.6, 0.9],
                [0.98, 0.85, 0.65],
                smoothstep(0.0, 0.5, v),
            );
            let sun_d = ((u - 0.75) * aspect).hypot(v - 0.22);
            c = lerp3(c, [1.0, 0.97, 0.85], (-sun_d * 14.0).exp());
            for k in 0..4 {
                let fk = k as f32;
                let x = u * (1.0 + fk * 0.6) + t * 0.01 * (fk + 1.0);
                let ridge =
                    0.45 + fk * 0.12 + 0.06 * (x * 6.0 + fk).sin() + 0.03 * fbm(x * 4.0, fk, 3);
                if v > ridge {
                    let shade = 0.5 + 0.5 * (x * 6.0 + fk).cos();
                    let base = lerp3([0.78, 0.45, 0.22], [0.98, 0.72, 0.45], shade);
                    c = lerp3(
                        base,
                        [0.55, 0.28, 0.15],
                        (v - ridge).min(0.2) * 2.0 * (fk / 3.0),
                    );
                }
            }
            c
        }
        DemoScene::Plasma => {
            let x = u * aspect * 3.0;
            let y = v * 3.0;
            let p = (x + t).sin()
                + (y * 1.3 - t * 0.7).sin()
                + (x + y + t * 0.5).sin()
                + ((x * x + y * y).sqrt() * 2.0 - t * 1.2).sin();
            let h = p * 0.25 + t * 0.05;
            [
                0.5 + 0.5 * (PI * h).sin(),
                0.5 + 0.5 * (PI * h + 2.1).sin() * 0.6,
                0.5 + 0.5 * (PI * h + 4.2).sin(),
            ]
        }
        DemoScene::Forest => {
            let mut c = lerp3([0.75, 0.82, 0.80], [0.35, 0.45, 0.40], v);
            let ray = 0.5 + 0.5 * fbm(u * 8.0 - v * 3.0 + t * 0.05, 1.0, 2);
            c = lerp3(c, [1.0, 0.97, 0.85], ray * (1.0 - v) * 0.35);
            for k in 0..5 {
                let fk = k as f32;
                let depth = 1.0 - fk / 5.0;
                let spacing = 0.12 + fk * 0.03;
                let x = u / spacing + t * 0.03 * (fk + 1.0) + fk * 3.3;
                let trunk_x = x.fract();
                let tw = 0.08 + 0.05 * (1.0 - depth);
                let id = x.floor();
                if (trunk_x - 0.5).abs() < tw && hash(id as i64 * 13 + k) > -0.2 {
                    let dark = lerp3([0.45, 0.5, 0.48], [0.05, 0.07, 0.05], 1.0 - depth * 0.8);
                    c = lerp3(c, dark, 0.85);
                }
            }
            let mist = smoothstep(0.55, 1.0, v) * (0.6 + 0.4 * fbm(u * 3.0 + t * 0.1, v * 5.0, 3));
            lerp3(c, [0.85, 0.88, 0.86], mist * 0.6)
        }
    }
}

pub(super) fn render_scene_image(scene: DemoScene, w: usize, h: usize, t: f32) -> ColorImage {
    let w = w.max(2);
    let h = h.max(2);
    let inv_w = 1.0 / w as f32;
    let inv_h = 1.0 / h as f32;
    let aspect = w as f32 * inv_h;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let v = y as f32 * inv_h;
        let row = &mut rgba[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let u = x as f32 * inv_w;
            let px = to_rgba8(demo_pixel(scene, u, v, aspect, t));
            row[x * 4..x * 4 + 4].copy_from_slice(&px);
        }
    }
    ColorImage::from_rgba_unmultiplied([w, h], &rgba)
}

pub(super) fn render_graphic_image(graphic: DemoGraphic, w: usize, h: usize, t: f32) -> ColorImage {
    let w = w.max(2);
    let h = h.max(2);
    let mut rgba = vec![0u8; w * h * 4];
    match graphic {
        DemoGraphic::ColorMatte => {
            for px in rgba.as_chunks_mut::<4>().0 {
                px.copy_from_slice(&[20, 26, 41, 255]);
            }
        }
        DemoGraphic::BarsAndTone => {
            let g40 = [104, 104, 104, 255];
            let bars75: [[u8; 4]; 7] = [
                [191, 191, 191, 255],
                [191, 191, 0, 255],
                [0, 191, 191, 255],
                [0, 191, 0, 255],
                [191, 0, 191, 255],
                [191, 0, 0, 255],
                [0, 0, 191, 255],
            ];
            let side = w / 8;
            let bw = ((w - 2 * side).max(1)) as f32 / 7.0;
            let r1 = h * 7 / 12;
            let r2 = r1 + h / 12;
            let r3 = r2 + h / 12;
            for y in 0..h {
                let row = &mut rgba[y * w * 4..(y + 1) * w * 4];
                for x in 0..w {
                    let c = if y < r1 {
                        if x < side || x >= w - side {
                            g40
                        } else {
                            bars75[(((x - side) as f32 / bw) as usize).min(6)]
                        }
                    } else if y < r2 {
                        if x < side {
                            [0, 255, 255, 255]
                        } else if x >= w - side {
                            [0, 0, 255, 255]
                        } else if x < side + bw as usize {
                            [235, 235, 235, 255]
                        } else {
                            [191, 191, 191, 255]
                        }
                    } else if y < r3 {
                        if x < side {
                            [255, 255, 0, 255]
                        } else if x >= w - side {
                            [255, 0, 0, 255]
                        } else {
                            let v =
                                ((x - side) as f32 / (w - 2 * side).max(1) as f32 * 255.0) as u8;
                            [v, v, v, 255]
                        }
                    } else {
                        let fx = x as f32 / w as f32;
                        let v: u8 = if fx < 0.125 || fx >= 0.875 {
                            38
                        } else if (0.3..0.5).contains(&fx) {
                            255
                        } else if (0.65..0.68).contains(&fx) {
                            5
                        } else if (0.71..0.74).contains(&fx) {
                            10
                        } else {
                            0
                        };
                        [v, v, v, 255]
                    };
                    row[x * 4..x * 4 + 4].copy_from_slice(&c);
                }
            }
        }
        DemoGraphic::CountingLeader => {
            let sweep = t.fract() * TAU;
            let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
            let r_out = h as f32 * 0.42;
            for y in 0..h {
                let dy = y as f32 - cy;
                let row = &mut rgba[y * w * 4..(y + 1) * w * 4];
                for x in 0..w {
                    let dx = x as f32 - cx;
                    let d = (dx * dx + dy * dy).sqrt();
                    let ang = (dx.atan2(-dy) + TAU) % TAU;
                    let mut c = if ang < sweep { 140u8 } else { 199u8 };
                    if (d - r_out).abs() < 2.5
                        || (d - r_out * 0.86).abs() < 1.5
                        || dx.abs() < 1.2
                        || dy.abs() < 1.2
                    {
                        c = 26;
                    } else if d > r_out + 2.5 {
                        c = 52;
                    }
                    row[x * 4..x * 4 + 4].copy_from_slice(&[c, c, c, 255]);
                }
            }
        }
    }
    ColorImage::from_rgba_unmultiplied([w, h], &rgba)
}

#[inline]
pub(super) fn demo_audio_peak(t: f32) -> (f32, f32) {
    let base = 0.42 + 0.24 * (t * 0.8).sin().abs() + 0.14 * (t * 3.1).cos().abs();
    let l = (base + 0.08 * (t * 5.7).sin()).clamp(0.08, 0.94);
    let r = (base + 0.08 * (t * 4.9 + 0.9).cos()).clamp(0.08, 0.94);
    (l, r)
}
