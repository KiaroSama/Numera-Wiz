//! Lazy BT.709 Video Scopes computed from RGBA8 frames (RGB Parade, Waveform,
//! Histogram, and Vectorscope).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeMode {
    #[default]
    RgbParade,
    Waveform,
    Histogram,
    Vectorscope,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScopesSnapshot {
    pub cols: usize,
    pub r_parade: Vec<[u8; 2]>,
    pub g_parade: Vec<[u8; 2]>,
    pub b_parade: Vec<[u8; 2]>,
    pub luma_min_max: Vec<[u8; 2]>,
    pub hist_r: Vec<u32>,
    pub hist_g: Vec<u32>,
    pub hist_b: Vec<u32>,
    pub uv_points: Vec<[i8; 2]>,
}

impl ScopesSnapshot {
    /// Compute compact BT.709 scopes from an RGBA8 frame (`<= 96` columns).
    pub fn from_rgba(rgba: &[u8], width: usize, height: usize, clamp_signal: bool) -> Self {
        let cols = width.clamp(1, 96);
        let mut r_parade = vec![[255u8, 0u8]; cols];
        let mut g_parade = vec![[255u8, 0u8]; cols];
        let mut b_parade = vec![[255u8, 0u8]; cols];
        let mut luma_min_max = vec![[255u8, 0u8]; cols];
        let mut hist_r = vec![0u32; 64];
        let mut hist_g = vec![0u32; 64];
        let mut hist_b = vec![0u32; 64];
        let mut uv_points = Vec::with_capacity(320);

        if width == 0 || height == 0 || rgba.len() < width * height * 4 {
            return Self {
                cols,
                r_parade,
                g_parade,
                b_parade,
                luma_min_max,
                hist_r,
                hist_g,
                hist_b,
                uv_points,
            };
        }

        let step_y = (height / 48).max(1);
        let step_x = (width / cols).max(1);
        // Precompute sample X -> column index once per frame (avoids integer division per pixel).
        let x_cols: Vec<(usize, usize)> = (0..width)
            .step_by(step_x)
            .map(|x| (x * 4, (x * cols / width).min(cols - 1)))
            .collect();
        let total_samples = height.div_ceil(step_y) * x_cols.len();
        let uv_stride = (total_samples / 320).max(1);
        let mut sample_idx = 0usize;
        for y in (0..height).step_by(step_y) {
            let row_offset = y * width * 4;
            for &(x_byte, c) in &x_cols {
                let i = row_offset + x_byte;
                let mut r = rgba[i];
                let mut g = rgba[i + 1];
                let mut b = rgba[i + 2];
                if clamp_signal {
                    r = r.clamp(16, 235);
                    g = g.clamp(16, 235);
                    b = b.clamp(16, 235);
                }
                // Fixed-point BT.709 luma (0.2126≈54/256, 0.7152≈183/256, 0.0722≈18/256).
                let y709 =
                    (((54 * u32::from(r)) + (183 * u32::from(g)) + (18 * u32::from(b)) + 128) >> 8)
                        .min(255) as u8;
                let rp = &mut r_parade[c];
                *rp = [rp[0].min(r), rp[1].max(r)];
                let gp = &mut g_parade[c];
                *gp = [gp[0].min(g), gp[1].max(g)];
                let bp = &mut b_parade[c];
                *bp = [bp[0].min(b), bp[1].max(b)];
                let lp = &mut luma_min_max[c];
                *lp = [lp[0].min(y709), lp[1].max(y709)];
                hist_r[(r as usize) >> 2] += 1;
                hist_g[(g as usize) >> 2] += 1;
                hist_b[(b as usize) >> 2] += 1;
                if sample_idx.is_multiple_of(uv_stride) && uv_points.len() < 320 {
                    let ri = i32::from(r);
                    let gi = i32::from(g);
                    let bi = i32::from(b);
                    // Fixed-point BT.709 Cb/Cr (-0.1146≈-29/256, -0.3854≈-99/256, 0.5=128/256, -0.4542≈-116/256, -0.0458≈-12/256).
                    let cb = (((-29 * ri) - (99 * gi) + (128 * bi)) >> 8).clamp(-127, 127) as i8;
                    let cr = (((128 * ri) - (116 * gi) - (12 * bi)) >> 8).clamp(-127, 127) as i8;
                    uv_points.push([cb, cr]);
                }
                sample_idx += 1;
            }
        }
        Self {
            cols,
            r_parade,
            g_parade,
            b_parade,
            luma_min_max,
            hist_r,
            hist_g,
            hist_b,
            uv_points,
        }
    }
}
