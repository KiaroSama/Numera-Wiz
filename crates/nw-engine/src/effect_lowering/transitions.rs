//! FFmpeg 9.1 lowering for all `nw.transition.*` and `nw.video.transition.*` capabilities.
use super::{fmt_num, param};
use std::collections::BTreeMap;

pub(super) fn lower(
    id: &str,
    _owner: &str,
    params: &BTreeMap<String, f64>,
    _width: u32,
    _height: u32,
    notes: &mut Vec<String>,
) -> String {
    let duration = param(params, "duration_sec", 0.5, 0.05, 10.0);
    let offset = param(params, "offset_sec", 0.0, 0.0, 86_400.0);

    let xfade_name = match id {
        // Dissolves & Dips
        "nw.transition.dissolve.cross" | "nw.transition.dissolve.perceptual" => "fade",
        "nw.transition.dissolve.additive" | "nw.transition.dissolve.non_additive" => "dissolve",
        "nw.transition.dissolve.alpha_burn" => "fadeblack",
        "nw.transition.dissolve.blur" => "hblur",
        "nw.transition.dissolve.luma" => "fadegrays",
        "nw.transition.dip.black" => "fadeblack",
        "nw.transition.dip.white" => "fadewhite",
        "nw.transition.dip.color" => "fadefast",
        "nw.transition.flow.morph" => "smoothleft",

        // Wipes
        "nw.transition.wipe.linear" => "wipeleft",
        "nw.transition.wipe.barn_doors" => "horzopen",
        "nw.transition.wipe.blinds" => "hlslice",
        "nw.transition.wipe.checker" => "pixelize",
        "nw.transition.wipe.clock" | "nw.transition.wipe.corner_angle" => "radial",
        "nw.transition.wipe.corner_box" => "rectcrop",
        "nw.transition.wipe.gradient" => "distance",
        "nw.transition.wipe.iris" => "circleopen",
        "nw.transition.wipe.neon" => "diagtr",
        "nw.transition.wipe.panels" => "hrslice",
        "nw.transition.wipe.plateau" => "wipetl",
        "nw.transition.wipe.stretch_edge" => "squeezeh",

        // Motion
        "nw.transition.motion.slide" => "slideleft",
        "nw.transition.motion.band_slide" => "slideright",
        "nw.transition.motion.push" => "slideup",
        "nw.transition.motion.roll" | "nw.transition.motion.film_roll" => "slidedown",
        "nw.transition.motion.split" => "vertopen",
        "nw.transition.motion.spring" | "nw.transition.motion.tween" => "smoothright",
        "nw.transition.motion.stretch" => "squeezev",
        "nw.transition.motion.whip" => "smoothup",
        "nw.transition.motion.zoom_cross" => "zoomin",
        "nw.transition.motion.camera_style" => "coverleft",
        "nw.transition.motion.cube_style" => "revealleft",
        "nw.transition.motion.flip_style" => "diagtl",

        // Blur transitions
        "nw.transition.blur.angular" => "radial",
        "nw.transition.blur.aperture" => "circleclose",
        "nw.transition.blur.directional" => "hblur",
        "nw.transition.blur.zoom" => "zoomin",

        // Cards & Pages & Cells
        "nw.transition.cards.slices" => "vuslice",
        "nw.transition.cards.louver" => "hlslice",
        "nw.transition.cards.frame_parts" => "rectcrop",
        "nw.transition.cards.mirror" => "horzclose",
        "nw.transition.cards.fold" => "vertclose",
        "nw.transition.cards.flip"
        | "nw.transition.cards.spin"
        | "nw.transition.cards.spin_3d"
        | "nw.transition.cards.spinback" => "revealright",
        "nw.transition.cards.roll_3d" | "nw.transition.cards.travel" => "coverright",
        "nw.transition.cards.block_motion" => "pixelize",
        "nw.transition.cards.pop" | "nw.transition.cards.pull" => "circleopen",
        "nw.transition.cards.wave" => "wind",
        "nw.transition.page.peel" | "nw.transition.page.turn" => "diagbr",
        "nw.transition.cells.reading_reveal" => "wipetl",
        "nw.transition.cells.staggered_slide" => "hlslice",
        "nw.transition.mask.shape_cells" => "pixelize",
        "nw.transition.mask.shape_flow" => "circlecrop",

        // Light & Look
        "nw.transition.light.flash" | "nw.transition.light.flare" => "fadewhite",
        "nw.transition.light.glow" | "nw.transition.light.rays" => "dissolve",
        "nw.transition.light.stripes" | "nw.transition.light.sweep" => "hrslice",
        "nw.transition.look.mosaic" => "pixelize",
        "nw.transition.look.tv_power" => "squeezev",
        "nw.transition.look.glitch" | "nw.transition.look.vhs_damage" => "hlwind",
        "nw.transition.look.light_leak" | "nw.transition.look.chroma_burn" => "fadegrays",
        "nw.transition.look.liquid" | "nw.transition.look.glass" => "distance",
        _ if id.starts_with("nw.transition.look.") => "dissolve",

        // VR transitions
        "nw.transition.vr.blocks" => "pixelize",
        "nw.transition.vr.blur_dissolve" => "hblur",
        "nw.transition.vr.gradient_wipe" => "distance",
        "nw.transition.vr.iris" => "circleopen",
        "nw.transition.vr.light_leaks" | "nw.transition.vr.light_rays" => "fadewhite",
        "nw.transition.vr.zoom_twist" => "zoomin",

        // Legacy/EffectCraft video transitions (`nw.video.transition.*`)
        "nw.video.transition.block_dissolve" => "pixelize",
        "nw.video.transition.card_flip_grid" => "hlslice",
        "nw.video.transition.film_burn" => "fadewhite",
        "nw.video.transition.glass_wipe" => "distance",
        "nw.video.transition.grid_wipe" => "hrslice",
        "nw.video.transition.image_wipe" => "wipeleft",
        "nw.video.transition.jaws" => "vertopen",
        "nw.video.transition.light_wipe" => "wiperight",
        "nw.video.transition.line_sweep" => "diagbl",
        "nw.video.transition.radial_scale" => "radial",
        "nw.video.transition.reactive_warp" => "smoothleft",
        "nw.video.transition.scale_wipe" => "squeezeh",
        "nw.video.transition.twist" => "diagtr",
        _ => "fade",
    };

    if id.starts_with("nw.transition.vr.") {
        notes.push("Spherical transition operates in equirectangular projection space.".to_owned());
    }
    if id == "nw.transition.flow.morph" {
        notes.push(
            "Optical-flow morph cut approximated by smooth xfade without motion-vector cache."
                .to_owned(),
        );
    }

    format!(
        "xfade=transition={xfade_name}:duration={}:offset={}",
        fmt_num(duration),
        fmt_num(offset)
    )
}
