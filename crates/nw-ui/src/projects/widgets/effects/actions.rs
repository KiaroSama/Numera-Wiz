//! Command dispatch and Inspector list for clip picture effects.
use super::{
    EffectDraft, EffectEdit, Group, WizApp, arithmetic, channel_label, curves, editable, minimax,
    video_clip,
};
use crate::theme::{self, Tone};
use eframe::egui;
use nw_domain::projects::effects::{
    AffinePlacement, BoxBlurStrength, ChannelMixSettings, CropMargins, DEFAULT_POSTERIZE_LEVELS,
    IDENTITY_GAMMA_EXPONENT_TENTHS, InvertChannels, LevelsSettings, MAX_EFFECTS, MonochromeMethod,
    MonochromeSignal, PictureEffect, SignalDomain, SrgbTintSettings,
};
use serde_json::json;

fn effect_description(effect: &PictureEffect) -> Option<String> {
    Some(match effect {
        PictureEffect::Invert { channels, .. } => format!("Invert {}", channel_label(*channels)),
        PictureEffect::BrightnessContrast { .. } => "Brightness & contrast".into(),
        PictureEffect::Monochrome { .. } => "Black & white (sRGB)".into(),
        PictureEffect::LumaRange { .. } => "Luma range (Extract)".into(),
        PictureEffect::Posterize { levels, .. } => format!("Posterize ({levels} levels)"),
        PictureEffect::Gamma {
            exponent_tenths, ..
        } => {
            format!("Gamma {}.{}", exponent_tenths / 10, exponent_tenths % 10)
        }
        PictureEffect::Levels { .. } => "Levels".into(),
        PictureEffect::Curves { .. } => "Curves (RGB)".into(),
        PictureEffect::TwoColorTint { .. } => "Tint (sRGB)".into(),
        PictureEffect::ChannelMix { .. } => "Channel Mix".into(),
        PictureEffect::Arithmetic { operation, .. } => {
            format!("Channel arithmetic ({})", operation.label())
        }
        PictureEffect::Minimax { settings, .. } => {
            format!("Minimax ({})", settings.operation.label())
        }
        PictureEffect::BoxBlur { strength, .. } => format!("Box Blur ({})", strength.label()),
        PictureEffect::FlipHorizontal { .. } => "Horizontal flip".into(),
        PictureEffect::FlipVertical { .. } => "Vertical flip".into(),
        PictureEffect::DipToBlack { .. } => return None,
        PictureEffect::Transform { .. } => "Position and rotation".into(),
        PictureEffect::CropMask { .. } => "Crop with black matte".into(),
    })
}

impl WizApp {
    pub(in crate::projects) fn project_edit_effect(
        &mut self,
        edit: EffectEdit,
        ctx: &egui::Context,
    ) {
        let Some(group) = self.projects.group.as_ref() else {
            return;
        };
        let Some((id, clip)) = video_clip(group) else {
            return;
        };
        if !self.project_ready() || !editable(group, clip) {
            return;
        }
        let (command, params) = match edit {
            EffectEdit::Add => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::Invert{
                    channels:InvertChannels::Rgb,mix_basis_points:10_000,bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddBrightnessContrast => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::BrightnessContrast{
                    signal_domain:SignalDomain::Rgb8,brightness_steps:0,
                    contrast_basis_points:10_000,bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddMonochrome => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::Monochrome{
                    method:MonochromeMethod::LuminanceMatrix,signal_domain:MonochromeSignal::Srgb8,
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddLumaRange => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::LumaRange{
                    signal_domain:MonochromeSignal::Srgb8,settings:Default::default(),
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddPosterize => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::Posterize{
                    signal_domain:SignalDomain::Rgb8,levels:DEFAULT_POSTERIZE_LEVELS,
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddGamma => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::Gamma{
                    signal_domain:SignalDomain::Rgb8,exponent_tenths:IDENTITY_GAMMA_EXPONENT_TENTHS,
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddLevels => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::Levels{
                    signal_domain:SignalDomain::Rgb8,settings:LevelsSettings::default(),
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddCurves => (
                "effects.add",
                json!({"clip_id":id,"effect":curves::initial()}),
            ),
            EffectEdit::AddTint => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::TwoColorTint{
                    settings:SrgbTintSettings::default(),bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddBoxBlur => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::BoxBlur{
                    signal_domain:SignalDomain::Rgb8,strength:BoxBlurStrength::Light,
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddChannelMix => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::ChannelMix{
                    signal_domain:SignalDomain::Rgb8,settings:ChannelMixSettings::default(),
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddArithmetic => (
                "effects.add",
                json!({"clip_id":id,"effect":arithmetic::initial()}),
            ),
            EffectEdit::AddMinimax => (
                "effects.add",
                json!({"clip_id":id,"effect":minimax::initial()}),
            ),
            EffectEdit::AddHorizontalFlip => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::FlipHorizontal{
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddVerticalFlip => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::FlipVertical{
                    bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddTransform => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::Transform{
                    placement:AffinePlacement::default(),bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::AddCrop => (
                "effects.add",
                json!({"clip_id":id,"effect":PictureEffect::CropMask{
                    margins:CropMargins::default(),bypass:false,enable_keys:Vec::new()
                }}),
            ),
            EffectEdit::Update { item, index } => {
                if !curves::can_update(group, clip, &item) {
                    return;
                }
                let mut params = json!({"clip_id":id,"effect_id":item.id,"effect":item.effect});
                if let Some(index) = index {
                    params["index"] = json!(index);
                }
                ("effects.update", params)
            }
            EffectEdit::Remove(effect_id) => (
                "effects.remove",
                json!({"clip_id":id,"effect_id":effect_id}),
            ),
        };
        self.mutate_project(command, params, ctx);
    }

    pub(in crate::projects::widgets) fn project_clip_effects(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
    ) {
        let Some((clip_id, clip)) = video_clip(group) else {
            return;
        };
        let t = self.current_tokens();
        let ready = self.project_ready() && editable(group, clip);
        let mut action = None;
        let draft = &mut self.projects.effect_draft;

        egui::CollapsingHeader::new("Picture effects")
            .id_salt(("clip-effects", clip_id))
            .show(ui, |ui| {
                let regular_count = group
                    .picture_effects
                    .iter()
                    .take_while(|entry| !matches!(entry.effect, PictureEffect::DipToBlack { .. }))
                    .count();
                if regular_count == 0 {
                    ui.small("No picture effects.");
                }
                for (index, effect) in group.picture_effects.iter().take(regular_count).enumerate()
                {
                    let Some(description) = effect_description(&effect.effect) else {
                        continue;
                    };
                    ui.push_id(effect.id.as_str(), |ui| {
                        let settings = draft.as_ref().is_some_and(|draft| draft.id == effect.id);
                        let fill = if settings { t.row_selected } else { t.card_bg };
                        let stroke = egui::Stroke::new(
                            1.0,
                            if settings { t.focus } else { t.border_subtle },
                        );
                        egui::Frame::NONE
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(egui::CornerRadius::same(t.radius_sm))
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_max_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    let label = format!("{}. {description}", index + 1);
                                    if ui
                                        .add(egui::Button::selectable(settings, label).truncate())
                                        .clicked()
                                    {
                                        *draft = if settings {
                                            None
                                        } else {
                                            Some(EffectDraft::new(
                                                group,
                                                clip_id,
                                                effect,
                                                clip.source_range.start,
                                            ))
                                        };
                                    }
                                    if effect.effect.bypassed() {
                                        theme::status_pill(ui, t, "Bypassed", Tone::Warning);
                                    }
                                    let key_count = effect.effect.enable_keys().len();
                                    if key_count > 0 {
                                        theme::numeric_chip(
                                            ui,
                                            t,
                                            &format!("{key_count} keys"),
                                            68.0,
                                            &format!("{key_count} hold keys"),
                                        );
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    for (target, label) in [
                                        (index.checked_sub(1), "Move up"),
                                        (Some(index + 1), "Move down"),
                                    ] {
                                        let allowed =
                                            target.is_some_and(|index| index < regular_count);
                                        if ui
                                            .add_enabled(ready && allowed, egui::Button::new(label))
                                            .clicked()
                                        {
                                            action = Some(EffectEdit::Update {
                                                item: effect.clone(),
                                                index: target,
                                            });
                                        }
                                    }
                                    if ui
                                        .add_enabled(ready, egui::Button::new("Remove effect"))
                                        .clicked()
                                    {
                                        action = Some(EffectEdit::Remove(effect.id.clone()));
                                    }
                                });
                            });
                        ui.add_space(3.0);
                    });
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let can_add = ready && group.picture_effects.len() < MAX_EFFECTS;
                    for (label, edit) in [
                        ("Add channel inversion", EffectEdit::Add),
                        (
                            "Add brightness & contrast",
                            EffectEdit::AddBrightnessContrast,
                        ),
                        ("Add horizontal flip", EffectEdit::AddHorizontalFlip),
                        ("Add vertical flip", EffectEdit::AddVerticalFlip),
                        ("Add crop", EffectEdit::AddCrop),
                        ("Add position and rotation", EffectEdit::AddTransform),
                        ("Add black & white (sRGB)", EffectEdit::AddMonochrome),
                        ("Add posterize", EffectEdit::AddPosterize),
                        ("Add gamma", EffectEdit::AddGamma),
                        ("Add levels", EffectEdit::AddLevels),
                        ("Add RGB curves", EffectEdit::AddCurves),
                        ("Add tint (sRGB)", EffectEdit::AddTint),
                        ("Add channel mix", EffectEdit::AddChannelMix),
                        ("Add box blur", EffectEdit::AddBoxBlur),
                        ("Add channel arithmetic", EffectEdit::AddArithmetic),
                        ("Add luma range", EffectEdit::AddLumaRange),
                        ("Add Minimax", EffectEdit::AddMinimax),
                    ] {
                        if ui.add_enabled(can_add, egui::Button::new(label)).clicked() {
                            action = Some(edit);
                        }
                    }
                });
                if let Some(draft) = draft {
                    ui.separator();
                    let alpha = ready && curves::alpha_available(group, clip, &draft.id);
                    let can_apply = ready && (alpha || !draft.effect.has_alpha_curve());
                    let result = ui
                        .add_enabled_ui(can_apply, |ui| draft.panel(ui, t, alpha))
                        .inner;
                    match result {
                        Some(Ok(item)) => action = Some(EffectEdit::Update { item, index: None }),
                        Some(Err(error)) => self.error = Some(error),
                        None => {}
                    }
                }
            });
        if let Some(action) = action {
            self.project_edit_effect(action, ui.ctx());
        }
    }
}
