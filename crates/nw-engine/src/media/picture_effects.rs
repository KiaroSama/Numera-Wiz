//! FFmpeg lowering for bounded picture effects on normalized RGB8 frames.
mod arithmetic;
mod box_blur;
mod channel_matrix;
mod curves;
pub(super) mod generated_alpha;
mod minimax;
mod monochrome;

use super::{Listing, identities, listing_with_time};
use crate::{Engine, blocking};
use nw_domain::{
    DomainError, Result,
    media::MixedCapture,
    preview,
    projects::{
        self,
        effects::{
            ArithmeticOverflow, ClipEffect, IDENTITY_GAMMA_EXPONENT_TENTHS, InvertChannels,
            LevelsSettings, PictureEffect, SignalDomain,
        },
    },
    time::Rational,
};
use nw_platform::process;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const RGB_LUT_FILTER: &str = "lutrgb";
const RGB_COMPONENTS: &[&str] = &["r", "g", "b"];

fn filter_name(effect: &PictureEffect) -> &'static str {
    match effect {
        PictureEffect::Invert { .. }
        | PictureEffect::BrightnessContrast { .. }
        | PictureEffect::Gamma { .. }
        | PictureEffect::Levels { .. }
        | PictureEffect::Posterize { .. }
        | PictureEffect::Arithmetic { .. } => RGB_LUT_FILTER,
        PictureEffect::Curves { .. } => curves::FILTER,
        PictureEffect::Minimax { settings, .. } => minimax::stages(settings.operation).0,
        PictureEffect::BoxBlur { .. } => "boxblur",
        PictureEffect::FlipHorizontal { .. } => "hflip",
        PictureEffect::FlipVertical { .. } => "vflip",
        PictureEffect::CropMask { .. } => "drawbox",
        PictureEffect::Transform { .. }
        | PictureEffect::DipToBlack { .. }
        | PictureEffect::Monochrome { .. }
        | PictureEffect::LumaRange { .. }
        | PictureEffect::TwoColorTint { .. }
        | PictureEffect::ChannelMix { .. } => "geq",
    }
}

fn required_filters<'a>(effects: impl Iterator<Item = &'a ClipEffect>) -> BTreeSet<&'static str> {
    let mut required = BTreeSet::new();
    for item in effects.filter(|item| !item.effect.bypassed()) {
        if let PictureEffect::Minimax { settings, .. } = &item.effect {
            if settings.radius_pixels != 0 {
                let (first, second) = minimax::stages(settings.operation);
                required.insert(first);
                required.extend(second);
            }
        } else {
            required.insert(filter_name(&item.effect));
        }
    }
    required
}

pub(super) fn required_capture_filters(capture: &MixedCapture) -> BTreeSet<&'static str> {
    let clips = || capture.tracks.iter().flat_map(|track| &track.clips);
    let mut required = required_filters(clips().flat_map(|clip| &clip.picture_effects));
    if generated_alpha::uses_curved_alpha(capture) {
        required.extend(generated_alpha::REQUIRED);
    }
    if clips().any(|clip| clip.straight_alpha.is_some()) {
        required.insert(RGB_LUT_FILTER);
    }
    required
}

// The input raster is opaque BGRA/RGBA. Pair this LUT with the versioned
// encoded RGB8 sequence policy; each component is rounded independently.
pub(super) fn straight_source_over(filters: &mut String, rgb: [u8; 3], alpha: u8) {
    use std::fmt::Write as _;
    let remaining = 255 - alpha;
    filters.push_str(",lutrgb=r=");
    for (index, (channel, value)) in RGB_COMPONENTS.iter().zip(rgb).enumerate() {
        if index != 0 {
            let _ = write!(filters, ":{channel}=");
        }
        let _ = write!(
            filters,
            "'floor(({value}*{alpha}+val*{remaining}+127)/255)'"
        );
    }
}

fn rgb_lut(effect: &PictureEffect) -> Option<(&'static [&'static str], String)> {
    match effect {
        PictureEffect::Invert {
            channels,
            mix_basis_points: mix,
            ..
        } if *mix != 0 => {
            let keep = 10_000 - mix;
            let components: &[&str] = match channels {
                InvertChannels::Rgb => RGB_COMPONENTS,
                InvertChannels::Red => &["r"],
                InvertChannels::Green => &["g"],
                InvertChannels::Blue => &["b"],
            };
            Some((
                components,
                format!("floor((val*{keep}+negval*{mix}+5000)/10000)"),
            ))
        }
        PictureEffect::BrightnessContrast {
            signal_domain: SignalDomain::Rgb8,
            brightness_steps,
            contrast_basis_points: contrast,
            ..
        } if *brightness_steps != 0 || *contrast != 10_000 => {
            // Use twice the channel value to keep the 127.5 midpoint and the half-up
            // rounding term exact in the integral LUT expression.
            let offset = 2_550_000 + i32::from(*brightness_steps) * 20_000 + 10_000;
            let expression =
                format!("clip(floor(((2*val-255)*{contrast}+({offset}))/20000),0,255)");
            Some((RGB_COMPONENTS, expression))
        }
        PictureEffect::Posterize {
            signal_domain: SignalDomain::Rgb8,
            levels,
            ..
        } => {
            let intervals = u16::from(*levels) - 1;
            // Round to the nearest interval index, then back to the nearest RGB8 code.
            let index = format!("floor((2*val*{intervals}+255)/510)");
            let expression = format!("floor((510*{index}+{intervals})/{})", 2 * intervals);
            Some((RGB_COMPONENTS, expression))
        }
        PictureEffect::Gamma {
            signal_domain: SignalDomain::Rgb8,
            exponent_tenths,
            ..
        } if *exponent_tenths != IDENTITY_GAMMA_EXPONENT_TENTHS => Some((
            RGB_COMPONENTS,
            format!("floor(255*pow(val/255,{exponent_tenths}/10)+0.5)"),
        )),
        PictureEffect::Levels {
            signal_domain: SignalDomain::Rgb8,
            settings,
            ..
        } if *settings != LevelsSettings::default() => {
            let input_span = i16::from(settings.input_white) - i16::from(settings.input_black);
            let output_span = i16::from(settings.output_white) - i16::from(settings.output_black);
            // The donor's minimum span of 0.001 in normalized units is 0.255 codes.
            let expression = format!(
                "floor({}+({output_span})*pow(clip((val-{})/max({input_span},0.255),0,1),100/{})+0.5)",
                settings.output_black, settings.input_black, settings.gamma_hundredths
            );
            Some((RGB_COMPONENTS, expression))
        }
        _ => None,
    }
}

fn first_frame(delta: Rational, step: Rational) -> Result<u64> {
    if delta < Rational::ZERO || step <= Rational::ZERO {
        return Err(projects::invalid("Invalid picture effect source clock"));
    }
    let dividend = i128::from(delta.numerator()) * i128::from(step.denominator());
    let divisor = i128::from(delta.denominator()) * i128::from(step.numerator());
    let index = dividend / divisor + i128::from(dividend % divisor != 0);
    u64::try_from(index)
        .map_err(|_| projects::limit("Picture effect frame boundary exceeds its budget"))
}

struct FilterEnable(Option<String>);

fn filter_enable(
    effect: &PictureEffect,
    start: Rational,
    source_step: Rational,
    frames: u64,
) -> Result<Option<FilterEnable>> {
    if effect.bypassed() {
        return Ok(None);
    }
    let mut schedule = BTreeMap::from([(0, effect.enabled_at(start)), (frames, false)]);
    if frames > 1 {
        // Project times are exact rationals. Quantization is only at the output-frame grid.
        let last_index = i64::try_from(frames - 1)
            .map_err(|_| projects::limit("Picture effect frame count exceeds its budget"))?;
        let last = start.checked_add(source_step.checked_mul(Rational::new(last_index, 1)?)?)?;
        for key in effect
            .enable_keys()
            .iter()
            .filter(|key| start < key.source_time && key.source_time <= last)
        {
            let frame = first_frame(key.source_time.checked_sub(start)?, source_step)?;
            schedule.insert(frame, key.enabled);
        }
    }
    let mut frames_enabled = Vec::new();
    let mut points = schedule.into_iter().peekable();
    while let Some((from, enabled)) = points.next() {
        if enabled && let Some(&(next, _)) = points.peek() {
            frames_enabled.push((from, next - 1));
        }
    }
    if frames_enabled.is_empty() {
        return Ok(None);
    }
    let expression = (frames_enabled.as_slice() != [(0, frames - 1)]).then(|| {
        frames_enabled
            .iter()
            .map(|(first, last)| format!("between(n,{first},{last})"))
            .collect::<Vec<_>>()
            .join("+")
    });
    Ok(Some(FilterEnable(expression)))
}

pub(super) fn filters(
    stack: &[ClipEffect],
    start: Rational,
    source_step: Rational,
    frames: u64,
    raster: (u32, u32),
) -> Result<String> {
    projects::effects::validate_stack(stack)?;
    if stack.iter().any(|item| item.effect.has_alpha_curve()) {
        return Err(DomainError::new(
            "UNSUPPORTED_COMPOSITION",
            "Alpha curves require a generated foreground before composition",
        ));
    }
    if frames == 0 || source_step <= Rational::ZERO {
        return Err(projects::invalid(
            "Picture effect lowering needs a nonempty forward frame schedule",
        ));
    }
    let mut chain = String::new();
    for item in stack {
        if let PictureEffect::DipToBlack { arm } = &item.effect {
            super::dip_to_black::append(&mut chain, arm, start, source_step, frames)?;
            continue;
        }
        if item.effect.bypassed() {
            continue;
        }
        let name = filter_name(&item.effect);
        let options = match &item.effect {
            PictureEffect::Arithmetic {
                signal_domain: SignalDomain::Rgb8,
                operation,
                operands_rgb,
                overflow: ArithmeticOverflow::Clip,
                ..
            } => Some(arithmetic::options(operation, *operands_rgb)),
            PictureEffect::Curves { settings, .. } => curves::options(settings),
            _ => rgb_lut(&item.effect).map(|(components, expression)| {
                components
                    .iter()
                    .map(|component| format!("{component}='{expression}'"))
                    .collect::<Vec<_>>()
                    .join(":")
            }),
        };
        if matches!(name, RGB_LUT_FILTER | curves::FILTER) && options.is_none() {
            continue;
        }
        let Some(FilterEnable(enable)) = filter_enable(&item.effect, start, source_step, frames)?
        else {
            continue;
        };
        if let PictureEffect::Transform { placement, .. } = &item.effect {
            super::affine_picture::append(&mut chain, *placement, enable.as_deref());
            continue;
        }
        if let PictureEffect::CropMask { margins, .. } = &item.effect {
            super::crop_matte::append(&mut chain, *margins, raster, enable.as_deref());
            continue;
        }
        if let PictureEffect::Monochrome {
            method: projects::effects::MonochromeMethod::LuminanceMatrix,
            signal_domain: projects::effects::MonochromeSignal::Srgb8,
            ..
        } = &item.effect
        {
            monochrome::append(&mut chain, enable.as_deref());
            continue;
        }
        if let PictureEffect::LumaRange { settings, .. } = &item.effect {
            monochrome::append_range(&mut chain, *settings, enable.as_deref());
            continue;
        }
        if let PictureEffect::TwoColorTint { settings, .. } = &item.effect {
            monochrome::append_tint(&mut chain, *settings, enable.as_deref());
            continue;
        }
        if let PictureEffect::ChannelMix {
            signal_domain: SignalDomain::Rgb8,
            settings,
            ..
        } = &item.effect
        {
            channel_matrix::append(&mut chain, *settings, enable.as_deref());
            continue;
        }
        if let PictureEffect::BoxBlur {
            signal_domain: SignalDomain::Rgb8,
            strength,
            ..
        } = &item.effect
        {
            strength.validate_raster(raster)?;
            box_blur::append(&mut chain, *strength, enable.as_deref());
            continue;
        }
        if let PictureEffect::Minimax {
            signal_domain: SignalDomain::Rgb8,
            settings,
            ..
        } = &item.effect
        {
            minimax::append(&mut chain, *settings, enable.as_deref());
            continue;
        }
        chain.push(',');
        chain.push_str(name);
        if let Some(options) = &options {
            chain.push('=');
            chain.push_str(options);
        }
        if let Some(enable) = enable {
            chain.push_str(if options.is_some() {
                ":enable='"
            } else {
                "=enable='"
            });
            chain.push_str(&enable);
            chain.push('\'');
        }
    }
    Ok(chain)
}

impl Engine {
    pub(super) async fn require_picture_effect_filters(
        &self,
        required: BTreeSet<&str>,
        cancel: CancellationToken,
    ) -> Result<()> {
        self.require_composition_filters(required, false, cancel, None)
            .await
    }

    pub(super) async fn require_composition_filters(
        &self,
        required_picture: BTreeSet<&str>,
        require_volume: bool,
        cancel: CancellationToken,
        remaining: Option<&(dyn Fn() -> Result<Duration> + Sync)>,
    ) -> Result<()> {
        if required_picture.is_empty() && !require_volume {
            return Ok(());
        }
        let available =
            listing_with_time(self, "-filters", Listing::Filters, cancel, remaining).await?;
        if require_volume && !available.contains("volume") {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "Selected FFmpeg lacks the audio filter volume",
            ));
        }
        if let Some(missing) = required_picture
            .into_iter()
            .find(|name| !available.contains(*name))
        {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                format!("Selected FFmpeg lacks the picture filter {missing}"),
            ));
        }
        Ok(())
    }

    /// Apply the same source-clock picture filters to a decoded timeline still.
    pub async fn effect_monitor_rgba(
        &self,
        pixels: Vec<u8>,
        stack: &[ClipEffect],
        source_time: Rational,
        scratch: PathBuf,
        cancel: CancellationToken,
    ) -> Result<(Vec<u8>, Option<String>)> {
        let filters = filters(
            stack,
            source_time,
            Rational::new(1, 1)?,
            1,
            (preview::WIDTH as u32, preview::HEIGHT as u32),
        )?;
        if filters.is_empty() {
            return Ok((pixels, None));
        }
        self.filter_monitor_rgba(
            pixels,
            &filters,
            required_filters(stack.iter()),
            scratch,
            cancel,
        )
        .await
    }

    /// Composite a generated straight solid over an opaque monitor raster.
    pub async fn source_over_monitor_rgba(
        &self,
        background_rgb: [u8; 3],
        foreground_rgb: [u8; 3],
        alpha: u8,
        scratch: PathBuf,
        cancel: CancellationToken,
    ) -> Result<(Vec<u8>, Option<String>)> {
        let mut filters = String::new();
        straight_source_over(&mut filters, foreground_rgb, alpha);
        let [r, g, b] = background_rgb;
        let pixels = [r, g, b, 255].repeat(preview::WIDTH * preview::HEIGHT);
        self.filter_monitor_rgba(
            pixels,
            &filters,
            BTreeSet::from([RGB_LUT_FILTER]),
            scratch,
            cancel,
        )
        .await
    }

    async fn filter_monitor_rgba(
        &self,
        pixels: Vec<u8>,
        filters: &str,
        required: BTreeSet<&str>,
        scratch: PathBuf,
        cancel: CancellationToken,
    ) -> Result<(Vec<u8>, Option<String>)> {
        if pixels.len() != preview::RGBA_BYTES {
            return Err(DomainError::new(
                "FRAME_UNAVAILABLE",
                "Incomplete input picture",
            ));
        }
        self.require_picture_effect_filters(required, cancel.clone())
            .await?;
        let raster = format!("{}x{}", preview::WIDTH, preview::HEIGHT);
        let filter = format!("format=rgba{filters}");
        let args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "67108864",
            "-protocol_whitelist",
            "fd",
            "-f",
            "rawvideo",
            "-video_size",
            &raster,
            "-pixel_format",
            "rgba",
            "-framerate",
            "1",
            "-i",
            "fd:",
            "-map",
            "0:v:0",
            "-vf",
            &filter,
            "-frames:v",
            "1",
            "-filter_threads",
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
        let input = blocking(move || {
            let root = nw_platform::security::private_directory(&scratch)?;
            let mut file = tempfile::tempfile_in(root).map_err(crate::io_error)?;
            file.write_all(&pixels).map_err(crate::io_error)?;
            file.rewind().map_err(crate::io_error)?;
            Ok(file)
        })
        .await?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        if let Err(error) = identities(self, cancel.clone()).await {
            return ticket.finish(Err(error));
        }
        let result = process::run_readonly(
            Path::new(&self.ffmpeg.path),
            &args,
            Duration::from_secs(7),
            preview::RGBA_BYTES,
            input,
            cancel.clone(),
        )
        .await;
        let output = ticket.finish(result)?;
        identities(self, cancel).await?;
        if output.stdout.len() != preview::RGBA_BYTES {
            return Err(DomainError::new(
                "FRAME_UNAVAILABLE",
                "Incomplete processed picture",
            ));
        }
        Ok((output.stdout, Some(internal_graph_hash(&args)?)))
    }
}

fn internal_graph_hash(args: &[String]) -> Result<String> {
    let graph = serde_json::to_vec(args).map_err(|error| projects::invalid(error.to_string()))?;
    Ok(projects::hash(&graph))
}
