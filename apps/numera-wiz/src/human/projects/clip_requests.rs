//! Lower the typed clip commands to the existing owner request.
use super::{Clips, ReadContext, rational, read_request};
use crate::human::document;
use anyhow::Result;
use nw_domain::{
    commands::{self, Request, Response},
    projects as model,
};
use serde_json::json;
use std::path::Path;

impl Clips {
    pub(in crate::human) fn prepare(self) -> Result<Request> {
        match self {
            Self::Gain { context, clips, mode, centidb } => {
                use model::clip_gain::{COMMAND, Input, Mode};
                let mode = match mode.as_str() {
                    "set" => Mode::Set,
                    "adjust" => Mode::Adjust,
                    _ => return Err(model::invalid("Choose set or adjust for clip gain").into()),
                };
                let input = Input {
                    clip_ids: clips.into_iter().map(model::EntityId::parse)
                        .collect::<nw_domain::Result<_>>()?,
                    mode,
                    value_centidb: centidb,
                };
                input.validate()?;
                context.request(COMMAND, serde_json::to_value(input)?)
            }
            Self::Rename { context, clip, name } => {
                model::label(&name)?;
                let input = model::clip_rename::Input { clip_id: model::EntityId::parse(clip)?, name };
                context.request(model::clip_rename::COMMAND, serde_json::to_value(input)?)
            }
            Self::Copy { project, sequence, revision, clips } => {
                let input = model::clipboard::CopyInput {
                    sequence_id: model::EntityId::parse(sequence)?, revision: model::Revision::parse(&revision)?,
                    clip_ids: clips.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?, link_policy: model::LinkPolicy::Expand,
                };
                input.validate()?;
                read_request(ReadContext { project, revision:None, replace_snapshot:None }, model::clipboard::COPY, serde_json::to_value(input)?)
            }
            Self::Duplicate { context, sequence, clips, at } => {
                let input = model::clipboard::DuplicateInput {
                    sequence_id: model::EntityId::parse(sequence)?, sequence_start:rational(&at)?,
                    clip_ids: clips.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?, link_policy: model::LinkPolicy::Expand,
                    collision:"reject".into(), clipboard_digest:None,
                };
                input.validate()?;
                context.request(model::clipboard::DUPLICATE,serde_json::to_value(input)?)
            }
            Self::Paste { context, clipboard, at } => {
                let capture = open_clipboard(&clipboard)?;
                let input = capture.paste(&context.project, rational(&at)?)?;
                context.request(model::clipboard::DUPLICATE, serde_json::to_value(input)?)
            }
            Self::PastePictureEffects { context, clipboard, clip, effects } => {
                let input = model::clipboard::ApplyPictureAttributes {
                    source: open_clipboard(&clipboard)?,
                    target_clip_id: model::EntityId::parse(clip)?,
                    effect_ids: effects.into_iter().map(model::EntityId::parse)
                        .collect::<nw_domain::Result<_>>()?,
                };
                input.validate()?;
                anyhow::ensure!(
                    input.source.project_id.as_str() == context.project
                        && input.source.source_revision == model::Revision::parse(&context.expected_revision)?,
                    "Picture effect clipboard must match the project and expected revision"
                );
                context.request(model::clipboard::APPLY_PICTURE_ATTRIBUTES, serde_json::to_value(input)?)
            }
            Self::AddCrop { context, clip, left_basis_points, top_basis_points,
                right_basis_points, bottom_basis_points, bypass, enable_keys } => {
                let effect = model::effects::PictureEffect::CropMask {
                    margins: model::effects::CropMargins {
                        left_basis_points, top_basis_points, right_basis_points, bottom_basis_points,
                    },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = model::effects::AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddMonochrome { context, clip, bypass, enable_keys } => {
                use model::effects::{AddInput, MonochromeMethod, MonochromeSignal, PictureEffect};
                let effect = PictureEffect::Monochrome {
                    method: MonochromeMethod::LuminanceMatrix,
                    signal_domain: MonochromeSignal::Srgb8,
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddLumaRange {
                context, clip, low_luma, high_luma, softness_basis_points, invert, bypass, enable_keys,
            } => {
                use model::effects::{AddInput, LumaRangeSettings, MonochromeSignal, PictureEffect};
                let effect = PictureEffect::LumaRange {
                    signal_domain: MonochromeSignal::Srgb8,
                    settings: LumaRangeSettings { low_luma, high_luma, softness_basis_points, invert },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddPosterize { context, clip, levels, bypass, enable_keys } => {
                use model::effects::{AddInput, PictureEffect, SignalDomain};
                let effect = PictureEffect::Posterize {
                    signal_domain: SignalDomain::Rgb8,
                    levels,
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddGamma { context, clip, exponent_tenths, bypass, enable_keys } => {
                use model::effects::{AddInput, PictureEffect, SignalDomain};
                let effect = PictureEffect::Gamma {
                    signal_domain: SignalDomain::Rgb8,
                    exponent_tenths,
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddLevels { context, clip, input_black, input_white, output_black,
                output_white, gamma_hundredths, bypass, enable_keys } => {
                use model::effects::{AddInput, LevelsSettings, PictureEffect, SignalDomain};
                let effect = PictureEffect::Levels {
                    signal_domain: SignalDomain::Rgb8,
                    settings: LevelsSettings {
                        input_black, input_white, output_black, output_white, gamma_hundredths,
                    },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddTint { context, clip, black_rgb, white_rgb, amount_basis_points,
                bypass, enable_keys } => {
                use model::effects::{AddInput, PictureEffect, SrgbTintSettings};
                let effect = PictureEffect::TwoColorTint {
                    settings: SrgbTintSettings { black_rgb, white_rgb, amount_basis_points },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddTransform { context, clip, rotation, horizontal_basis_points,
                vertical_basis_points, bypass, enable_keys } => {
                use model::effects::{AddInput, AffinePlacement, PictureEffect, QuarterTurn};
                let rotation = match rotation.as_str() {
                    "none" => QuarterTurn::None,
                    "clockwise-90" => QuarterTurn::Clockwise90,
                    "counterclockwise-90" => QuarterTurn::Counterclockwise90,
                    "half-turn" => QuarterTurn::HalfTurn,
                    _ => return Err(model::invalid("Choose a supported right-angle rotation").into()),
                };
                let effect = PictureEffect::Transform {
                    placement: AffinePlacement { rotation, horizontal_basis_points, vertical_basis_points },
                    bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddBoxBlur { context, clip, strength, bypass, enable_keys } => {
                use model::effects::{AddInput, BoxBlurStrength, PictureEffect, SignalDomain};
                let strength = match strength.as_str() {
                    "light" => BoxBlurStrength::Light,
                    "medium" => BoxBlurStrength::Medium,
                    "heavy" => BoxBlurStrength::Heavy,
                    _ => return Err(model::invalid("Choose a supported box blur strength").into()),
                };
                let effect = PictureEffect::BoxBlur {
                    signal_domain: SignalDomain::Rgb8, strength, bypass,
                    enable_keys: enable_keys.iter().map(|key| serde_json::from_str(key))
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                };
                effect.validate()?;
                let input = AddInput { clip_id: model::EntityId::parse(clip)?, effect };
                context.request("effects.add", serde_json::to_value(input)?)
            }
            Self::AddChannelMix(input) => input.prepare(),
            Self::AddChannelArithmetic(input) => input.prepare(),
            Self::UpdateChannelArithmetic(input) => input.prepare(),
            Self::AddCurves(input) => input.prepare(),
            Self::UpdateCurves(input) => input.prepare(),
            Self::Place { context, sequence, track, asset, stream_index, asset_relative, rgba, source_duration, source_start, source_end, sequence_start } => {
                let source = match (asset, stream_index, rgba, source_duration) {
                    (Some(asset_id), Some(stream_index), None, None) => model::PlaceSource::Registered { asset_id, stream_index },
                    (None, None, Some(rgba), Some(duration)) => {
                        let channels = rgba.split(',').map(str::parse::<f64>).collect::<std::result::Result<Vec<_>, _>>()?;
                        let rgba: [f64; 4] = channels.try_into().map_err(|_| model::invalid("RGBA requires exactly four channels"))?;
                        if rgba.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v)) { return Err(model::invalid("RGBA channels must be finite and normalized").into()); }
                        model::PlaceSource::SolidColor { rgba, duration: rational(&duration)? }
                    }
                    _ => return Err(model::invalid("Choose an asset/stream or finite solid-color source").into()),
                };
                let mut params = json!({"sequence_id":sequence,"track_id":track,"source":source,"source_range":{"start":rational(&source_start)?,"end":rational(&source_end)?},"sequence_start":rational(&sequence_start)?,"collision":"reject"});
                if asset_relative {
                    params["source_clock"] = json!(model::PlaceSourceClock::AssetRelative);
                }
                context.request("clips.place", params)
            }
            Self::Link { context, clips } => context.request("clips.link", json!({"clip_ids":clips,"link_policy":"expand"})),
            Self::Unlink { context, clips } => context.request("clips.unlink", json!({"clip_ids":clips,"link_policy":"expand"})),
            Self::PlacePatched { context, sequence, asset, sequence_start, patches, collision, sync_tracks, shift_markers } => {
                if !(1..=8).contains(&patches.len()) || sync_tracks.len() > 16 || shift_markers.len() > 16 {
                    return Err(model::limit("Choose 1–8 source patches and at most 16 sync tracks or markers").into());
                }
                let patches = patches.iter().map(|row| serde_json::from_str::<model::SourcePatch>(row)).collect::<std::result::Result<Vec<_>,_>>()?;
                let input = model::PlacePatchedInput {
                    sequence_id:model::EntityId::parse(sequence)?, asset_id:asset, sequence_start:rational(&sequence_start)?, patches,
                    collision:serde_json::from_value(json!(collision))?,
                    sync_track_ids:sync_tracks.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?,
                    shift_marker_ids:shift_markers.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?,
                };
                input.validate()?;
                context.request("clips.place_patched", serde_json::to_value(input)?)
            }
            Self::Move { context, clips, delta, target_track_id } => {
                let mut params = json!({"clip_ids":clips,"delta":rational(&delta)?,"collision":"reject","link_policy":"expand"});
                if let Some(track) = target_track_id {
                    model::validate_id(&track)?;
                    params["target_track_id"] = json!(track);
                }
                context.request("clips.move", params)
            }
            Self::Split { context, clip, at } => context.request("clips.split", json!({"clip_id":clip,"at_sequence":rational(&at)?,"link_policy":"expand"})),
            Self::JoinThroughEdit { context, left, right } => context.request("clips.join_through_edit", json!({"left_id":left,"right_id":right})),
            Self::JoinThroughEdits { context, pairs } => {
                use model::through_edits::{AttributeEquality, JOIN, JoinInput};
                let mut adjacent_clip_pairs = Vec::with_capacity(pairs.len());
                for pair in pairs {
                    let (left, right) = pair.split_once(',').ok_or_else(|| model::invalid("Each pair requires two clip IDs separated by a comma"))?;
                    adjacent_clip_pairs.push(model::JoinThroughEditInput {
                        left_id: model::EntityId::parse(left)?,
                        right_id: model::EntityId::parse(right)?,
                    });
                }
                let input = JoinInput { adjacent_clip_pairs, attribute_equality_policy: AttributeEquality::Exact };
                input.validate()?;
                context.request(JOIN, serde_json::to_value(input)?)
            }
            Self::Roll { context, left, right, delta } => context.request("clips.roll", json!({
                "left_id":left,"right_id":right,"delta":rational(&delta)?,"link_policy":"expand"
            })),
            Self::Slide { context, left, clip, right, delta } => context.request("clips.slide", json!({
                "left_id":left,"clip_id":clip,"right_id":right,"delta":rational(&delta)?,"link_policy":"expand"
            })),
            Self::Trim { context, clips, head, tail } => context.request("clips.trim", json!({"clip_ids":clips,"head":rational(&head)?,"tail":rational(&tail)?,"link_policy":"expand"})),
            Self::Slip { context, clips, delta } => context.request("clips.slip", json!({"clip_ids":clips,"delta":rational(&delta)?,"link_policy":"expand"})),
            Self::Update { context, clips, enabled } => {
                use model::clip_participation::{COMMAND, Enabled, Input, Toggle};
                let enabled = match enabled.as_str() {
                    "true" => Enabled::Set(true),
                    "false" => Enabled::Set(false),
                    "toggle-each" => Enabled::Toggle(Toggle::ToggleEach),
                    _ => return Err(model::invalid("Choose true, false or toggle-each").into()),
                };
                let input = Input {
                    clip_ids: clips.into_iter().map(model::EntityId::parse).collect::<nw_domain::Result<_>>()?,
                    enabled,
                    link_policy: model::LinkPolicy::Expand,
                };
                context.request(COMMAND, serde_json::to_value(input)?)
            }
            Self::Locked { context, clips, locked } => context.request("clips.set_locked", json!({
                "clip_ids":clips,"locked":locked,"link_policy":"expand"
            })),
            Self::Remove { context, clips } => context.request("clips.remove", json!({"clip_ids":clips,"mode":"lift","link_policy":"expand"})),
        }
    }
}

fn open_clipboard(path: &Path) -> Result<model::clipboard::Capture> {
    let value = document(path)?;
    let capture = if value.get("ok").is_some() {
        let response: Response = commands::parse(value)?;
        if !response.ok || response.error.is_some() || response.receipt_id.is_some() {
            return Err(model::invalid("Paste requires a successful clips copy result").into());
        }
        response
            .result
            .ok_or_else(|| model::invalid("Copied response contains no clipboard"))?
    } else {
        value
    };
    Ok(commands::parse(capture)?)
}
