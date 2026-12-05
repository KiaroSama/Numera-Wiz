//! The shared clip Inspector edits a revision-bound draft through project commands.
mod arithmetic;
mod channel_matrix;
mod curves;
mod draft_refresh;
mod luma_range;
mod minimax;
#[cfg(test)]
pub(in crate::projects) use curves::exercise_draft as exercise_curves_draft;
pub(in crate::projects) use draft_refresh::{EFFECT_DRAFT_CLOSED, reconcile_effect_draft};

use super::*;
use nw_domain::projects::{
    EntityId,
    effects::{
        AffinePlacement, BoxBlurStrength, ChannelMixSettings, ClipEffect, CropMargins,
        DEFAULT_POSTERIZE_LEVELS, EnableKeyframe, IDENTITY_GAMMA_EXPONENT_TENTHS, InvertChannels,
        LevelsSettings, MAX_BRIGHTNESS_STEPS, MAX_CONTRAST_BASIS_POINTS, MAX_CROP_BASIS_POINTS,
        MAX_EFFECTS, MAX_ENABLE_KEYS, MAX_GAMMA_EXPONENT_TENTHS, MAX_LEVELS_GAMMA_HUNDREDTHS,
        MAX_POSITION_BASIS_POINTS, MAX_TINT_AMOUNT_BASIS_POINTS, MIN_GAMMA_EXPONENT_TENTHS,
        MIN_LEVELS_GAMMA_HUNDREDTHS, MIN_POSTERIZE_LEVELS, MonochromeMethod, MonochromeSignal,
        PictureEffect, QuarterTurn, SignalDomain, SrgbTintSettings,
    },
    hash,
};

pub(in crate::projects) enum EffectEdit {
    Add,
    AddBrightnessContrast,
    AddMonochrome,
    AddLumaRange,
    AddPosterize,
    AddGamma,
    AddLevels,
    AddCurves,
    AddTint,
    AddChannelMix,
    AddArithmetic,
    AddMinimax,
    AddBoxBlur,
    AddHorizontalFlip,
    AddVerticalFlip,
    AddCrop,
    AddTransform,
    Update {
        item: ClipEffect,
        index: Option<usize>,
    },
    Remove(EntityId),
}

pub(in crate::projects) struct EffectDraft {
    project: String,
    clip: String,
    id: EntityId,
    baseline: PictureEffect,
    effect: PictureEffect,
    keys: Vec<KeyDraft>,
    next_at: ExactForm,
}

struct KeyDraft {
    id: EntityId,
    at: ExactForm,
    enabled: bool,
}

fn video_clip(group: &Group) -> Option<(&str, &Clip)> {
    let track = group.track.as_ref()?;
    if track.kind != TrackKind::Video {
        return None;
    }
    Some((group.view.clip.as_deref()?, group.clip.as_ref()?))
}

fn editable(group: &Group, clip: &Clip) -> bool {
    group.clip_enabled
        && !clip.locked
        && group.track.as_ref().is_some_and(|track| !track.locked)
        && group
            .sequence
            .as_ref()
            .is_some_and(|sequence| !sequence.locked)
}

fn channel_label(channel: InvertChannels) -> &'static str {
    match channel {
        InvertChannels::Rgb => "RGB",
        InvertChannels::Red => "Red",
        InvertChannels::Green => "Green",
        InvertChannels::Blue => "Blue",
    }
}

fn rotation_label(turn: QuarterTurn) -> &'static str {
    match turn {
        QuarterTurn::None => "None",
        QuarterTurn::Clockwise90 => "90° clockwise",
        QuarterTurn::Counterclockwise90 => "90° counterclockwise",
        QuarterTurn::HalfTurn => "180°",
    }
}

fn time_form(time: Rational) -> ExactForm {
    ExactForm::new(
        &time.numerator().to_string(),
        &time.denominator().to_string(),
    )
}

impl EffectDraft {
    fn new(group: &Group, clip: &str, item: &ClipEffect, source_start: Rational) -> Self {
        Self {
            project: group.key.project.clone(),
            clip: clip.into(),
            id: item.id.clone(),
            baseline: item.effect.clone(),
            effect: item.effect.clone(),
            keys: item
                .effect
                .enable_keys()
                .iter()
                .map(|key| KeyDraft {
                    id: key.id.clone(),
                    at: time_form(key.source_time),
                    enabled: key.enabled,
                })
                .collect(),
            next_at: time_form(source_start),
        }
    }

    pub(in crate::projects) fn item(&self) -> Result<ClipEffect, String> {
        let mut enable_keys = self
            .keys
            .iter()
            .map(|key| {
                Ok(EnableKeyframe {
                    id: key.id.clone(),
                    source_time: key.at.value()?,
                    enabled: key.enabled,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        enable_keys.sort_by_key(|key| key.source_time);
        let mut effect = self.effect.clone();
        match &mut effect {
            PictureEffect::Invert {
                enable_keys: keys, ..
            }
            | PictureEffect::BrightnessContrast {
                enable_keys: keys, ..
            }
            | PictureEffect::Monochrome {
                enable_keys: keys, ..
            }
            | PictureEffect::LumaRange {
                enable_keys: keys, ..
            }
            | PictureEffect::Posterize {
                enable_keys: keys, ..
            }
            | PictureEffect::Gamma {
                enable_keys: keys, ..
            }
            | PictureEffect::Levels {
                enable_keys: keys, ..
            }
            | PictureEffect::Curves {
                enable_keys: keys, ..
            }
            | PictureEffect::TwoColorTint {
                enable_keys: keys, ..
            }
            | PictureEffect::ChannelMix {
                enable_keys: keys, ..
            }
            | PictureEffect::Arithmetic {
                enable_keys: keys, ..
            }
            | PictureEffect::Minimax {
                enable_keys: keys, ..
            }
            | PictureEffect::BoxBlur {
                enable_keys: keys, ..
            }
            | PictureEffect::FlipHorizontal {
                enable_keys: keys, ..
            }
            | PictureEffect::FlipVertical {
                enable_keys: keys, ..
            }
            | PictureEffect::Transform {
                enable_keys: keys, ..
            }
            | PictureEffect::CropMask {
                enable_keys: keys, ..
            } => *keys = enable_keys,
            PictureEffect::DipToBlack { .. } => {
                return Err("Use the paired transition controls".into());
            }
        }
        effect.validate().map_err(|error| error.message)?;
        Ok(ClipEffect {
            id: self.id.clone(),
            effect,
        })
    }

    fn add_key(&mut self) -> Result<(), String> {
        let at = self.next_at.value()?;
        if at < Rational::ZERO || self.keys.iter().any(|key| key.at.value().ok() == Some(at)) {
            return Err("Choose a distinct nonnegative source time.".into());
        }
        for attempt in 0..=self.keys.len() {
            let digest = hash(format!("{}:{}:{attempt}", self.id, exact(at)).as_bytes());
            let id = EntityId::parse(format!(
                "{}-{}-{}-{}-{}",
                &digest[..8],
                &digest[8..12],
                &digest[12..16],
                &digest[16..20],
                &digest[20..32],
            ))
            .map_err(|error| error.message)?;
            if self.keys.iter().all(|key| key.id != id) {
                self.keys.push(KeyDraft {
                    id,
                    at: time_form(at),
                    enabled: true,
                });
                return Ok(());
            }
        }
        Err("Could not reserve a distinct hold key identity.".into())
    }

    fn panel(&mut self, ui: &mut egui::Ui, alpha: bool) -> Option<Result<ClipEffect, String>> {
        match &mut self.effect {
            PictureEffect::Invert {
                channels,
                mix_basis_points,
                bypass,
                ..
            } => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Channels");
                    egui::ComboBox::from_id_salt("channel-selection")
                        .selected_text(channel_label(*channels))
                        .show_ui(ui, |ui| {
                            for channel in [
                                InvertChannels::Rgb,
                                InvertChannels::Red,
                                InvertChannels::Green,
                                InvertChannels::Blue,
                            ] {
                                ui.selectable_value(channels, channel, channel_label(channel));
                            }
                        });
                });
                ui.label("Mix (basis points)");
                ui.add(egui::Slider::new(mix_basis_points, 0..=10_000));
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::BrightnessContrast {
                signal_domain: SignalDomain::Rgb8,
                brightness_steps,
                contrast_basis_points,
                bypass,
                ..
            } => {
                ui.small("Signal domain: 8-bit display RGB");
                ui.label("Brightness (code steps)");
                ui.add(egui::Slider::new(
                    brightness_steps,
                    -MAX_BRIGHTNESS_STEPS..=MAX_BRIGHTNESS_STEPS,
                ));
                ui.label("Contrast (10000 = original)");
                ui.add(egui::Slider::new(
                    contrast_basis_points,
                    0..=MAX_CONTRAST_BASIS_POINTS,
                ));
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::FlipHorizontal { bypass, .. }
            | PictureEffect::FlipVertical { bypass, .. } => {
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::Monochrome { bypass, .. } => {
                ui.small("sRGB input · Rec.709 linear luminance");
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::LumaRange {
                settings, bypass, ..
            } => {
                luma_range::controls(ui, settings);
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::Posterize { levels, bypass, .. } => {
                ui.horizontal(|ui| {
                    let label = ui.label("Levels per RGB channel");
                    ui.add(egui::DragValue::new(levels).range(MIN_POSTERIZE_LEVELS..=u8::MAX))
                        .labelled_by(label.id);
                });
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::Gamma {
                exponent_tenths,
                bypass,
                ..
            } => {
                ui.horizontal(|ui| {
                    let label = ui.label("Exponent in tenths (10 = unchanged)");
                    ui.add(
                        egui::DragValue::new(exponent_tenths)
                            .range(MIN_GAMMA_EXPONENT_TENTHS..=MAX_GAMMA_EXPONENT_TENTHS),
                    )
                    .labelled_by(label.id);
                });
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::Levels {
                settings, bypass, ..
            } => {
                for (name, value) in [
                    ("Input black", &mut settings.input_black),
                    ("Input white", &mut settings.input_white),
                    ("Output black", &mut settings.output_black),
                    ("Output white", &mut settings.output_white),
                ] {
                    ui.horizontal(|ui| {
                        let label = ui.label(name);
                        ui.add(egui::DragValue::new(value).range(0..=u8::MAX))
                            .labelled_by(label.id);
                    });
                }
                ui.horizontal(|ui| {
                    let label = ui.label("Midtone gamma (100 = 1.0)");
                    ui.add(
                        egui::DragValue::new(&mut settings.gamma_hundredths)
                            .range(MIN_LEVELS_GAMMA_HUNDREDTHS..=MAX_LEVELS_GAMMA_HUNDREDTHS),
                    )
                    .labelled_by(label.id);
                });
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::Curves {
                settings, bypass, ..
            } => {
                curves::controls(ui, settings, alpha);
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::TwoColorTint {
                settings, bypass, ..
            } => {
                for (name, value) in [
                    ("Map black to", &mut settings.black_rgb),
                    ("Map white to", &mut settings.white_rgb),
                ] {
                    ui.horizontal(|ui| {
                        let label = ui.label(name);
                        ui.color_edit_button_srgb(value).labelled_by(label.id);
                    });
                }
                ui.horizontal(|ui| {
                    let label = ui.label("Amount (basis points)");
                    ui.add(
                        egui::DragValue::new(&mut settings.amount_basis_points)
                            .range(0..=MAX_TINT_AMOUNT_BASIS_POINTS),
                    )
                    .labelled_by(label.id);
                });
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::ChannelMix {
                settings, bypass, ..
            } => {
                channel_matrix::controls(ui, settings);
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::Arithmetic {
                operation,
                operands_rgb,
                bypass,
                ..
            } => {
                arithmetic::controls(ui, operation, operands_rgb);
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::Minimax {
                settings, bypass, ..
            } => {
                minimax::controls(ui, settings);
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::BoxBlur {
                strength, bypass, ..
            } => {
                ui.label("Blur strength");
                egui::ComboBox::from_id_salt("box-blur-strength")
                    .selected_text(strength.label())
                    .show_ui(ui, |ui| {
                        for value in BoxBlurStrength::ALL {
                            ui.selectable_value(
                                strength,
                                value,
                                format!("{} · {} px radius", value.label(), value.radius()),
                            );
                        }
                    });
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::DipToBlack { .. } => {
                return Some(Err("Use the paired transition controls".into()));
            }
            PictureEffect::Transform {
                placement, bypass, ..
            } => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Rotation");
                    egui::ComboBox::from_id_salt("picture-rotation")
                        .selected_text(rotation_label(placement.rotation))
                        .show_ui(ui, |ui| {
                            for turn in [
                                QuarterTurn::None,
                                QuarterTurn::Clockwise90,
                                QuarterTurn::Counterclockwise90,
                                QuarterTurn::HalfTurn,
                            ] {
                                ui.selectable_value(
                                    &mut placement.rotation,
                                    turn,
                                    rotation_label(turn),
                                );
                            }
                        });
                });
                ui.small("Position in basis points. Positive values move right or down.");
                for (label, position) in [
                    ("Horizontal", &mut placement.horizontal_basis_points),
                    ("Vertical", &mut placement.vertical_basis_points),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.add(
                            egui::DragValue::new(position)
                                .range(-MAX_POSITION_BASIS_POINTS..=MAX_POSITION_BASIS_POINTS),
                        );
                    });
                }
                ui.checkbox(bypass, "Bypass");
            }
            PictureEffect::CropMask {
                margins, bypass, ..
            } => {
                ui.small("Margins in basis points (2500 = 25%).");
                for (label, edge) in [
                    ("Left", &mut margins.left_basis_points),
                    ("Top", &mut margins.top_basis_points),
                    ("Right", &mut margins.right_basis_points),
                    ("Bottom", &mut margins.bottom_basis_points),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.add(egui::DragValue::new(edge).range(0..=MAX_CROP_BASIS_POINTS));
                    });
                }
                ui.checkbox(bypass, "Bypass");
            }
        }
        ui.separator();
        ui.label("Hold keys on the source clock");
        let mut remove = None;
        for (index, key) in self.keys.iter_mut().enumerate() {
            ui.push_id(key.id.as_str(), |ui| {
                rational(ui, "Source seconds", &mut key.at);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut key.enabled, "Enabled from this key");
                    if ui.button("Remove key").clicked() {
                        remove = Some(index);
                    }
                });
            });
        }
        if let Some(index) = remove {
            self.keys.remove(index);
        }
        let mut result = None;
        if self.keys.len() < MAX_ENABLE_KEYS {
            rational(ui, "New key time", &mut self.next_at);
            if ui.button("Add hold key").clicked()
                && let Err(error) = self.add_key()
            {
                result = Some(Err(error));
            }
        }
        if ui.button("Apply effect settings").clicked() {
            return Some(self.item());
        }
        result
    }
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

    pub(super) fn project_clip_effects(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some((clip_id, clip)) = video_clip(group) else {
            return;
        };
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
                    ui.push_id(effect.id.as_str(), |ui| {
                        let settings = draft.as_ref().is_some_and(|draft| draft.id == effect.id);
                        let description = match &effect.effect {
                            PictureEffect::Invert { channels, .. } => {
                                format!("Invert {}", channel_label(*channels))
                            }
                            PictureEffect::BrightnessContrast { .. } => {
                                "Brightness & contrast".into()
                            }
                            PictureEffect::Monochrome { .. } => "Black & white (sRGB)".into(),
                            PictureEffect::LumaRange { .. } => "Luma range (Extract)".into(),
                            PictureEffect::Posterize { levels, .. } => {
                                format!("Posterize ({levels} levels)")
                            }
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
                            PictureEffect::BoxBlur { strength, .. } => {
                                format!("Box Blur ({})", strength.label())
                            }
                            PictureEffect::FlipHorizontal { .. } => "Horizontal flip".into(),
                            PictureEffect::FlipVertical { .. } => "Vertical flip".into(),
                            PictureEffect::DipToBlack { .. } => return,
                            PictureEffect::Transform { .. } => "Position and rotation".into(),
                            PictureEffect::CropMask { .. } => "Crop with black matte".into(),
                        };
                        let label = format!(
                            "{}. {description}{}",
                            index + 1,
                            if effect.effect.bypassed() {
                                " · Bypassed"
                            } else {
                                ""
                            }
                        );
                        if ui.selectable_label(settings, label).clicked() {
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
                        if !effect.effect.enable_keys().is_empty() {
                            ui.small(format!("{} hold keys", effect.effect.enable_keys().len()));
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (target, label) in [
                                (index.checked_sub(1), "Move up"),
                                (Some(index + 1), "Move down"),
                            ] {
                                let allowed = target.is_some_and(|index| index < regular_count);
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
                }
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
                        .add_enabled_ui(can_apply, |ui| draft.panel(ui, alpha))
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
