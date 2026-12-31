//! Six-section color grading state, CPU fallback pass, WGSL uniform packing,
//! and FFmpeg 9.1 filtergraph lowering.

use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Channel display mode isolated by the Program Monitor WGSL shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayMode {
    #[default]
    Composite,
    Red,
    Green,
    Blue,
    Alpha,
}

impl DisplayMode {
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Composite => 0,
            Self::Red => 1,
            Self::Green => 2,
            Self::Blue => 3,
            Self::Alpha => 4,
        }
    }
}

/// Complete 6-section color grade matching the studio Color Grading panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorGrade {
    pub enabled: bool,
    // Basic Correction
    pub input_lut: String,
    pub temperature: f32, // -100..100
    pub tint: f32,        // -100..100
    pub exposure: f32,    // -4..4 stops
    pub contrast: f32,    // -100..100
    pub highlights: f32,  // -100..100
    pub shadows: f32,     // -100..100
    pub whites: f32,      // -100..100
    pub blacks: f32,      // -100..100
    pub saturation: f32,  // 0..200 (100 = neutral)
    // Creative
    pub faded_film: f32, // 0..100
    pub sharpen: f32,    // -100..100
    pub vibrance: f32,   // -100..100
    pub gamma: f32,      // 0.2..3.0 (1.0 = neutral)
    // Color Wheels (RGB offsets -1..1)
    pub shadows_tint: [f32; 3],
    pub midtones_tint: [f32; 3],
    pub highlights_tint: [f32; 3],
    // Vignette
    pub vignette_amount: f32, // -5..5
    pub vignette_midpoint: f32,
}

impl Default for ColorGrade {
    fn default() -> Self {
        Self {
            enabled: true,
            input_lut: "None".into(),
            temperature: 0.0,
            tint: 0.0,
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            saturation: 100.0,
            faded_film: 0.0,
            sharpen: 0.0,
            vibrance: 0.0,
            gamma: 1.0,
            shadows_tint: [0.0; 3],
            midtones_tint: [0.0; 3],
            highlights_tint: [0.0; 3],
            vignette_amount: 0.0,
            vignette_midpoint: 50.0,
        }
    }
}

/// 16-byte-aligned uniform block consumed by `shaders/program_grade.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GradeUniform {
    /// x: exposure_gain, y: contrast, z: saturation, w: gamma_inv
    pub basic0: [f32; 4],
    /// x: temp, y: tint, z: highlights, w: shadows
    pub basic1: [f32; 4],
    /// x: whites, y: blacks, z: faded_film, w: vibrance
    pub creative: [f32; 4],
    /// xyz: shadows rgb offset, w: vignette_amount
    pub shadows_vig: [f32; 4],
    /// xyz: midtones rgb offset, w: vignette_midpoint
    pub mids_midpt: [f32; 4],
    /// xyz: highlights rgb offset, w: display_mode (as f32 bits)
    pub highs_mode: [f32; 4],
}

impl ColorGrade {
    pub fn is_identity(&self) -> bool {
        !self.enabled
            || (self.temperature.abs() < 0.01
                && self.tint.abs() < 0.01
                && self.exposure.abs() < 0.001
                && self.contrast.abs() < 0.01
                && self.highlights.abs() < 0.01
                && self.shadows.abs() < 0.01
                && self.whites.abs() < 0.01
                && self.blacks.abs() < 0.01
                && (self.saturation - 100.0).abs() < 0.01
                && self.faded_film.abs() < 0.01
                && self.sharpen.abs() < 0.01
                && self.vibrance.abs() < 0.01
                && (self.gamma - 1.0).abs() < 0.001
                && self.shadows_tint.iter().all(|v| v.abs() < 0.001)
                && self.midtones_tint.iter().all(|v| v.abs() < 0.001)
                && self.highlights_tint.iter().all(|v| v.abs() < 0.001)
                && self.vignette_amount.abs() < 0.01)
    }

    pub fn hash_key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.enabled.hash(&mut h);
        for v in [
            self.temperature,
            self.tint,
            self.exposure,
            self.contrast,
            self.highlights,
            self.shadows,
            self.whites,
            self.blacks,
            self.saturation,
            self.faded_film,
            self.sharpen,
            self.vibrance,
            self.gamma,
            self.vignette_amount,
            self.vignette_midpoint,
        ] {
            v.to_bits().hash(&mut h);
        }
        for arr in [self.shadows_tint, self.midtones_tint, self.highlights_tint] {
            for v in arr {
                v.to_bits().hash(&mut h);
            }
        }
        h.finish()
    }

    pub fn to_uniform(&self, mode: DisplayMode) -> GradeUniform {
        if !self.enabled {
            return GradeUniform {
                basic0: [1.0, 1.0, 1.0, 1.0],
                basic1: [0.0; 4],
                creative: [0.0; 4],
                shadows_vig: [0.0; 4],
                mids_midpt: [0.0, 0.0, 0.0, 0.5],
                highs_mode: [0.0, 0.0, 0.0, mode.as_u32() as f32],
            };
        }
        let exposure_gain = 2.0_f32.powf(self.exposure.clamp(-4.0, 4.0));
        let contrast = (1.0 + self.contrast / 100.0).clamp(0.1, 3.0);
        let saturation = (self.saturation / 100.0).clamp(0.0, 3.0);
        let gamma_inv = 1.0 / self.gamma.clamp(0.2, 3.0);
        GradeUniform {
            basic0: [exposure_gain, contrast, saturation, gamma_inv],
            basic1: [
                self.temperature / 400.0,
                self.tint / 400.0,
                self.highlights / 400.0,
                self.shadows / 400.0,
            ],
            creative: [
                self.whites / 400.0,
                self.blacks / 400.0,
                self.faded_film / 400.0,
                self.vibrance / 200.0,
            ],
            shadows_vig: [
                self.shadows_tint[0],
                self.shadows_tint[1],
                self.shadows_tint[2],
                self.vignette_amount / 5.0,
            ],
            mids_midpt: [
                self.midtones_tint[0],
                self.midtones_tint[1],
                self.midtones_tint[2],
                (self.vignette_midpoint / 100.0).clamp(0.05, 0.95),
            ],
            highs_mode: [
                self.highlights_tint[0],
                self.highlights_tint[1],
                self.highlights_tint[2],
                mode.as_u32() as f32,
            ],
        }
    }

    /// Lower the grade into verified FFmpeg 9.1 video filter expressions.
    pub fn to_ffmpeg_filters(&self) -> Vec<String> {
        if self.is_identity() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let contrast = (1.0 + self.contrast / 100.0).clamp(0.1, 3.0);
        let brightness = (self.exposure * 0.12 + self.faded_film * 0.0015).clamp(-1.0, 1.0);
        let saturation = (self.saturation / 100.0).clamp(0.0, 3.0);
        let gamma = self.gamma.clamp(0.2, 3.0);
        if (contrast - 1.0).abs() > 0.005
            || brightness.abs() > 0.005
            || (saturation - 1.0).abs() > 0.005
            || (gamma - 1.0).abs() > 0.005
        {
            out.push(format!(
                "eq=contrast={contrast:.3}:brightness={brightness:.3}:saturation={saturation:.3}:gamma={gamma:.3}"
            ));
        }
        if self.vibrance.abs() > 0.5 {
            out.push(format!(
                "vibrance=intensity={:.3}",
                (self.vibrance / 100.0).clamp(-2.0, 2.0)
            ));
        }
        let rs = (self.shadows_tint[0] + self.temperature * 0.0015).clamp(-1.0, 1.0);
        let gs = (self.shadows_tint[1] - self.tint * 0.0015).clamp(-1.0, 1.0);
        let bs = (self.shadows_tint[2] - self.temperature * 0.0015).clamp(-1.0, 1.0);
        let rm = (self.midtones_tint[0] + self.temperature * 0.002).clamp(-1.0, 1.0);
        let gm = (self.midtones_tint[1] - self.tint * 0.002).clamp(-1.0, 1.0);
        let bm = (self.midtones_tint[2] - self.temperature * 0.002).clamp(-1.0, 1.0);
        let rh = self.highlights_tint[0].clamp(-1.0, 1.0);
        let gh = self.highlights_tint[1].clamp(-1.0, 1.0);
        let bh = self.highlights_tint[2].clamp(-1.0, 1.0);
        if [rs, gs, bs, rm, gm, bm, rh, gh, bh]
            .iter()
            .any(|v| v.abs() > 0.002)
        {
            out.push(format!(
                "colorbalance=rs={rs:.3}:gs={gs:.3}:bs={bs:.3}:rm={rm:.3}:gm={gm:.3}:bm={bm:.3}:rh={rh:.3}:gh={gh:.3}:bh={bh:.3}"
            ));
        }
        if self.sharpen.abs() > 0.5 {
            let amt = (self.sharpen / 50.0).clamp(-2.0, 5.0);
            out.push(format!("unsharp=5:5:{amt:.3}:5:5:0.0"));
        }
        if self.vignette_amount.abs() > 0.05 {
            let mode = if self.vignette_amount > 0.0 {
                "forward"
            } else {
                "backward"
            };
            let angle = (0.2 + self.vignette_amount.abs() * 0.25).clamp(0.1, 1.5);
            out.push(format!("vignette=angle={angle:.3}:mode={mode}"));
        }
        out
    }

    /// Apply color grade to an RGBA8 pixel buffer (CPU path for scopes/previews).
    pub fn apply_to_rgba(&self, rgba: &mut [u8], width: u32, height: u32) {
        if self.is_identity() || width == 0 || height == 0 {
            return;
        }
        let u = self.to_uniform(DisplayMode::Composite);
        let w = width as usize;
        let inv_w = 1.0 / width as f32;
        let inv_h = 1.0 / height as f32;
        let inv_255 = 1.0 / 255.0;
        let has_vignette = u.shadows_vig[3].abs() > 0.005;
        let has_gamma = (u.basic0[3] - 1.0).abs() > 0.001;
        let vig_mid = u.mids_midpt[3] * 0.7;
        let vig_amt = u.shadows_vig[3] * 0.75;
        let r_off = u.basic1[0] + u.creative[1];
        let g_off = u.basic1[1];
        let b_off = -u.basic1[0] + u.creative[0];
        let exp = u.basic0[0];
        let contrast = u.basic0[1];
        let fade = u.creative[2];
        let sat_base = u.basic0[2];
        let vib = u.creative[3];
        let gamma_exp = u.basic0[3];

        for (y, row) in rgba.chunks_exact_mut(w * 4).enumerate() {
            let fy = y as f32 * inv_h - 0.5;
            let fy2 = fy * fy;
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let mut r = (px[0] as f32 * inv_255) * exp + r_off;
                let mut g = (px[1] as f32 * inv_255) * exp + g_off;
                let mut b = (px[2] as f32 * inv_255) * exp + b_off;
                r = (r - 0.5) * contrast + 0.5 + fade;
                g = (g - 0.5) * contrast + 0.5 + fade;
                b = (b - 0.5) * contrast + 0.5 + fade;
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let sat = sat_base + vib * (1.0 - (r.max(g).max(b) - r.min(g).min(b)));
                r = luma + (r - luma) * sat;
                g = luma + (g - luma) * sat;
                b = luma + (b - luma) * sat;
                let w_s = (1.0 - luma * 2.0).clamp(0.0, 1.0);
                let w_h = (luma * 2.0 - 1.0).clamp(0.0, 1.0);
                let w_m = (1.0 - (luma - 0.5).abs() * 2.0).clamp(0.0, 1.0);
                r += u.shadows_vig[0] * w_s + u.mids_midpt[0] * w_m + u.highs_mode[0] * w_h;
                g += u.shadows_vig[1] * w_s + u.mids_midpt[1] * w_m + u.highs_mode[1] * w_h;
                b += u.shadows_vig[2] * w_s + u.mids_midpt[2] * w_m + u.highs_mode[2] * w_h;
                if has_vignette {
                    let fx = x as f32 * inv_w - 0.5;
                    let d = (fx * fx + fy2).sqrt();
                    let edge = ((d - vig_mid) * 2.2).clamp(0.0, 1.0);
                    let factor = (1.0 - edge * vig_amt).clamp(0.0, 1.4);
                    r *= factor;
                    g *= factor;
                    b *= factor;
                }
                let rc = r.clamp(0.0, 1.0);
                let gc = g.clamp(0.0, 1.0);
                let bc = b.clamp(0.0, 1.0);
                if has_gamma {
                    px[0] = (rc.powf(gamma_exp) * 255.0).round() as u8;
                    px[1] = (gc.powf(gamma_exp) * 255.0).round() as u8;
                    px[2] = (bc.powf(gamma_exp) * 255.0).round() as u8;
                } else {
                    px[0] = (rc * 255.0).round() as u8;
                    px[1] = (gc * 255.0).round() as u8;
                    px[2] = (bc * 255.0).round() as u8;
                }
            }
        }
    }
}
