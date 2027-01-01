//! FFmpeg 9.1 lowering for geometry, warp, VR/spherical, tile, motion, stabilize, and time effects.
use super::{fmt_num, param, param_int};
use std::collections::BTreeMap;

// The public lowerer clamps both dimensions to 16..=16384 before dispatch.
// Scroll initializes its source position as (1 - initial_position) * extent
// in f32, then truncates to an integer. Bias a nonzero offset by a quarter
// pixel so floating-point rounding cannot shift it one pixel too far.
fn scroll_position(offset: i64, extent: u32) -> f64 {
    let wrapped = offset.rem_euclid(i64::from(extent));
    if wrapped == 0 {
        0.0
    } else {
        (wrapped as f64 - 0.25) / f64::from(extent)
    }
}

pub(super) fn lower(
    id: &str,
    params: &BTreeMap<String, f64>,
    width: u32,
    height: u32,
    notes: &mut Vec<String>,
) -> String {
    match id {
        // Core geometry & clip motion
        "nw.clip.motion" | "nw.video.geometry.transform" => {
            let scale = param(params, "scale", 1.0, 0.05, 8.0);
            let angle = param(params, "rotation_deg", 0.0, -360.0, 360.0);
            let w = ((width as f64 * scale).round() as u32).max(16);
            let h = ((height as f64 * scale).round() as u32).max(16);
            if angle.abs() < 0.01 {
                format!("scale={w}:{h}")
            } else {
                let rad = angle.to_radians();
                format!("scale={w}:{h},rotate={}:fillcolor=black@0", fmt_num(rad))
            }
        }
        "nw.video.geometry.flip_horizontal" => "hflip".to_owned(),
        "nw.video.geometry.flip_vertical" => "vflip".to_owned(),
        "nw.video.geometry.corner_pin" => {
            let x0 = param_int(params, "x0", 0, 0, width as i64);
            let y0 = param_int(params, "y0", 0, 0, height as i64);
            let x1 = param_int(params, "x1", width as i64, 0, width as i64);
            let y1 = param_int(params, "y1", 0, 0, height as i64);
            let x2 = param_int(params, "x2", 0, 0, width as i64);
            let y2 = param_int(params, "y2", height as i64, 0, height as i64);
            let x3 = param_int(params, "x3", width as i64, 0, width as i64);
            let y3 = param_int(params, "y3", height as i64, 0, height as i64);
            format!("perspective=x0={x0}:y0={y0}:x1={x1}:y1={y1}:x2={x2}:y2={y2}:x3={x3}:y3={y3}")
        }
        "nw.video.geometry.planar_3d" | "nw.video.geometry.planar_xyz" => {
            let angle = param(params, "angle_deg", 15.0, -180.0, 180.0);
            format!(
                "perspective=x0=0:y0=0:x1=W:y1=H*0.08:x2=0:y2=H:x3=W:y3=H*0.92,rotate={}:fillcolor=black@0",
                fmt_num(angle.to_radians())
            )
        }
        "nw.video.geometry.radial_lens"
        | "nw.video.warp.lens"
        | "nw.video.warp.optics_compensation" => {
            let k1 = param(params, "k1", 0.0, -1.0, 1.0);
            let k2 = param(params, "k2", 0.0, -1.0, 1.0);
            format!(
                "lenscorrection=cx=0.5:cy=0.5:k1={}:k2={}",
                fmt_num(k1),
                fmt_num(k2)
            )
        }
        "nw.video.geometry.loupe" => {
            let zoom = param(params, "magnification", 2.0, 1.0, 8.0);
            let cw = ((width as f64 / zoom).round() as u32).max(16);
            let ch = ((height as f64 / zoom).round() as u32).max(16);
            format!("crop={cw}:{ch}:(iw-{cw})/2:(ih-{ch})/2,scale={width}:{height}")
        }
        "nw.video.geometry.mirror_line" => {
            "crop=iw/2:ih:0:0,split[l][r];[r]hflip[rf];[l][rf]hstack".to_owned()
        }
        "nw.video.geometry.wrap_offset" => {
            let ox = param_int(params, "offset_x", (width / 4) as i64, 0, width as i64);
            let oy = param_int(params, "offset_y", 0, 0, height as i64);
            format!(
                "scroll=h=0:v=0:hpos={:.10}:vpos={:.10}",
                scroll_position(ox, width),
                scroll_position(oy, height)
            )
        }
        "nw.video.geometry.spherize" => {
            let k1 = param(params, "strength", 0.4, -1.0, 1.0);
            format!("lenscorrection=cx=0.5:cy=0.5:k1={}:k2=0", fmt_num(k1))
        }
        "nw.video.geometry.twirl" => {
            let strength = param(
                params,
                "angle",
                0.5,
                -std::f64::consts::TAU,
                std::f64::consts::TAU,
            );
            notes.push(
                "FFmpeg rotate does not expose pixel X/Y/W/H; lowered via bounded radial time twist."
                    .to_owned(),
            );
            format!(
                "rotate='{}*sin(2*PI*t/4)':fillcolor=black@0",
                fmt_num(strength)
            )
        }
        "nw.video.geometry.wave" | "nw.video.geometry.turbulence" => {
            let amp = param(params, "amplitude", 8.0, 0.0, 64.0);
            let freq = param(params, "frequency", 0.05, 0.001, 0.5);
            notes.push(
                "Wave/turbulent displace approximated via bounded lens/rotate perturbation."
                    .to_owned(),
            );
            format!(
                "rotate='{}*sin(2*PI*t*{})':fillcolor=black@0",
                fmt_num(amp * 0.005),
                fmt_num(freq * 20.0)
            )
        }

        // Motion presets
        "nw.video.motion.camera_shake" | "nw.video.motion.wiggle" => {
            let amp = param(params, "amplitude", 12.0, 0.0, 64.0);
            let freq = param(params, "frequency", 4.0, 0.1, 20.0);
            format!(
                "crop=iw-{m}:ih-{m}:'{h}+{h}*sin(2*PI*t*{f})':'{h}+{h}*cos(2*PI*t*{f}*1.3)'",
                m = fmt_num(amp * 2.0),
                h = fmt_num(amp),
                f = fmt_num(freq)
            )
        }
        "nw.video.motion.grow" => {
            "zoompan=z='min(zoom+0.002,1.5)':d=1:x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)'"
                .to_owned()
        }
        "nw.video.motion.shrink" => {
            "zoompan=z='max(1.5-on*0.002,1.0)':d=1:x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)'"
                .to_owned()
        }
        "nw.video.motion.move" => {
            let speed = param(params, "speed", 0.05, -1.0, 1.0);
            format!("scroll=h={}:v=0", fmt_num(speed))
        }
        "nw.video.motion.spin" => {
            let speed = param(params, "rpm", 10.0, -120.0, 120.0);
            format!(
                "rotate='t*{}':fillcolor=black@0",
                fmt_num(speed * std::f64::consts::PI / 30.0)
            )
        }

        // Layout, Resize, Bounds, Stabilize & Analysis
        "nw.video.layout.spacer" | "nw.video.bounds.expand" => {
            let margin = param_int(params, "padding", 32, 0, 512) as u32;
            let nw = width.saturating_add(margin.saturating_mul(2));
            let nh = height.saturating_add(margin.saturating_mul(2));
            format!("pad={nw}:{nh}:{margin}:{margin}:color=black@0")
        }
        "nw.video.resize.detail" => {
            let nw = param_int(params, "width", width as i64, 16, 16_384);
            let nh = param_int(params, "height", height as i64, 16, 16_384);
            format!("scale={nw}:{nh}:flags=lanczos,cas=strength=0.35")
        }
        "nw.video.stabilize" => {
            let smoothing = param_int(params, "smoothing", 10, 1, 60);
            notes.push(
                "Two-pass vidstabdetect precedes vidstabtransform in execution planner.".to_owned(),
            );
            format!("vidstabtransform=smoothing={smoothing}:interpol=bicubic")
        }
        "nw.video.analysis.alpha_align" => "cropdetect=limit=24:round=2:reset=0".to_owned(),
        "nw.video.analysis.auto_reframe" => {
            let nw = (height.saturating_mul(9) / 16).max(16);
            format!("crop={nw}:{height}:(iw-{nw})/2:0")
        }

        // Tiling
        "nw.video.tile.clone" | "nw.video.tile.repeat" | "nw.video.tile.replicate" => {
            let cols = param_int(params, "cols", 2, 1, 8);
            let rows = param_int(params, "rows", 2, 1, 8);
            format!("tile={cols}x{rows}")
        }
        "nw.video.tile.expand_repeat" | "nw.video.tile.motion" => {
            let ox = param(params, "offset_x", 0.0, -1.0, 1.0);
            let oy = param(params, "offset_y", 0.0, -1.0, 1.0);
            format!("scroll=h={}:v={}", fmt_num(ox), fmt_num(oy))
        }
        "nw.video.tile.hex" | "nw.video.tile.kaleidoscope" => {
            notes.push(
                "Kaleidoscope/hex tile composed via mirrored hstack+vstack quadrant symmetry."
                    .to_owned(),
            );
            "crop=iw/2:ih/2:0:0,split[a][b];[b]hflip[bf];[a][bf]hstack,split[t][bt];[bt]vflip[btf];[t][btf]vstack".to_owned()
        }

        // VR / Spherical (v360)
        "nw.video.vr.projection_convert" => {
            let yaw = param(params, "yaw", 0.0, -180.0, 180.0);
            let pitch = param(params, "pitch", 0.0, -90.0, 90.0);
            format!("v360=e:e:yaw={}:pitch={}", fmt_num(yaw), fmt_num(pitch))
        }
        "nw.video.vr.rotate" => {
            let yaw = param(params, "yaw", 0.0, -180.0, 180.0);
            let pitch = param(params, "pitch", 0.0, -90.0, 90.0);
            let roll = param(params, "roll", 0.0, -180.0, 180.0);
            format!(
                "v360=e:e:yaw={}:pitch={}:roll={}",
                fmt_num(yaw),
                fmt_num(pitch),
                fmt_num(roll)
            )
        }
        "nw.video.vr.fov_projection" | "nw.video.vr.view_extract" => {
            let fov = param(params, "fov", 90.0, 30.0, 150.0);
            let yaw = param(params, "yaw", 0.0, -180.0, 180.0);
            format!(
                "v360=e:flat:h_fov={}:yaw={}:w={width}:h={height}",
                fmt_num(fov),
                fmt_num(yaw)
            )
        }
        "nw.video.vr.plane_projection" => format!("v360=flat:e:w={width}:h={height}"),
        "nw.video.vr.tiny_planet" => format!("v360=e:stereographic:pitch=-90:w={width}:h={height}"),
        "nw.video.vr.blur" => {
            let s = param(params, "sigma", 4.0, 0.1, 32.0);
            format!("v360=e:e,gblur=sigma={}", fmt_num(s))
        }
        "nw.video.vr.chromatic_aberration" => "v360=e:e,rgbashift=rh=4:bh=-4".to_owned(),
        "nw.video.vr.color_field" => "v360=e:e,colorbalance=rm=0.1:bm=0.15".to_owned(),
        "nw.video.vr.denoise" => "v360=e:e,hqdn3d=1.5:1.5:4:4".to_owned(),
        "nw.video.vr.fractal_noise" => "v360=e:e,noise=alls=14:allf=t+u".to_owned(),
        "nw.video.vr.glitch" => {
            "v360=e:e,rgbashift=rh=8:rv=2:bh=-8,noise=alls=18:allf=t".to_owned()
        }
        "nw.video.vr.glow" => "v360=e:e,gblur=sigma=8".to_owned(),
        "nw.video.vr.sharpen" => "v360=e:e,unsharp=lx=5:ly=5:la=1.0".to_owned(),

        // Time / Retime
        "nw.clip.time_map" | "nw.video.time.retime" => {
            let speed = param(params, "speed", 1.0, 0.1, 8.0);
            format!("setpts={}*PTS", fmt_num(1.0 / speed))
        }
        "nw.video.time.echo" => {
            let frames = param_int(params, "frames", 4, 2, 16);
            format!("tmix=frames={frames}:weights='1 0.8 0.6 0.4'")
        }
        "nw.video.time.hold_rate" => {
            let fps = param(params, "fps", 12.0, 1.0, 60.0);
            format!("fps={}", fmt_num(fps))
        }
        "nw.video.time.wide_average" => {
            let frames = param_int(params, "frames", 5, 2, 15);
            format!("tmix=frames={frames}")
        }
        "nw.video.time.motion_blur" | "nw.video.time.optical_motion_blur" => {
            let fps = param_int(params, "fps", 60, 24, 120);
            format!("minterpolate=fps={fps}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir")
        }
        "nw.video.time.difference" => "tblend=all_mode=difference".to_owned(),
        "nw.video.time.displacement_map" => {
            notes.push("Time displacement approximated via lagged frame decay.".to_owned());
            "lagfun=decay=0.85".to_owned()
        }

        // Remaining warp capabilities (`nw.video.warp.*`)
        _ if id.starts_with("nw.video.warp.") => {
            let k1 = param(params, "strength", 0.25, -1.0, 1.0);
            notes.push(format!(
                "Warp capability '{id}' lowered via bounded lens/perspective distortion."
            ));
            match id {
                "nw.video.warp.bulge" | "nw.video.warp.sphere" => {
                    format!("lenscorrection=cx=0.5:cy=0.5:k1={}:k2=0.1", fmt_num(k1))
                }
                "nw.video.warp.polar_coordinates" => {
                    format!("v360=flat:stereographic:w={width}:h={height}")
                }
                "nw.video.warp.slant" => {
                    "perspective=x0=W*0.08:y0=0:x1=W:y1=0:x2=0:y2=H:x3=W*0.92:y3=H".to_owned()
                }
                "nw.video.warp.split" | "nw.video.warp.split_independent" => {
                    "crop=iw/2:ih:0:0,pad=iw*2:ih:0:0".to_owned()
                }
                "nw.video.warp.ripple"
                | "nw.video.warp.ripple_pulse"
                | "nw.video.warp.water_caustic" => {
                    format!(
                        "lenscorrection=cx=0.5:cy=0.5:k1={}:k2={}",
                        fmt_num(k1 * 0.6),
                        fmt_num(-k1 * 0.3)
                    )
                }
                _ => {
                    let s = fmt_num(k1 * 0.08);
                    format!("rotate='{s}*sin(2*PI*t)':fillcolor=black@0")
                }
            }
        }
        _ => "null".to_owned(),
    }
}
