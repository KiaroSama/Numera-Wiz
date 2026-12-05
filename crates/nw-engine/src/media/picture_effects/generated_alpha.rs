//! Generate and composite a bounded Curves foreground before opacity is discarded.
use super::{Engine, FilterEnable, curves, filter_enable, identities, internal_graph_hash};
use nw_domain::{
    DomainError, Result,
    media::{CapturedOccurrence, MixedCapture},
    preview,
    projects::{self, effects::PictureEffect},
    time::Rational,
};
use nw_platform::process;
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(in crate::media) const REQUIRED: [&str; 9] = [
    "color",
    "curves",
    "format",
    "overlay",
    "setparams",
    "setpts",
    "settb",
    "shuffleplanes",
    "trim",
];

pub(in crate::media) fn uses_curved_alpha(capture: &MixedCapture) -> bool {
    capture
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .any(CapturedOccurrence::has_alpha_curve)
}

pub(in crate::media) fn picture_chains(
    clip: &CapturedOccurrence,
    source_at: Rational,
    background: [u8; 3],
    frame_rate: Rational,
    frames: u64,
    raster: (u32, u32),
    ordinal: usize,
) -> Result<[String; 3]> {
    let [item] = clip.picture_effects.as_slice() else {
        return Err(projects::invalid("Invalid generated alpha effect stack"));
    };
    item.effect.validate()?;
    let PictureEffect::Curves { settings, .. } = &item.effect else {
        return Err(projects::invalid("Missing generated alpha curve"));
    };
    let alpha_curve = settings
        .alpha
        .as_ref()
        .ok_or_else(|| projects::invalid("Missing generated alpha points"))?;
    let [r, g, b] = clip
        .solid_rgb()
        .ok_or_else(|| projects::invalid("Missing straight generated foreground"))?;
    let coverage = clip.straight_alpha.unwrap_or(u8::MAX);
    let [back_r, back_g, back_b] = background;
    let (width, height) = raster;
    let fps = format!("{}/{}", frame_rate.numerator(), frame_rate.denominator());
    let clock = Rational::new(frame_rate.denominator(), frame_rate.numerator())?;
    let source_step = clip.rate.checked_mul(clock)?;
    if frames == 0 || source_step <= Rational::ZERO {
        return Err(projects::invalid("Invalid generated alpha frame schedule"));
    }
    let start = clip.editor_source_time(source_at)?;
    let timing = format!(
        "trim=end_frame={frames},settb={}/{},setpts=N",
        clock.numerator(),
        clock.denominator()
    );
    let mut foreground_effects = String::new();
    if let Some(FilterEnable(enable)) = filter_enable(&item.effect, start, source_step, frames)? {
        let gate = enable.map_or_else(String::new, |enable| format!(":enable='{enable}'"));
        if let Some(rgb) = curves::options(settings) {
            foreground_effects.push_str(&format!(",curves={rgb}{gate}"));
        }
        let mut coverage_options = String::from("interp=pchip");
        // GBR+A permits exchanging the full-resolution green and alpha planes.
        curves::append_points(&mut coverage_options, "green", alpha_curve);
        foreground_effects.push_str(&format!(
            ",shuffleplanes=3:1:2:0,curves={coverage_options}{gate},shuffleplanes=3:1:2:0"
        ));
    }
    Ok([
        format!(
            "color=c=0x{back_r:02x}{back_g:02x}{back_b:02x}:s={width}x{height}:r={fps},format=rgb24,{timing}[alpha_base{ordinal}]"
        ),
        format!(
            "color=c=0x{r:02x}{g:02x}{b:02x}{coverage:02x}:s={width}x{height}:r={fps},format=gbrap,{timing}{foreground_effects},format=rgba,setparams=alpha_mode=straight[alpha_top{ordinal}]"
        ),
        format!(
            "[alpha_base{ordinal}][alpha_top{ordinal}]overlay=format=rgb:alpha=straight:shortest=1:repeatlast=0,format=bgra[v{ordinal}]"
        ),
    ])
}

impl Engine {
    /// Use the exact generated alpha composition graph for a paused RGBA monitor frame.
    pub async fn generated_alpha_monitor_rgba(
        &self,
        foreground: &CapturedOccurrence,
        background: [u8; 3],
        frame_rate: Rational,
        cancel: CancellationToken,
    ) -> Result<(Vec<u8>, Option<String>)> {
        self.require_picture_effect_filters(REQUIRED.into_iter().collect(), cancel.clone())
            .await?;
        let graph = picture_chains(
            foreground,
            foreground.source_range.start,
            background,
            frame_rate,
            1,
            (preview::WIDTH as u32, preview::HEIGHT as u32),
            0,
        )?
        .join(";\n");
        let args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "67108864",
            "-protocol_whitelist",
            "pipe",
            "-filter_complex_threads",
            "1",
            "-filter_complex",
            &graph,
            "-map",
            "[v0]",
            "-frames:v",
            "1",
            "-threads",
            "1",
            "-c:v",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(str::to_owned);
        let ticket = self.process_budget.acquire(&cancel).await?;
        if let Err(error) = identities(self, cancel.clone()).await {
            return ticket.finish(Err(error));
        }
        let output = ticket.finish(
            process::run(
                Path::new(&self.ffmpeg.path),
                &args,
                Duration::from_secs(7),
                preview::RGBA_BYTES,
                cancel.clone(),
            )
            .await,
        )?;
        identities(self, cancel).await?;
        if output.stdout.len() != preview::RGBA_BYTES {
            return Err(DomainError::new(
                "FRAME_UNAVAILABLE",
                "Incomplete generated alpha picture",
            ));
        }
        Ok((output.stdout, Some(internal_graph_hash(&args)?)))
    }
}
