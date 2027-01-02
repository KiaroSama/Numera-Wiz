//! FFmpeg 9.1 lowering for generators, lighting, shadow, relief, stylize, text, channels, and scopes.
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
        // Generators
        "nw.video.generate.fill" | "nw.video.generate.sample_fill" => {
            let color = param_color_hex(params, "color", [32, 64, 128]);
            format!("color=c={color}:s={width}x{height}")
        }
        "nw.video.generate.gradient"
        | "nw.video.generate.two_color_ramp"
        | "nw.video.generate.four_color_field" => {
            let c0 = param_color_hex(params, "c0", [16, 24, 48]);
            let c1 = param_color_hex(params, "c1", [64, 144, 224]);
            format!("gradients=s={width}x{height}:c0={c0}:c1={c1}:nb_colors=2")
        }
        "nw.video.generate.fractal_mandelbrot" => {
            let maxiter = param_int(params, "iterations", 128, 16, 1024);
            format!("mandelbrot=s={width}x{height}:maxiter={maxiter}")
        }
        "nw.video.generate.checkerboard" | "nw.video.generate.grid" => {
            format!("testsrc2=s={width}x{height}")
        }
        "nw.video.generate.cellular_noise"
        | "nw.video.generate.fractal_noise"
        | "nw.video.generate.turbulent_noise" => {
            let seed = param_int(params, "seed", 1, 0, 10_000);
            format!("life=s={width}x{height}:seed={seed},gblur=sigma=3")
        }
        _ if id.starts_with("nw.video.generate.") => {
            let color = param_color_hex(params, "color", [255, 255, 255]);
            notes.push(format!("Procedural generator '{id}' lowered via bounded drawbox/color primitive."));
            format!("color=c=black:s={width}x{height},drawbox=x=iw/4:y=ih/4:w=iw/2:h=ih/2:color={color}@0.8:t=4")
        }

        // Lighting
        "nw.video.light.vignette" => {
            let angle = param(params, "angle", std::f64::consts::PI / 5.0, 0.05, 1.5);
            format!("vignette=angle={}", fmt_num(angle))
        }
        "nw.video.light.strobe" => {
            let hz = param(params, "frequency", 4.0, 0.5, 30.0);
            format!("eq=brightness='0.4*gt(sin(2*PI*t*{}),0.7)':eval=frame", fmt_num(hz))
        }
        "nw.video.light.glow"
        | "nw.video.light.alpha_glow"
        | "nw.video.light.edge_glow"
        | "nw.video.light.multiscale_glow"
        | "nw.video.light.echo_glow" => {
            let sigma = param(params, "radius", 8.0, 0.5, 64.0);
            format!(
                "split[base][gl];[gl]gblur=sigma={}[blr];[base][blr]blend=all_mode=screen:all_opacity=0.6",
                fmt_num(sigma)
            )
        }
        "nw.video.light.glint"
        | "nw.video.light.lens_flare"
        | "nw.video.light.leaks"
        | "nw.video.light.radial_rays"
        | "nw.video.light.surface_lighting"
        | "nw.video.light.sweep" => {
            let amount = param(params, "intensity", 0.35, 0.0, 1.0);
            format!(
                "vignette=mode=forward:angle=0.8,eq=brightness={}:contrast=1.1",
                fmt_num(amount * 0.25)
            )
        }

        // Shadows
        "nw.video.shadow.drop" | "nw.video.shadow.long" | "nw.video.shadow.radial" => {
            let dx = param_int(params, "offset_x", 8, -128, 128);
            let dy = param_int(params, "offset_y", 8, -128, 128);
            format!("drawbox=x={dx}:y={dy}:w=iw:h=ih:color=black@0.35:t=fill")
        }

        // Relief & Emboss
        "nw.video.relief.emboss" => {
            "convolution=-2 -1 0 -1 1 1 0 1 2:-2 -1 0 -1 1 1 0 1 2:-2 -1 0 -1 1 1 0 1 2:-2 -1 0 -1 1 1 0 1 2".to_owned()
        }
        "nw.video.relief.color_emboss"
        | "nw.video.relief.alpha_bevel"
        | "nw.video.relief.bevel_edges"
        | "nw.video.relief.blob"
        | "nw.video.relief.environment"
        | "nw.video.relief.glass"
        | "nw.video.relief.plastic"
        | "nw.video.relief.texturize" => {
            "convolution=-1 -1 0 -1 1 1 0 1 1:-1 -1 0 -1 1 1 0 1 1:-1 -1 0 -1 1 1 0 1 1:-1 -1 0 -1 1 1 0 1 1".to_owned()
        }

        // Stylize, Texture & Paint
        "nw.video.stylize.cartoon" => {
            "edgedetect=low=0.1:high=0.3:mode=colormix,eq=saturation=1.4".to_owned()
        }
        "nw.video.stylize.brush_strokes" => "median=radius=3,unsharp=lx=5:ly=5:la=0.8".to_owned(),
        "nw.video.stylize.block_load" => "pixelize=width=16:height=16".to_owned(),
        "nw.video.stylize.scatter" => "noise=alls=20:allf=u".to_owned(),
        "nw.video.texture.weave" => "drawgrid=width=8:height=8:thickness=1:color=white@0.25".to_owned(),
        "nw.video.paint.stroke" | "nw.video.paint.vector" | "nw.video.paint.write_on" => {
            notes.push("Vector paint overlay uses FFmpeg 9.1 drawvg script syntax.".to_owned());
            "drawvg=script='M 0 0 L 16 0 L 16 16 L 0 16 Z'".to_owned()
        }

        // Text & Graphics (explicit fontfile avoids Windows fontconfig lookup failure)
        "nw.video.text.burnin" | "nw.video.text.clip_name" | "nw.graphic.text_layer" => {
            let size = param_int(params, "font_size", 32, 8, 256);
            let font_opt = default_drawtext_font_opt(notes);
            format!(
                "drawtext={font_opt}text='Numera Wiz':fontsize={size}:fontcolor=white:x=(w-text_w)/2:y=h-th-32"
            )
        }
        "nw.video.text.timecode" => {
            let font_opt = default_drawtext_font_opt(notes);
            format!(
                "drawtext={font_opt}text='%{{pts\\:hms}}':fontsize=28:fontcolor=white:box=1:boxcolor=black@0.5:x=24:y=24"
            )
        }
        "nw.video.text.number_overlay" => {
            let font_opt = default_drawtext_font_opt(notes);
            format!("drawtext={font_opt}text='%{{frame_num}}':fontsize=28:fontcolor=white:x=24:y=24")
        }
        "nw.video.text.path" => {
            notes.push("Path text requires drawvg/Cairo glyph layout bounds.".to_owned());
            let font_opt = default_drawtext_font_opt(notes);
            format!("drawtext={font_opt}text='Numera Wiz':fontsize=28:fontcolor=white:x=24:y=h/2")
        }
        "nw.graphic.shape_layer" => {
            let color = param_color_hex(params, "color", [64, 160, 255]);
            format!("drawbox=x=iw/4:y=ih/4:w=iw/2:h=ih/2:color={color}@0.9:t=fill")
        }

        // Channels, Auxiliary & Stereo
        "nw.video.channels.arithmetic"
        | "nw.video.channels.calculate"
        | "nw.video.channels.combine_arithmetic" => "blend=all_mode=addition".to_owned(),
        "nw.video.channels.convert"
        | "nw.video.channels.set_from_layers"
        | "nw.video.channels.swizzle" => "colorchannelmixer=rr=1:gg=1:bb=1".to_owned(),
        "nw.video.auxiliary.channel_extract"
        | "nw.video.auxiliary.channels_remap"
        | "nw.video.auxiliary.id_visualize" => "extractplanes=y".to_owned(),
        "nw.video.stereo.compose" => "stereo3d=sbsl:arcd".to_owned(),

        // Audio Visualizations (explicit [0:a] pad avoids FFmpeg 9.1 filter_complex binding errors)
        "nw.video.visualize.audio_spectrum" => {
            format!("[0:a]showspectrum=s={width}x{height}:mode=combined:color=intensity")
        }
        "nw.video.visualize.audio_waveform" => {
            format!("[0:a]showwaves=s={width}x{height}:mode=line:colors=0x38BDF8")
        }

        _ => "null".to_owned(),
    }
}

fn default_drawtext_font_opt(notes: &mut Vec<String>) -> &'static str {
    if cfg!(windows) {
        notes.push(
            "Using explicit Windows fontfile for drawtext to avoid missing fontconfig.".to_owned(),
        );
        "fontfile='C\\:/Windows/Fonts/segoeui.ttf':"
    } else {
        ""
    }
}
