//! Procedural RGBA8 demo scene generator matching the signature Ocean Sunset frame
//! and timeline clip previews.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DemoScene {
    #[default]
    OceanSunset,
    Aurora,
    CityNight,
    DesertDunes,
    MistyForest,
    NeonLoop,
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub fn render_demo_rgba(scene: DemoScene, width: u32, height: u32, time_sec: f32) -> Vec<u8> {
    let mut buf = Vec::new();
    render_demo_rgba_into(scene, width, height, time_sec, &mut buf);
    buf
}

/// Fill a reusable caller-owned RGBA8 buffer without allocating per scrubbed frame.
pub fn render_demo_rgba_into(
    scene: DemoScene,
    width: u32,
    height: u32,
    time_sec: f32,
    buf: &mut Vec<u8>,
) {
    let w = width as usize;
    let h = height as usize;
    buf.resize(w * h * 4, 0);
    if w == 0 || h == 0 {
        return;
    }
    let inv_w = 1.0 / w as f32;
    let inv_h = 1.0 / h as f32;
    let t = time_sec;

    for (y, row) in buf.chunks_exact_mut(w * 4).enumerate() {
        let v = y as f32 * inv_h;
        // Row-invariant terms hoisted outside the inner pixel loop and gated per scene.
        let (sunset_cr, sunset_cg, sunset_cb, sunset_dy, sunset_wave_gain, sunset_inv_rw) =
            if matches!(scene, DemoScene::OceanSunset) {
                let horizon = 0.56f32;
                if v < horizon {
                    let k = v / horizon;
                    (
                        0.16 + 0.78 * k.powf(2.1),
                        0.09 + 0.42 * k.powf(2.6),
                        0.30 + 0.14 * (1.0 - k) - 0.12 * k,
                        v - 0.465,
                        0.0,
                        0.0,
                    )
                } else {
                    let k = (v - horizon) / (1.0 - horizon);
                    let ripple_a = (v * 115.0 - t * 1.8).sin() * 0.5 + 0.5;
                    let refl_w = 0.022 + k * 0.11;
                    (
                        0.26 * (1.0 - k) + 0.05 * k,
                        0.13 * (1.0 - k) + 0.04 * k,
                        0.22 * (1.0 - k) + 0.17 * k,
                        0.0,
                        ripple_a,
                        1.0 / refl_w,
                    )
                }
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
            };
        // Additional row-invariant OceanSunset terms hoisted to skip per-pixel trig and smoothsteps.
        let (cloud_env, cloud_v16, cloud_v9, water_scale, water_base, water_v210) =
            if matches!(scene, DemoScene::OceanSunset) {
                if v < 0.56 {
                    let k = v / 0.56;
                    let mask_lo = ((k - 0.28) / (0.85 - 0.28)).clamp(0.0, 1.0);
                    let s_lo = mask_lo * mask_lo * (3.0 - 2.0 * mask_lo);
                    let mask_hi = ((0.98 - k) / (0.98 - 0.78)).clamp(0.0, 1.0);
                    let s_hi = mask_hi * mask_hi * (3.0 - 2.0 * mask_hi);
                    (s_lo * s_hi, v * 16.0 + t * 0.04, v * 9.0, 0.0, 0.0, 0.0)
                } else {
                    let k = (v - 0.56) / 0.44;
                    let amp = 0.30 + k * 0.70;
                    (
                        0.0,
                        0.0,
                        0.0,
                        amp * 0.35 * 0.75,
                        0.35 + 0.75 * sunset_wave_gain * 0.65 * amp,
                        v * 210.0 + t * 1.1,
                    )
                }
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
            };
        let mist = if matches!(scene, DemoScene::MistyForest) {
            v.powf(1.5) * 0.55
        } else {
            0.0
        };
        let neon_w2 = if matches!(scene, DemoScene::NeonLoop) {
            (v * 8.0 - t * 1.2).cos() * 0.5 + 0.5
        } else {
            0.0
        };
        let city_lit_y = matches!(scene, DemoScene::CityNight) && (v * 50.0).sin() > 0.65;

        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let u = x as f32 * inv_w;
            let (r, g, b) = match scene {
                DemoScene::OceanSunset => {
                    if v < 0.56 {
                        let (cr, cg, cb) = if cloud_env > 0.0 {
                            let cloud = (u * 11.0 + cloud_v16).sin() * (u * 23.0 - cloud_v9).cos();
                            let mask_c = ((cloud - 0.1) / (0.75 - 0.1)).clamp(0.0, 1.0);
                            let cm = cloud_env * mask_c * mask_c * (3.0 - 2.0 * mask_c);
                            (
                                sunset_cr + cm * 0.14,
                                sunset_cg + cm * 0.08,
                                sunset_cb + cm * 0.04,
                            )
                        } else {
                            (sunset_cr, sunset_cg, sunset_cb)
                        };
                        let dx = (u - 0.5) * 1.78;
                        let d2 = dx * dx + sunset_dy * sunset_dy;
                        if d2 < 0.0056 {
                            (1.0, 0.96, 0.86)
                        } else if d2 < 0.085 {
                            let glow = (1.0 - d2.sqrt() * 3.45).max(0.0).powf(2.2);
                            (cr + glow * 0.52, cg + glow * 0.42, cb + glow * 0.22)
                        } else {
                            (cr, cg, cb)
                        }
                    } else {
                        let ripple_b = (u * 52.0 + water_v210).cos() * 0.5 + 0.5;
                        let rx = (u - 0.5) * sunset_inv_rw;
                        let refl = (-(rx * rx)).exp() * (water_base + water_scale * ripple_b);
                        (
                            sunset_cr + refl * 0.88,
                            sunset_cg + refl * 0.56,
                            sunset_cb + refl * 0.32,
                        )
                    }
                }
                DemoScene::Aurora => {
                    let band = ((u * 5.0 + t * 0.6).sin() * 0.15 + 0.42 - v).abs();
                    let g_glow = (-band * 12.0).exp();
                    (
                        0.04 + g_glow * 0.1,
                        0.08 + g_glow * 0.82,
                        0.18 + g_glow * 0.58,
                    )
                }
                DemoScene::CityNight => {
                    let skyline = (0.62 + ((u * 19.0).floor() * 1.7).sin() * 0.14).clamp(0.4, 0.82);
                    if v > skyline {
                        let win = (city_lit_y && (u * 80.0).sin() > 0.75) as u8 as f32;
                        (0.05 + win * 0.9, 0.06 + win * 0.72, 0.12 + win * 0.35)
                    } else {
                        (0.04 + v * 0.1, 0.05 + v * 0.08, 0.16 + v * 0.14)
                    }
                }
                DemoScene::DesertDunes => {
                    let dune = 0.52 + (u * 4.5 + t * 0.15).sin() * 0.08;
                    if v < dune {
                        (0.32 + v * 0.55, 0.48 + v * 0.35, 0.76 - v * 0.25)
                    } else {
                        let shade = (1.0 - (v - dune) * 1.3).clamp(0.45, 1.0);
                        (0.86 * shade, 0.56 * shade, 0.30 * shade)
                    }
                }
                DemoScene::MistyForest => {
                    let trunk = ((u * 28.0).sin().abs() > 0.90) as u8 as f32;
                    (
                        0.16 + mist * 0.5 - trunk * 0.12,
                        0.28 + mist * 0.55 - trunk * 0.18,
                        0.26 + mist * 0.58 - trunk * 0.14,
                    )
                }
                DemoScene::NeonLoop => {
                    let w1 = (u * 8.0 + t).sin() * 0.5 + 0.5;
                    let w3 = ((u + v) * 6.0 + t * 0.8).sin() * 0.5 + 0.5;
                    (w1, neon_w2 * 0.85, w3)
                }
            };
            px[0] = to_u8(r);
            px[1] = to_u8(g);
            px[2] = to_u8(b);
            px[3] = 255;
        }
    }
}
