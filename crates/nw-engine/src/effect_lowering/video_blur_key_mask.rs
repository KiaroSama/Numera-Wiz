//! FFmpeg 9.1 lowering for blur, sharpen, denoise, key, mask, matte, noise, and composite effects.
use super::{fmt_num, param, param_color_hex, param_int};
use std::collections::BTreeMap;

pub(super) fn lower(
    id: &str,
    params: &BTreeMap<String, f64>,
    width: u32,
    height: u32,
    notes: &mut Vec<String>,
) -> String {
    match id {
        // Blur
        "nw.video.blur.gaussian" | "nw.video.blur.defocus_simple" => {
            let sigma = param(params, "sigma", 4.0, 0.1, 64.0);
            format!("gblur=sigma={}", fmt_num(sigma))
        }
        "nw.video.blur.box" => {
            let r = param_int(params, "radius", 4, 1, 64);
            format!("boxblur={r}:1")
        }
        "nw.video.blur.bilateral" => {
            let sigma_s = param(params, "sigma_s", 5.0, 0.1, 32.0);
            let sigma_r = param(params, "sigma_r", 0.1, 0.01, 1.0);
            format!(
                "bilateral=sigmaS={}:sigmaR={}",
                fmt_num(sigma_s),
                fmt_num(sigma_r)
            )
        }
        "nw.video.blur.channels" => {
            let rx = param(params, "radius", 3.0, 0.1, 32.0);
            format!("gblur=sigma={}:planes=1", fmt_num(rx))
        }
        "nw.video.blur.cross" => {
            let rx = param(params, "radius_x", 4.0, 0.1, 32.0);
            let ry = param(params, "radius_y", 4.0, 0.1, 32.0);
            format!("gblur=sigma={}:sigmaV={}", fmt_num(rx), fmt_num(ry))
        }
        "nw.video.blur.directional" => {
            let len = param(params, "length", 8.0, 0.5, 64.0);
            format!("gblur=sigma={}:sigmaV=0.1", fmt_num(len))
        }
        "nw.video.blur.vertical_soften" => {
            let sigma = param(params, "strength", 1.5, 0.1, 16.0);
            format!("gblur=sigma=0.1:sigmaV={}", fmt_num(sigma))
        }
        "nw.video.blur.smart" => {
            let lr = param(params, "radius", 2.0, 0.1, 5.0);
            let lt = param(params, "threshold", 10.0, -30.0, 30.0);
            format!("smartblur=lr={}:ls=-0.5:lt={}", fmt_num(lr), fmt_num(lt))
        }
        "nw.video.blur.aperture"
        | "nw.video.blur.depth_of_field"
        | "nw.video.blur.focus_region"
        | "nw.video.blur.radius_map" => {
            let r = param_int(params, "radius", 6, 1, 32);
            notes.push("Variable/aperture blur approximated with bounded avgblur kernel.".to_owned());
            format!("avgblur=sizeX={r}:sizeY={r}")
        }
        "nw.video.blur.radial" | "nw.video.blur.zoom" | "nw.video.blur.vector" => {
            let r = param_int(params, "radius", 5, 1, 32);
            notes.push("Radial/vector blur uses bounded isotropic blur pass.".to_owned());
            format!("avgblur=sizeX={r}:sizeY={r}")
        }

        // Sharpen
        "nw.video.sharpen.standard" => {
            let strength = param(params, "strength", 0.5, 0.0, 1.0);
            format!("cas=strength={}", fmt_num(strength))
        }
        "nw.video.sharpen.thresholded" => {
            let amount = param(params, "amount", 1.0, -2.0, 5.0);
            format!("unsharp=lx=5:ly=5:la={}", fmt_num(amount))
        }

        // Denoise & Restore
        "nw.video.denoise.grain" => {
            let s = param(params, "strength", 2.0, 0.5, 20.0);
            format!("nlmeans=s={}:p=7:r=15", fmt_num(s))
        }
        "nw.video.denoise.median" => {
            let r = param_int(params, "radius", 2, 1, 16);
            format!("median=radius={r}")
        }
        "nw.video.restore.dust_scratches" => {
            let r = param_int(params, "radius", 2, 1, 16);
            format!("median=radius={r},hqdn3d=1.5:1.5:3:3")
        }
        "nw.video.restore.wire_remove" => {
            // delogo needs one surrounding pixel on every side for interpolation.
            let x = param_int(params, "x", (width / 2) as i64, 1, width as i64 - 3);
            let y = param_int(params, "y", (height / 2) as i64, 1, height as i64 - 3);
            let w = param_int(params, "w", 16, 2, width as i64 - x - 1);
            let h = param_int(params, "h", (height / 2) as i64, 2, height as i64 - y - 1);
            format!("delogo=x={x}:y={y}:w={w}:h={h}")
        }

        // Keying
        "nw.video.key.advanced_chroma" | "nw.video.key.color_difference" => {
            let color = param_color_hex(params, "key", [0, 255, 0]);
            let sim = param(params, "similarity", 0.25, 0.01, 1.0);
            let blend = param(params, "blend", 0.1, 0.0, 1.0);
            format!(
                "chromakey={color}:{}:{},despill=type=green",
                fmt_num(sim),
                fmt_num(blend)
            )
        }
        "nw.video.key.rgb" | "nw.video.key.linear_color" | "nw.video.key.flat_background" => {
            let color = param_color_hex(params, "key", [0, 255, 0]);
            let sim = param(params, "similarity", 0.2, 0.01, 1.0);
            let blend = param(params, "blend", 0.08, 0.0, 1.0);
            format!("colorkey={color}:{}:{}", fmt_num(sim), fmt_num(blend))
        }
        "nw.video.key.color_range" => {
            let color = param_color_hex(params, "key", [0, 128, 255]);
            let sim = param(params, "similarity", 0.22, 0.01, 1.0);
            format!("colorkey={color}:{}:0.1", fmt_num(sim))
        }
        "nw.video.key.luma" | "nw.video.key.extract_range" => {
            let threshold = param(params, "threshold", 0.15, 0.0, 1.0);
            let tol = param(params, "tolerance", 0.1, 0.0, 1.0);
            let softness = param(params, "softness", 0.05, 0.0, 1.0);
            format!(
                "lumakey=threshold={}:tolerance={}:softness={}",
                fmt_num(threshold),
                fmt_num(tol),
                fmt_num(softness)
            )
        }
        "nw.video.key.difference_matte" => "blend=all_mode=difference".to_owned(),
        "nw.video.key.spill_suppress" | "nw.video.key.spill_advanced" => {
            let mix = param(params, "mix", 0.5, 0.0, 1.0);
            format!("despill=type=green:mix={}", fmt_num(mix))
        }

        // Alpha, Mask & Matte
        "nw.video.alpha.adjust" => {
            let opacity = param(params, "opacity", 1.0, 0.0, 1.0);
            format!("format=rgba,colorchannelmixer=aa={}", fmt_num(opacity))
        }
        "nw.video.alpha.outline" => {
            notes.push("Alpha outline uses dilation/edge detection on the alpha plane.".to_owned());
            "alphaextract,dilation,edgedetect=low=0.1:high=0.3".to_owned()
        }
        "nw.video.alpha.remove_matte_color" => {
            let color = param_color_hex(params, "matte", [0, 0, 0]);
            format!("colorkey={color}:0.08:0.05,despill=type=green")
        }
        "nw.video.mask.crop" => {
            let w = param_int(params, "w", width as i64, 16, width as i64);
            let h = param_int(params, "h", height as i64, 16, height as i64);
            let x = param_int(params, "x", 0, 0, width.saturating_sub(16) as i64);
            let y = param_int(params, "y", 0, 0, height.saturating_sub(16) as i64);
            format!("crop={w}:{h}:{x}:{y}")
        }
        "nw.video.mask.rounded_crop" => {
            let r = param_int(params, "radius", 32, 0, (width.min(height) / 2) as i64);
            format!("format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='if(gt(hypot(max(abs(X-W/2)-(W/2-{r}),0),max(abs(Y-H/2)-(H/2-{r}),0)),{r}),0,255)'")
        }
        "nw.video.mask.edge_feather" => {
            let sigma = param(params, "feather", 4.0, 0.1, 64.0);
            format!("format=yuva444p,gblur=sigma={}:planes=8", fmt_num(sigma))
        }
        "nw.video.mask.linear_wipe" => {
            let progress = param(params, "progress", 0.5, 0.0, 1.0);
            format!("format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='if(lt(X,W*{p}),255,0)'", p = fmt_num(progress))
        }
        "nw.video.mask.luma_wipe" | "nw.video.mask.track_matte" => "alphamerge".to_owned(),
        "nw.video.mask.block_reveal" => {
            let size = param_int(params, "block_size", 16, 2, 128);
            format!("pixelize=width={size}:height={size}")
        }
        "nw.video.mask.roughen" => {
            let s = param(params, "strength", 8.0, 1.0, 64.0);
            format!("noise=alls={}:allf=t", fmt_num(s))
        }
        "nw.video.matte.choke" | "nw.video.matte.choker" => {
            let erode = param_int(params, "choke", 1, -8, 8);
            if erode >= 0 {
                "erosion".to_owned()
            } else {
                "dilation".to_owned()
            }
        }
        "nw.video.matte.refine_hard" => "erosion,dilation".to_owned(),
        "nw.video.matte.refine_soft" => "gblur=sigma=1.5:planes=8".to_owned(),
        "nw.video.matte.depth"
        | "nw.video.matte.inner_outer"
        | "nw.video.matte.key_cleanup"
        | "nw.video.matte.numeric_id"
        | "nw.video.matte.vector_shape" => {
            notes.push("Auxiliary matte refinement lowered via maskedmerge/erosion primitive.".to_owned());
            "maskedmerge".to_owned()
        }

        // Morphology, Edges, Convolution, Fill, Pixelate
        "nw.video.morphology.min_max" => {
            let mode = param_int(params, "mode", 0, 0, 1);
            if mode == 0 {
                "erosion".to_owned()
            } else {
                "dilation".to_owned()
            }
        }
        "nw.video.edges" => "edgedetect=low=0.1:high=0.4:mode=colormix".to_owned(),
        "nw.video.filter.convolution" => {
            "convolution=0 -1 0 -1 5 -1 0 -1 0:0 -1 0 -1 5 -1 0 -1 0:0 -1 0 -1 5 -1 0 -1 0:0 -1 0 -1 5 -1 0 -1 0".to_owned()
        }
        "nw.video.fill.connected" => {
            let color = param_color_hex(params, "fill", [255, 255, 255]);
            notes.push("Connected fill approximated by color-keyed solid fill.".to_owned());
            format!("drawbox=x=0:y=0:w=iw:h=ih:color={color}@0.5:t=fill")
        }
        "nw.video.pixelate" => {
            let size = param_int(params, "block_size", 16, 2, 256);
            format!("pixelize=width={size}:height={size}")
        }

        // Noise & Grain
        "nw.video.noise.grain" | "nw.video.noise.grain_match" => {
            let strength = param_int(params, "strength", 12, 0, 100);
            format!("noise=alls={strength}:allf=t+u")
        }
        "nw.video.noise.alpha" => {
            let strength = param_int(params, "strength", 20, 0, 100);
            format!("format=rgba,noise=c3s={strength}:c3f=t+u")
        }
        "nw.video.noise.hsl" => {
            let luma = param_int(params, "luma", 10, 0, 100);
            let chroma = param_int(params, "chroma", 8, 0, 100);
            format!("noise=c0s={luma}:c1s={chroma}:c2s={chroma}:allf=t+u")
        }

        // Composite & Clip Composite
        "nw.clip.composite" => {
            let opacity = param(params, "opacity", 1.0, 0.0, 1.0);
            format!("format=rgba,colorchannelmixer=aa={}", fmt_num(opacity))
        }
        "nw.video.composite.blend" => {
            let opacity = param(params, "opacity", 1.0, 0.0, 1.0);
            format!("blend=all_mode=normal:all_opacity={}", fmt_num(opacity))
        }
        "nw.video.composite.depth_fog" => {
            let opacity = param(params, "density", 0.35, 0.0, 1.0);
            format!("vignette=angle=PI/3,eq=brightness={}", fmt_num(opacity * 0.2))
        }
        "nw.video.composite.original" => "blend=all_mode=normal:all_opacity=0.5".to_owned(),
        "nw.video.composite.solid" => {
            let color = param_color_hex(params, "color", [0, 0, 0]);
            let opacity = param(params, "opacity", 0.5, 0.0, 1.0);
            format!("drawbox=x=0:y=0:w=iw:h=ih:color={color}@{}:t=fill", fmt_num(opacity))
        }

        // Inspect
        "nw.video.inspect.overbrights" => {
            "signalstats,drawbox=x=0:y=0:w=16:h=16:color=0xFF0000@0.6:t=fill".to_owned()
        }

        _ => "null".to_owned(),
    }
}
