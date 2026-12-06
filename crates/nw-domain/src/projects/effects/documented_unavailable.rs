//! Discovery metadata for the unsupported primary semantics in Annex B.
use super::DocumentedUnavailableEffect;

const fn unsupported(
    capability_id: &'static str,
    label: &'static str,
    boundary: &'static str,
    reason: &'static str,
) -> DocumentedUnavailableEffect {
    DocumentedUnavailableEffect {
        capability_id,
        label,
        category: "unsupported_semantics",
        boundary,
        reason,
        runnable: false,
    }
}

/// Records in source order from the reviewed Annex B donor coverage table.
pub const DOCUMENTED_UNAVAILABLE_EFFECTS: &[DocumentedUnavailableEffect] = &[
    unsupported(
        "nw.audio.cleanup.dereverb",
        "DeReverb",
        "Late-reverberation suppression using a delayed spectral reverberation model.",
        "No admitted route for the specifically identified semantic function in the pinned FFmpeg profile.",
    ),
    unsupported(
        "nw.video.matte.cryptomatte_select",
        "Cryptomatte",
        "Name/wildcard selection requires manifest decoding, raw float-bit object hashes and ranked coverage aggregation. A numeric RGB key or imported alpha matte does not supply that semantic feature.",
        "No admitted route for native Cryptomatte manifest/rank selection. Separate alternative nw.video.matte.apply uses alphamerge or maskedmerge with an ordinary supplied matte.",
    ),
    unsupported(
        "nw.video.restore.automatic_shake_deblur",
        "Camera-Shake Deblur",
        "Donor uses sharper neighboring patches and alignment, not a generic sharpening pass. Known-kernel deconvolution is a useful explicit alternative, not automatic shake recovery.",
        "No practical admitted automatic temporal patch-selection/registration route. Separate nw.video.restore.psf_deblur can use deconvolve with a supplied blur kernel; blurdetect can identify blur.",
    ),
    unsupported(
        "nw.video.deform.puppet_solver",
        "Puppet",
        "Automatic alpha-derived triangulation, pin constraints and as-rigid-as-possible solving are the donor's primary function; importing finished vertices is only a separate alternative.",
        "No admitted FFmpeg pin/ARAP deformation solver. Alternative nw.video.warp.mesh applies explicit deformed 2D vertices through FFmpeg.",
    ),
    unsupported(
        "nw.video.restore.rolling_shutter_auto",
        "Rolling Shutter Repair",
        "Rolling-shutter repair requires estimating time-varying row motion; global vidstab/deshake does not implement that feature.",
        "No admitted automatic row-dependent motion-estimation/correction route. Alternative nw.video.warp.row_transform accepts supplied row-transform coefficients.",
    ),
    unsupported(
        "nw.video.matte.object_auto",
        "Object Matte",
        "Object prompting, graph-cut/MobileSAM selection and resegmented optical-flow tracking are the primary unsupported semantics. dnn_processing alone does not prove a promptable multi-input workflow.",
        "No admitted FFmpeg click/box segmentation plus temporal object-propagation pipeline. Separate nw.video.matte.apply imports a final matte and applies it.",
    ),
    unsupported(
        "nw.video.matte.rotobrush_auto",
        "Roto Brush & Refine Edge",
        "Automatic stroke-driven graph-cut/model segmentation, optical-flow propagation and freeze cache are unsupported as an integrated feature. Manual roto is a distinct supported workflow.",
        "No admitted FFmpeg brush-prompted segmentation and temporal propagation pipeline. Alternatives are manually keyed vector matte plus native matte refinement, or an imported final matte.",
    ),
    unsupported(
        "nw.video.analysis.camera_solve",
        "3D Camera Tracker",
        "Automatic 3D camera tracking, solve diagnostics and scene reconstruction are unsupported; imported camera data is project data, not a computed solve.",
        "No admitted FFmpeg feature tracking plus bundle/camera/lens solve. Separate operations can display imported tracks with drawvg or apply supplied lens coefficients.",
    ),
    unsupported(
        "nw.video.simulation.ball_action",
        "CC Ball Action",
        "The donor turns a sampled grid into depth-sorted projected balls, including source-driven twist. A flat ball mosaic is useful but is not the complete spatial animation feature.",
        "No admitted full source-colored 3D ball/scatter/twist simulation. Alternative nw.video.stylize.ball_mosaic uses pixelize plus a periodic circular mask and simple local shading.",
    ),
    unsupported(
        "nw.video.simulation.surface_hair",
        "CC Hair",
        "Density-driven roots from source alpha, hairfall-map growth, droop and Kajiya-Kay strand shading require the donor's custom strand engine; ordinary strokes are not that automatic feature.",
        "No admitted practical FFmpeg source-driven strand generation/shading system. Separate vector-stroke drawing can render authored strands.",
    ),
    unsupported(
        "nw.video.simulation.liquid_blobs",
        "CC Mr. Mercury",
        "Birth/lifetime/velocity/gravity/resistance-driven liquid particle evolution is unsupported. A bounded manually animated blob graphic is a distinct partial alternative.",
        "No admitted interacting/simulated Mr. Mercury pipeline. Separate nw.video.generate.metaball_template may render a few user-keyed analytic blobs and simple refraction.",
    ),
    unsupported(
        "nw.video.simulation.particles_2d",
        "CC Particle Systems II",
        "Donor birth/lifetime, many physics modes, inheritance and particle-type behavior are a simulation system. Decorative confetti is not full particle-system support.",
        "No admitted full particle producer/physics/shape engine through FFmpeg. Separate nw.video.generate.confetti_template renders a bounded set of closed-form 2D trajectories.",
    ),
    unsupported(
        "nw.video.simulation.particles_3d",
        "CC Particle World",
        "Three-dimensional producers, forces, camera projection, depth sorting and shutter sampling are unsupported as a combined simulation feature.",
        "No admitted 3D particle-world simulation/camera/depth-sort processor. Separate flat particle/graphic templates may be rendered by FFmpeg.",
    ),
    unsupported(
        "nw.video.simulation.pixel_fragments",
        "CC Pixel Polly",
        "Seeded force/gravity/spin, per-piece depth and textured occlusion are the unsupported primary semantics. A 16-tile 2D transition is a distinct alternative.",
        "No admitted full 3D pixel-fragment simulation. Separate nw.video.transition.tile_explode uses a small explicit 2D tile set with keyed transforms.",
    ),
    unsupported(
        "nw.video.simulation.pixel_scatter",
        "CC Scatterize",
        "Forward scatter creates holes/overlaps and additive accumulation in source order; an inverse map is not equivalent to that primary behavior.",
        "No practical admitted forward source-pixel splatting/depth-twist path. Separate nw.video.stylize.scatter performs inverse random displacement or block shuffling.",
    ),
    unsupported(
        "nw.video.simulation.card_dance",
        "Card Dance",
        "Gradient-layer channels driving per-card 3D positions/rotations, scene camera and lighting are unsupported as one engine.",
        "No full image-driven 3D card-dance pipeline is admitted. Alternative nw.video.transition.tile_transform animates a small explicit tile grid with 2D projective transforms.",
    ),
    unsupported(
        "nw.video.simulation.foam",
        "Foam",
        "Repulsion, stickiness, popping, flow-map forces, reflected textures and stateful seeking are unsupported simulation semantics.",
        "No admitted interacting foam/bubble simulation. Separate nw.video.generate.bubbles provides noninteracting 2D decoration.",
    ),
    unsupported(
        "nw.video.simulation.particle_playground",
        "Particle Playground",
        "Persistent/ephemeral image-driven properties, interacting forces, wall collisions, source-time layer maps and particle explosion are unsupported.",
        "No admitted Cannon/Grid/Exploder/force/property-map particle engine. Separate finite vector templates cover simple decorative emissions.",
    ),
    unsupported(
        "nw.video.simulation.shatter",
        "Shatter",
        "Custom fracture maps, fixed regions, forces, extruded sides and scene material behavior are unsupported.",
        "No admitted fracture/extruded-piece/force/camera/occlusion simulation. Separate nw.video.transition.tile_explode supplies a small flat tile-break transition.",
    ),
    unsupported(
        "nw.video.simulation.wave_solver",
        "Wave World",
        "Wave World integrates a spatial PDE with damping, producers, boundaries and ground data. An animated texture is not that solver.",
        "No admitted stateful height/velocity wave-equation solver with ground and reflecting boundaries. Separate nw.video.generate.water_texture can use perlin or analytic ring waves.",
    ),
];
