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
    let w = width as usize;
    let h = height as usize;
    let mut buf = vec![0u8; w * h * 4];
    if w == 0 || h == 0 {
        return buf;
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
                        0.14 + 0.72 * k.powf(2.2),
                        0.08 + 0.36 * k.powf(2.8),
                        0.28 + 0.12 * (1.0 - k) - 0.1 * k,
                        v - (horizon - 0.085),
                        0.0,
                        0.0,
                    )
                } else {
                    let k = (v - horizon) / (1.0 - horizon);
                    let wave = ((v * 90.0 - t * 2.0).sin() * 0.5 + 0.5) * (0.35 + k * 0.65);
                    let refl_w = 0.025 + k * 0.12;
                    (
                        0.28 * (1.0 - k) + 0.06 * k,
                        0.14 * (1.0 - k) + 0.05 * k,
                        0.22 * (1.0 - k) + 0.16 * k,
                        0.0,
                        0.4 + 0.6 * wave,
                        1.0 / refl_w,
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
                        let dx = (u - 0.5) * 1.78;
                        let d2 = dx * dx + sunset_dy * sunset_dy;
                        if d2 < 0.078 * 0.078 {
                            (1.0, 0.94, 0.80)
                        } else if d2 < 0.06925 {
                            let d = d2.sqrt();
                            let glow = (1.0 - d * 3.8).powf(2.4);
                            (
                                sunset_cr + glow * 0.45,
                                sunset_cg + glow * 0.38,
                                sunset_cb + glow * 0.18,
                            )
                        } else {
                            (sunset_cr, sunset_cg, sunset_cb)
                        }
                    } else {
                        let rx = (u - 0.5) * sunset_inv_rw;
                        let refl = (-(rx * rx)).exp() * sunset_wave_gain;
                        (
                            sunset_cr + refl * 0.78,
                            sunset_cg + refl * 0.48,
                            sunset_cb + refl * 0.28,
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
    buf
}
