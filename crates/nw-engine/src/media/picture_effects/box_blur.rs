use nw_domain::projects::effects::BoxBlurStrength;
use std::fmt::Write as _;

pub(super) fn append(chain: &mut String, strength: BoxBlurStrength, enable: Option<&str>) {
    let radius = strength.radius();
    // Planar RGB uses the luma/chroma filter controls for its three equally
    // sampled color planes. A separate alpha pass would change coverage.
    write!(
        chain,
        ",format=gbrap,boxblur=lr={radius}:lp=1:cr={radius}:cp=1:ar=0:ap=0"
    )
    .expect("String formatting is infallible");
    if let Some(enable) = enable {
        write!(chain, ":enable='{enable}'").expect("String formatting is infallible");
    }
    chain.push_str(",format=bgra");
}
