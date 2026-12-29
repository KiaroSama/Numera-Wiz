//! Color Grading model (6 Lumetri-style sections), live RGBA pixel pass,
//! FFmpeg 9.1 filtergraph lowering, and lazy ITU-R BT.709 Video Scopes computation.

use eframe::egui::ColorImage;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ColorGrade {
    pub(crate) basic_on: bool,
    pub(crate) input_lut: String,
    pub(crate) temperature: f32,
    pub(crate) tint: f32,
    pub(crate) saturation: f32,
    pub(crate) exposure: f32,
    pub(crate) contrast: f32,
    pub(crate) highlights: f32,
    pub(crate) shadows: f32,
    pub(crate) whites: f32,
    pub(crate) blacks: f32,
    pub(crate) creative_on: bool,
    pub(crate) faded_film: f32,
    pub(crate) sharpen: f32,
    pub(crate) vibrance: f32,
    pub(crate) curves_on: bool,
    pub(crate) gamma: f32,
    pub(crate) wheels_on: bool,
    pub(crate) shadows_tint: [f32; 3],
    pub(crate) midtones_tint: [f32; 3],
    pub(crate) highlights_tint: [f32; 3],
    pub(crate) hsl_on: bool,
    pub(crate) hsl_hue_center: f32,
    pub(crate) vignette_on: bool,
    pub(crate) vignette_amount: f32,
    pub(crate) vignette_feather: f32,
}

impl Default for ColorGrade {
    fn default() -> Self {
        Self {
            basic_on: true,
            input_lut: "None".into(),
            temperature: 0.0,
            tint: 0.0,
            saturation: 100.0,
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            creative_on: true,
            faded_film: 0.0,
            sharpen: 0.0,
            vibrance: 0.0,
            curves_on: true,
            gamma: 1.0,
            wheels_on: true,
            shadows_tint: [0.0; 3],
            midtones_tint: [0.0; 3],
            highlights_tint: [0.0; 3],
            hsl_on: false,
            hsl_hue_center: 0.0,
            vignette_on: true,
            vignette_amount: 0.0,
            vignette_feather: 50.0,
        }
    }
}

impl ColorGrade {
    pub(crate) fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn hash_key(&self) -> u64 {
        let mut h: u64 = 14695981039346656037;
        for f in [
            self.temperature,
            self.tint,
            self.saturation,
            self.exposure,
            self.contrast,
            self.highlights,
            self.shadows,
            self.whites,
            self.blacks,
            self.faded_film,
            self.sharpen,
            self.vibrance,
            self.gamma,
            self.vignette_amount,
            self.basic_on as u8 as f32,
            self.creative_on as u8 as f32,
            self.vignette_on as u8 as f32,
        ] {
            for b in f.to_bits().to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(1099511628211);
            }
        }
        h
    }

    /// Apply live color grading in-place on an RGBA `ColorImage` (fast per-pixel pass).
    pub(crate) fn apply_to_image(&self, img: &mut ColorImage) {
        if self.is_identity() {
            return;
        }
        let [sz_w, sz_h] = img.resolution();
        let w = sz_w.max(1) as f32;
        let h = sz_h.max(1) as f32;
        let exp_mul = 2.0_f32.powf(self.exposure.clamp(-4.0, 4.0));
        let con_mul = (1.0 + self.contrast / 100.0).clamp(0.2, 2.5);
        let sat_mul = (self.saturation / 100.0 + self.vibrance / 200.0).clamp(0.0, 3.0);
        let temp_r = self.temperature / 250.0;
        let tint_g = -self.tint / 250.0;
        let gamma_inv = if self.curves_on {
            (1.0 / self.gamma.clamp(0.3, 3.0)).clamp(0.3, 3.0)
        } else {
            1.0
        };
        let fade = if self.creative_on {
            self.faded_film.clamp(0.0, 100.0) / 400.0
        } else {
            0.0
        };
        let vig = if self.vignette_on {
            self.vignette_amount.clamp(-5.0, 5.0) * 0.14
        } else {
            0.0
        };
        let width_u = sz_w.max(1);
        for (idx, px) in img.pixels_mut().iter_mut().enumerate() {
            let mut r = f32::from(px.r()) / 255.0;
            let mut g = f32::from(px.g()) / 255.0;
            let mut b = f32::from(px.b()) / 255.0;
            if self.basic_on {
                r *= exp_mul;
                g *= exp_mul;
                b *= exp_mul;
                r += temp_r + self.whites / 400.0 + self.blacks / 400.0;
                g += tint_g + self.whites / 400.0 + self.blacks / 400.0;
                b += -temp_r + self.whites / 400.0 + self.blacks / 400.0;
                r = (r - 0.5) * con_mul + 0.5;
                g = (g - 0.5) * con_mul + 0.5;
                b = (b - 0.5) * con_mul + 0.5;
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let hi_shift = if luma > 0.5 {
                    self.highlights / 300.0
                } else {
                    self.shadows / 300.0
                };
                r = luma + (r - luma) * sat_mul + hi_shift;
                g = luma + (g - luma) * sat_mul + hi_shift;
                b = luma + (b - luma) * sat_mul + hi_shift;
            }
            if self.wheels_on {
                let l = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
                let sw = (1.0 - l).powi(2);
                let hw = l.powi(2);
                let mw = 1.0 - (l - 0.5).abs() * 2.0;
                r += self.shadows_tint[0] * sw
                    + self.midtones_tint[0] * mw
                    + self.highlights_tint[0] * hw;
                g += self.shadows_tint[1] * sw
                    + self.midtones_tint[1] * mw
                    + self.highlights_tint[1] * hw;
                b += self.shadows_tint[2] * sw
                    + self.midtones_tint[2] * mw
                    + self.highlights_tint[2] * hw;
            }
            if self.curves_on && (self.gamma - 1.0).abs() > 0.005 {
                r = r.clamp(0.0, 1.0).powf(gamma_inv);
                g = g.clamp(0.0, 1.0).powf(gamma_inv);
                b = b.clamp(0.0, 1.0).powf(gamma_inv);
            }
            if fade > 0.0 {
                r = r + fade * (1.0 - r);
                g = g + fade * (1.0 - g);
                b = b + fade * (1.0 - b);
            }
            if vig.abs() > 0.001 {
                let x = ((idx % width_u) as f32 / w - 0.5) * 2.0;
                let y = ((idx / width_u) as f32 / h - 0.5) * 2.0;
                let d2 = x * x + y * y;
                let factor = (1.0 + vig * d2).clamp(0.1, 1.8);
                r *= factor;
                g *= factor;
                b *= factor;
            }
            px[0] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            px[1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            px[2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
        }
    }

    /// Lower active color grading settings to an FFmpeg 9.1 video filtergraph chain.
    pub(crate) fn to_ffmpeg_filters(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.basic_on
            && (self.exposure.abs() > 0.01
                || self.contrast.abs() > 0.01
                || (self.saturation - 100.0).abs() > 0.01
                || (self.gamma - 1.0).abs() > 0.01)
        {
            let brightness = (self.exposure / 4.0).clamp(-1.0, 1.0);
            let contrast = (1.0 + self.contrast / 100.0).clamp(0.0, 2.0);
            let sat = (self.saturation / 100.0).clamp(0.0, 3.0);
            out.push(format!(
                "eq=brightness={brightness:.3}:contrast={contrast:.3}:saturation={sat:.3}:gamma={:.3}",
                self.gamma.clamp(0.1, 10.0)
            ));
        }
        if (self.basic_on && (self.temperature.abs() > 0.5 || self.tint.abs() > 0.5))
            || self.wheels_on
                && (self.shadows_tint != [0.0; 3]
                    || self.midtones_tint != [0.0; 3]
                    || self.highlights_tint != [0.0; 3])
        {
            let rs = (self.shadows_tint[0] + self.temperature / 200.0).clamp(-1.0, 1.0);
            let gs = (self.shadows_tint[1] - self.tint / 200.0).clamp(-1.0, 1.0);
            let bs = (self.shadows_tint[2] - self.temperature / 200.0).clamp(-1.0, 1.0);
            out.push(format!(
                "colorbalance=rs={rs:.3}:gs={gs:.3}:bs={bs:.3}:rm={:.3}:gm={:.3}:bm={:.3}:rh={:.3}:gh={:.3}:bh={:.3}",
                self.midtones_tint[0].clamp(-1.0, 1.0),
                self.midtones_tint[1].clamp(-1.0, 1.0),
                self.midtones_tint[2].clamp(-1.0, 1.0),
                self.highlights_tint[0].clamp(-1.0, 1.0),
                self.highlights_tint[1].clamp(-1.0, 1.0),
                self.highlights_tint[2].clamp(-1.0, 1.0),
            ));
        }
        if self.creative_on && self.sharpen.abs() > 0.5 {
            out.push(format!(
                "unsharp=5:5:{:.2}:5:5:0.0",
                (self.sharpen / 25.0).clamp(-2.0, 5.0)
            ));
        }
        if self.vignette_on && self.vignette_amount.abs() > 0.05 {
            let angle = (0.35 + self.vignette_amount.abs() * 0.18).clamp(0.1, 1.5);
            out.push(format!("vignette=angle={angle:.3}"));
        }
        out
    }
}

/// Downsampled scope bins computed lazily from the active Program RGBA frame.
#[derive(Clone, Debug)]
pub(crate) struct ScopesSnapshot {
    pub(crate) cols: usize,
    pub(crate) r_parade: Vec<[u8; 2]>,
    pub(crate) g_parade: Vec<[u8; 2]>,
    pub(crate) b_parade: Vec<[u8; 2]>,
    pub(crate) luma_min_max: Vec<[u8; 2]>,
    pub(crate) hist_r: [u32; 64],
    pub(crate) hist_g: [u32; 64],
    pub(crate) hist_b: [u32; 64],
    pub(crate) uv_points: Vec<(i8, i8)>,
}

impl ScopesSnapshot {
    pub(crate) fn from_image(img: &ColorImage) -> Self {
        let [sz_w, sz_h] = img.resolution();
        let w = sz_w.max(1);
        let h = sz_h.max(1);
        let cols = 96.min(w);
        let mut r_parade = vec![[255_u8, 0_u8]; cols];
        let mut g_parade = vec![[255_u8, 0_u8]; cols];
        let mut b_parade = vec![[255_u8, 0_u8]; cols];
        let mut luma_min_max = vec![[255_u8, 0_u8]; cols];
        let mut hist_r = [0_u32; 64];
        let mut hist_g = [0_u32; 64];
        let mut hist_b = [0_u32; 64];
        let mut uv_points = Vec::with_capacity(512);
        let step_y = (h / 48).max(1);
        let step_x = (w / cols).max(1);
        for c in 0..cols {
            let x = (c * w / cols).min(w - 1);
            let mut y = 0;
            while y < h {
                let p = img.pixels()[y * w + x];
                let (r, g, b) = (p.r(), p.g(), p.b());
                r_parade[c][0] = r_parade[c][0].min(r);
                r_parade[c][1] = r_parade[c][1].max(r);
                g_parade[c][0] = g_parade[c][0].min(g);
                g_parade[c][1] = g_parade[c][1].max(g);
                b_parade[c][0] = b_parade[c][0].min(b);
                b_parade[c][1] = b_parade[c][1].max(b);
                let luma = (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b))
                    .clamp(0.0, 255.0) as u8;
                luma_min_max[c][0] = luma_min_max[c][0].min(luma);
                luma_min_max[c][1] = luma_min_max[c][1].max(luma);
                hist_r[(r as usize) >> 2] += 1;
                hist_g[(g as usize) >> 2] += 1;
                hist_b[(b as usize) >> 2] += 1;
                if y % (step_y * 3) == 0 && (x / step_x) % 2 == 0 && uv_points.len() < 1200 {
                    let (rf, gf, bf) = (
                        f32::from(r) / 255.0,
                        f32::from(g) / 255.0,
                        f32::from(b) / 255.0,
                    );
                    let u = ((-0.0999 * rf - 0.3361 * gf + 0.4360 * bf) * 200.0)
                        .clamp(-100.0, 100.0) as i8;
                    let v = ((0.6150 * rf - 0.5586 * gf - 0.0564 * bf) * 200.0).clamp(-100.0, 100.0)
                        as i8;
                    uv_points.push((u, v));
                }
                y += step_y;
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
