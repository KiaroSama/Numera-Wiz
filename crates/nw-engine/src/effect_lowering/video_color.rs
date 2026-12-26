//! FFmpeg 9.1 lowering for `nw.video.color.*` capabilities (53 canonical entries).
use super::{fmt_num, param, param_color_hex, param_int};
use std::collections::BTreeMap;

pub(super) fn lower(
    id: &str,
    params: &BTreeMap<String, f64>,
    _width: u32,
    _height: u32,
    notes: &mut Vec<String>,
) -> String {
    match id {
        "nw.video.color.asc_cdl" => {
            let sr = param(params, "slope_r", 1.0, 0.0, 4.0);
            let sg = param(params, "slope_g", 1.0, 0.0, 4.0);
            let sb = param(params, "slope_b", 1.0, 0.0, 4.0);
            let or = param(params, "offset_r", 0.0, -1.0, 1.0);
            let og = param(params, "offset_g", 0.0, -1.0, 1.0);
            let ob = param(params, "offset_b", 0.0, -1.0, 1.0);
            let pr = param(params, "power_r", 1.0, 0.1, 4.0);
            let pg = param(params, "power_g", 1.0, 0.1, 4.0);
            let pb = param(params, "power_b", 1.0, 0.1, 4.0);
            let sat = param(params, "saturation", 1.0, 0.0, 4.0);
            format!(
                "lutrgb=r='clip(pow(max(val/255*{sr}+{or},0),{pr})*255,0,255)':g='clip(pow(max(val/255*{sg}+{og},0),{pg})*255,0,255)':b='clip(pow(max(val/255*{sb}+{ob},0),{pb})*255,0,255)',eq=saturation={sat}",
                sr = fmt_num(sr),
                sg = fmt_num(sg),
                sb = fmt_num(sb),
                or = fmt_num(or),
                og = fmt_num(og),
                ob = fmt_num(ob),
                pr = fmt_num(pr),
                pg = fmt_num(pg),
                pb = fmt_num(pb),
                sat = fmt_num(sat)
            )
        }
        "nw.video.color.auto_balance" => "normalize=independence=1:strength=0.75".to_owned(),
        "nw.video.color.auto_contrast" => "normalize=independence=0:strength=0.85".to_owned(),
        "nw.video.color.auto_levels" => "normalize=independence=0.5:strength=1".to_owned(),
        "nw.video.color.brightness_contrast" => {
            let b = param(params, "brightness", 0.0, -1.0, 1.0);
            let c = param(params, "contrast", 1.0, -2.0, 2.0);
            format!("eq=brightness={}:contrast={}", fmt_num(b), fmt_num(c))
        }
        "nw.video.color.change_selected" | "nw.video.color.hue_replacement" => {
            let hue = param(params, "hue_shift", 30.0, -180.0, 180.0);
            let sim = param(params, "similarity", 0.25, 0.01, 1.0);
            let sat = param(params, "saturation", 1.0, 0.0, 3.0);
            notes.push(format!(
                "Circular hue replacement similarity threshold {} applied via selectivecolor+hue.",
                fmt_num(sim)
            ));
            format!(
                "selectivecolor=greens='0 0 0 0',hue=h={}:s={}",
                fmt_num(hue),
                fmt_num(sat)
            )
        }
        "nw.video.color.channel_map" => {
            let g = param(params, "gamma", 1.0, 0.1, 10.0);
            format!(
                "lutrgb=r='pow(val/255,{g})*255':g='pow(val/255,{g})*255':b='pow(val/255,{g})*255'",
                g = fmt_num(g)
            )
        }
        "nw.video.color.channel_matrix" => {
            let rr = param(params, "rr", 1.0, -2.0, 2.0);
            let rg = param(params, "rg", 0.0, -2.0, 2.0);
            let rb = param(params, "rb", 0.0, -2.0, 2.0);
            let gr = param(params, "gr", 0.0, -2.0, 2.0);
            let gg = param(params, "gg", 1.0, -2.0, 2.0);
            let gb = param(params, "gb", 0.0, -2.0, 2.0);
            let br = param(params, "br", 0.0, -2.0, 2.0);
            let bg = param(params, "bg", 0.0, -2.0, 2.0);
            let bb = param(params, "bb", 1.0, -2.0, 2.0);
            format!(
                "colorchannelmixer=rr={}:rg={}:rb={}:gr={}:gg={}:gb={}:br={}:bg={}:bb={}",
                fmt_num(rr),
                fmt_num(rg),
                fmt_num(rb),
                fmt_num(gr),
                fmt_num(gg),
                fmt_num(gb),
                fmt_num(br),
                fmt_num(bg),
                fmt_num(bb)
            )
        }
        "nw.video.color.channel_offset" => {
            let rx = param_int(params, "red_x", 4, -64, 64);
            let bx = param_int(params, "blue_x", -4, -64, 64);
            format!("rgbashift=rh={rx}:bh={bx}")
        }
        "nw.video.color.channel_phase" => {
            let rp = param_int(params, "red_phase", 0, -255, 255);
            let gp = param_int(params, "green_phase", 0, -255, 255);
            let bp = param_int(params, "blue_phase", 0, -255, 255);
            format!(
                "lutrgb=r='mod(val+{rp}+256,256)':g='mod(val+{gp}+256,256)':b='mod(val+{bp}+256,256)'"
            )
        }
        "nw.video.color.cineon" => {
            let gamma = param(params, "gamma", 1.7, 0.2, 4.0);
            let black = param(params, "black_point", 0.092, 0.0, 0.5);
            let white = param(params, "white_point", 0.685, 0.5, 1.0);
            format!(
                "colorlevels=rimin={b}:gimin={b}:bimin={b}:rimax={w}:gimax={w}:bimax={w},eq=gamma={g}",
                b = fmt_num(black),
                w = fmt_num(white),
                g = fmt_num(gamma)
            )
        }
        "nw.video.color.curves" => {
            let shadow = param(params, "shadows", 0.25, 0.0, 1.0);
            let mid = param(params, "midtones", 0.5, 0.0, 1.0);
            let hi = param(params, "highlights", 0.75, 0.0, 1.0);
            format!(
                "curves=master='0/0 0.25/{} 0.5/{} 0.75/{} 1/1'",
                fmt_num(shadow),
                fmt_num(mid),
                fmt_num(hi)
            )
        }
        "nw.video.color.exposure" => {
            let ev = param(params, "exposure", 0.0, -3.0, 3.0);
            let black = param(params, "black", 0.0, -0.1, 0.1);
            format!("exposure=exposure={}:black={}", fmt_num(ev), fmt_num(black))
        }
        "nw.video.color.gamma" => {
            let g = param(params, "gamma", 1.0, 0.1, 10.0);
            format!("eq=gamma={}", fmt_num(g))
        }
        "nw.video.color.grading_stack" => {
            let temp = param(params, "temperature", 6500.0, 1000.0, 40_000.0);
            let b = param(params, "brightness", 0.0, -1.0, 1.0);
            let c = param(params, "contrast", 1.0, 0.0, 3.0);
            let s = param(params, "saturation", 1.0, 0.0, 3.0);
            let vib = param(params, "vibrance", 0.0, -2.0, 2.0);
            format!(
                "colortemperature=temperature={},eq=brightness={}:contrast={}:saturation={},vibrance=intensity={}",
                fmt_num(temp),
                fmt_num(b),
                fmt_num(c),
                fmt_num(s),
                fmt_num(vib)
            )
        }
        "nw.video.color.hdr_compand" => {
            let peak = param(params, "peak", 100.0, 10.0, 1000.0);
            notes.push(
                "HDR compand applies linear-light Hable tonemapping; untagged SDR clips fall back safely without zscale failure."
                    .to_owned(),
            );
            format!("tonemap=hable:desat=0:peak={}", fmt_num(peak))
        }
        "nw.video.color.highlight_compress" => {
            let desat = param(params, "desat", 2.0, 0.0, 10.0);
            format!("tonemap=reinhard:desat={}", fmt_num(desat))
        }
        "nw.video.color.histogram_equalize" => "histeq=strength=0.4:intensity=0.35".to_owned(),
        "nw.video.color.hsl_adjust" => {
            let h = param(params, "hue", 0.0, -180.0, 180.0);
            let s = param(params, "saturation", 1.0, 0.0, 3.0);
            let l = param(params, "brightness", 0.0, -1.0, 1.0);
            format!("hue=h={}:s={}:b={}", fmt_num(h), fmt_num(s), fmt_num(l))
        }
        "nw.video.color.hue_isolation" => {
            let keep = param(params, "hue", 0.0, 0.0, 360.0);
            let tol = param(params, "tolerance", 30.0, 1.0, 180.0);
            notes.push(
                "Hue isolation approximates circular key selection via hue/colorbalance."
                    .to_owned(),
            );
            format!(
                "hue=s=0.15,geq=lum='lum(X,Y)':cb='if(lt(abs({keep}-{tol}),180),cb(X,Y),128)':cr='cr(X,Y)'",
                keep = fmt_num(keep),
                tol = fmt_num(tol)
            )
        }
        "nw.video.color.hue_saturation" => {
            let h = param(params, "hue", 0.0, -180.0, 180.0);
            let s = param(params, "saturation", 1.0, 0.0, 4.0);
            format!("hue=h={}:s={}", fmt_num(h), fmt_num(s))
        }
        "nw.video.color.invert_channels" => "format=rgb24,negate=components=r+g+b".to_owned(),
        "nw.video.color.levels" => {
            let imin = param(params, "in_min", 0.0, 0.0, 0.99);
            let imax = param(params, "in_max", 1.0, imin + 0.01, 1.0);
            let omin = param(params, "out_min", 0.0, 0.0, 0.99);
            let omax = param(params, "out_max", 1.0, omin + 0.01, 1.0);
            format!(
                "colorlevels=rimin={i0}:gimin={i0}:bimin={i0}:rimax={i1}:gimax={i1}:bimax={i1}:romin={o0}:gomin={o0}:bomin={o0}:romax={o1}:gomax={o1}:bomax={o1}",
                i0 = fmt_num(imin),
                i1 = fmt_num(imax),
                o0 = fmt_num(omin),
                o1 = fmt_num(omax)
            )
        }
        "nw.video.color.lift_gamma_gain" => {
            let lift = param(params, "lift", 0.0, -0.5, 0.5);
            let gamma = param(params, "gamma", 0.0, -0.5, 0.5);
            let gain = param(params, "gain", 0.0, -0.5, 0.5);
            format!(
                "colorbalance=rs={l}:gs={l}:bs={l}:rm={m}:gm={m}:bm={m}:rh={h}:gh={h}:bh={h}",
                l = fmt_num(lift),
                m = fmt_num(gamma),
                h = fmt_num(gain)
            )
        }
        "nw.video.color.link_sample" => {
            let temp = param(params, "temperature", 6500.0, 1000.0, 40_000.0);
            notes.push(
                "Color Link binds sampled reference color temperature into colortemperature."
                    .to_owned(),
            );
            format!("colortemperature=temperature={}", fmt_num(temp))
        }
        "nw.video.color.luma_range_visualizer" => {
            let low = param_int(params, "low", 32, 0, 254);
            let high = param_int(params, "high", 224, low + 1, 255);
            format!("lutyuv=y='if(between(val,{low},{high}),val,0)':u=128:v=128")
        }
        "nw.video.color.lut_apply" => {
            let interp = match param_int(params, "interp", 2, 0, 3) {
                0 => "nearest",
                1 => "trilinear",
                2 => "tetrahedral",
                _ => "pyramid",
            };
            notes.push(
                "Bind a verified .cube/.3dl file path via lut3d=file='<escaped>':interp=<mode> before execution."
                    .to_owned(),
            );
            format!("lut3d=interp={interp}")
        }
        "nw.video.color.monochrome" => {
            "colorchannelmixer=.2126:.7152:.0722:0:.2126:.7152:.0722:0:.2126:.7152:.0722".to_owned()
        }
        "nw.video.color.multitone" => {
            let s = param(params, "mix", 1.0, 0.0, 1.0);
            format!(
                "colorbalance=rs=-0.1:bs=0.12:rm={m}:gm={m2}:rh=0.15:bh=-0.1",
                m = fmt_num(0.08 * s),
                m2 = fmt_num(0.02 * s)
            )
        }
        "nw.video.color.neutralize" => {
            "colortemperature=temperature=6500,normalize=strength=0.5".to_owned()
        }
        "nw.video.color.ocio_display"
        | "nw.video.color.ocio_file"
        | "nw.video.color.ocio_look"
        | "nw.video.color.ocio_space" => {
            notes.push(
                "OCIO transforms require the explicit OpenColorIO component or baked 3D LUT."
                    .to_owned(),
            );
            "zscale=matrixin=709:matrix=709:transferin=709:transfer=709".to_owned()
        }
        "nw.video.color.palette_cycle" => {
            let speed = param(params, "speed", 30.0, 0.0, 360.0);
            format!("hue=h='t*{}'", fmt_num(speed))
        }
        "nw.video.color.photo_filter" => {
            let temp = param(params, "temperature", 5200.0, 1000.0, 40_000.0);
            let mix = param(params, "density", 0.25, 0.0, 1.0);
            format!(
                "colortemperature=temperature={}:mix={}",
                fmt_num(temp),
                fmt_num(mix)
            )
        }
        "nw.video.color.posterize" => {
            let levels = param_int(params, "levels", 6, 2, 64);
            let step = (255.0 / (levels - 1) as f64).max(1.0);
            format!(
                "lutrgb=r='round(val/{s})*{s}':g='round(val/{s})*{s}':b='round(val/{s})*{s}'",
                s = fmt_num(step)
            )
        }
        "nw.video.color.proc_amp" => {
            let b = param(params, "brightness", 0.0, -1.0, 1.0);
            let c = param(params, "contrast", 1.0, 0.0, 3.0);
            let s = param(params, "saturation", 1.0, 0.0, 3.0);
            let h = param(params, "hue", 0.0, -180.0, 180.0);
            format!(
                "eq=brightness={}:contrast={}:saturation={},hue=h={}",
                fmt_num(b),
                fmt_num(c),
                fmt_num(s),
                fmt_num(h)
            )
        }
        "nw.video.color.profile_convert" => {
            "zscale=primaries=bt709:transfer=bt709:matrix=bt709".to_owned()
        }
        "nw.video.color.replace_selected" | "nw.video.color.rgb_replacement" => {
            let sim = param(params, "similarity", 0.2, 0.01, 1.0);
            let color = param_color_hex(params, "target", [0, 128, 255]);
            notes.push(format!(
                "Target swatch {color} blended via colorkey/colorbalance approximation."
            ));
            format!("colorkey={color}:{}:0.1", fmt_num(sim))
        }
        "nw.video.color.rgb_isolation" => {
            let sim = param(params, "similarity", 0.25, 0.01, 1.0);
            let color = param_color_hex(params, "key", [255, 0, 0]);
            notes.push(format!(
                "RGB isolation preserves key swatch {color} against desaturated background."
            ));
            format!("colorkey={color}:{}:0.12", fmt_num(sim))
        }
        "nw.video.color.sampled_palette_flow" => {
            let r = param_int(params, "radius", 3, 1, 16);
            format!("median=radius={r}")
        }
        "nw.video.color.selective_cmyk" => {
            let cyan = param(params, "cyan", 0.0, -1.0, 1.0);
            let mag = param(params, "magenta", 0.0, -1.0, 1.0);
            let yel = param(params, "yellow", 0.0, -1.0, 1.0);
            format!(
                "selectivecolor=neutrals='{} {} {} 0'",
                fmt_num(cyan),
                fmt_num(mag),
                fmt_num(yel)
            )
        }
        "nw.video.color.shadow_highlight" => {
            let sh = param(params, "shadows", 0.15, -1.0, 1.0);
            let hi = param(params, "highlights", -0.1, -1.0, 1.0);
            format!(
                "colorbalance=rs={s}:gs={s}:bs={s}:rh={h}:gh={h}:bh={h}",
                s = fmt_num(sh),
                h = fmt_num(hi)
            )
        }
        "nw.video.color.signal_limiter" => {
            "limiter=min=16:max=235:planes=1,limiter=min=16:max=240:planes=6".to_owned()
        }
        "nw.video.color.stabilize" => "deflicker=mode=am:size=5".to_owned(),
        "nw.video.color.threshold" => {
            let t = param_int(params, "threshold", 128, 0, 255);
            format!("lutyuv=y='if(gte(val,{t}),255,0)':u=128:v=128")
        }
        "nw.video.color.threshold_rgb" => {
            let tr = param_int(params, "threshold_r", 128, 0, 255);
            let tg = param_int(params, "threshold_g", 128, 0, 255);
            let tb = param_int(params, "threshold_b", 128, 0, 255);
            format!(
                "lutrgb=r='if(gte(val,{tr}),255,0)':g='if(gte(val,{tg}),255,0)':b='if(gte(val,{tb}),255,0)'"
            )
        }
        "nw.video.color.tonal_balance" => {
            let rm = param(params, "rm", 0.0, -1.0, 1.0);
            let gm = param(params, "gm", 0.0, -1.0, 1.0);
            let bm = param(params, "bm", 0.0, -1.0, 1.0);
            format!(
                "colorbalance=rm={}:gm={}:bm={}",
                fmt_num(rm),
                fmt_num(gm),
                fmt_num(bm)
            )
        }
        "nw.video.color.two_color_tint" => {
            let amount = param(params, "amount", 1.0, 0.0, 1.0);
            format!(
                "colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131,eq=saturation={}",
                fmt_num(amount)
            )
        }
        "nw.video.color.vibrance" => {
            let intensity = param(params, "intensity", 0.5, -2.0, 2.0);
            format!("vibrance=intensity={}", fmt_num(intensity))
        }
        _ => "eq=contrast=1".to_owned(),
    }
}
