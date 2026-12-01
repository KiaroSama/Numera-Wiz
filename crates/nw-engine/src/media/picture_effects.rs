//! FFmpeg lowering for bounded picture effects on normalized RGB8 frames.
use super::{Listing, identities, listing};
use crate::{Engine, blocking};
use nw_domain::{
    DomainError, Result,
    media::MixedCapture,
    preview,
    projects::{
        self,
        effects::{ClipEffect, InvertChannels, PictureEffect, SignalDomain},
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
        PictureEffect::Invert { .. } | PictureEffect::BrightnessContrast { .. } => RGB_LUT_FILTER,
        PictureEffect::FlipHorizontal { .. } => "hflip",
        PictureEffect::FlipVertical { .. } => "vflip",
        PictureEffect::CropMask { .. } => "drawbox",
        PictureEffect::Transform { .. } | PictureEffect::DipToBlack { .. } => "geq",
    }
}

fn required_filters<'a>(effects: impl Iterator<Item = &'a ClipEffect>) -> BTreeSet<&'static str> {
    effects.map(|item| filter_name(&item.effect)).collect()
}

pub(super) fn required_capture_filters(capture: &MixedCapture) -> BTreeSet<&'static str> {
    required_filters(
        capture
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .flat_map(|clip| &clip.picture_effects),
    )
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

pub(super) fn filters(
    stack: &[ClipEffect],
    start: Rational,
    source_step: Rational,
    frames: u64,
    raster: (u32, u32),
) -> Result<String> {
    projects::effects::validate_stack(stack)?;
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
        let options = rgb_lut(&item.effect);
        if name == RGB_LUT_FILTER && options.is_none() {
            continue;
        }
        let mut schedule = BTreeMap::from([(0, item.effect.enabled_at(start)), (frames, false)]);
        if frames > 1 {
            // Project times are exact rationals. Quantization is only at the output-frame grid.
            let last_index = i64::try_from(frames - 1)
                .map_err(|_| projects::limit("Picture effect frame count exceeds its budget"))?;
            let last =
                start.checked_add(source_step.checked_mul(Rational::new(last_index, 1)?)?)?;
            for key in item
                .effect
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
            continue;
        }
        let enable = (frames_enabled.as_slice() != [(0, frames - 1)]).then(|| {
            frames_enabled
                .iter()
                .map(|(first, last)| format!("between(n,{first},{last})"))
                .collect::<Vec<_>>()
                .join("+")
        });
        if let PictureEffect::Transform { placement, .. } = &item.effect {
            super::affine_picture::append(&mut chain, *placement, enable.as_deref());
            continue;
        }
        if let PictureEffect::CropMask { margins, .. } = &item.effect {
            super::crop_matte::append(&mut chain, *margins, raster, enable.as_deref());
            continue;
        }
        chain.push(',');
        chain.push_str(name);
        if let Some((components, expression)) = &options {
            chain.push('=');
            chain.push_str(
                &components
                    .iter()
                    .map(|component| format!("{component}='{expression}'"))
                    .collect::<Vec<_>>()
                    .join(":"),
            );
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
        if required.is_empty() {
            return Ok(());
        }
        let available = listing(self, "-filters", Listing::Filters, cancel).await?;
        if let Some(missing) = required.into_iter().find(|name| !available.contains(*name)) {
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
        if pixels.len() != preview::RGBA_BYTES {
            return Err(DomainError::new(
                "FRAME_UNAVAILABLE",
                "Incomplete input picture",
            ));
        }
        self.require_picture_effect_filters(required_filters(stack.iter()), cancel.clone())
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
        let graph = serde_json::to_vec(args.as_slice())
            .map_err(|error| projects::invalid(error.to_string()))?;
        Ok((output.stdout, Some(projects::hash(&graph))))
    }
}
