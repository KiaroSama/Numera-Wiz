//! Styled parameter editor for the active clip effect draft.
use super::{
    EffectDraft, arithmetic, channel_label, channel_matrix, curves, luma_range, minimax, rational,
    rotation_label,
};
use crate::theme::{self, Tokens};
use eframe::egui;
use nw_domain::projects::effects::{
    BoxBlurStrength, ClipEffect, InvertChannels, MAX_BRIGHTNESS_STEPS, MAX_CONTRAST_BASIS_POINTS,
    MAX_CROP_BASIS_POINTS, MAX_ENABLE_KEYS, MAX_GAMMA_EXPONENT_TENTHS, MAX_LEVELS_GAMMA_HUNDREDTHS,
    MAX_POSITION_BASIS_POINTS, MAX_TINT_AMOUNT_BASIS_POINTS, MIN_GAMMA_EXPONENT_TENTHS,
    MIN_LEVELS_GAMMA_HUNDREDTHS, MIN_POSTERIZE_LEVELS, PictureEffect, QuarterTurn, SignalDomain,
};

const DRAG_WIDTH: f32 = 88.0;

fn bounded_slider<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
) {
    let lbl = ui.label(label);
    let max_w = (ui.available_width() - 96.0).clamp(80.0, 240.0);
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = max_w;
        ui.add(egui::Slider::new(value, range).trailing_fill(true))
            .labelled_by(lbl.id);
    });
}

fn bounded_drag<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
) {
    ui.horizontal(|ui| {
        let lbl = ui.label(label);
        ui.add_sized([DRAG_WIDTH, 22.0], egui::DragValue::new(value).range(range))
            .labelled_by(lbl.id);
    });
}

impl EffectDraft {
    pub(super) fn panel(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        alpha: bool,
    ) -> Option<Result<ClipEffect, String>> {
        let mut early_err = None;
        theme::card_frame(t).show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            match &mut self.effect {
                PictureEffect::Invert {
                    channels,
                    mix_basis_points,
                    bypass,
                    ..
                } => {
                    ui.horizontal_wrapped(|ui| {
                        let lbl = ui.label("Channels");
                        egui::ComboBox::from_id_salt("channel-selection")
                            .width(96.0)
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
                            })
                            .response
                            .labelled_by(lbl.id);
                    });
                    bounded_slider(ui, "Mix (basis points)", mix_basis_points, 0..=10_000);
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
                    bounded_slider(
                        ui,
                        "Brightness (code steps)",
                        brightness_steps,
                        -MAX_BRIGHTNESS_STEPS..=MAX_BRIGHTNESS_STEPS,
                    );
                    bounded_slider(
                        ui,
                        "Contrast (10000 = original)",
                        contrast_basis_points,
                        0..=MAX_CONTRAST_BASIS_POINTS,
                    );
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
                    bounded_drag(
                        ui,
                        "Levels per RGB channel",
                        levels,
                        MIN_POSTERIZE_LEVELS..=u8::MAX,
                    );
                    ui.checkbox(bypass, "Bypass");
                }
                PictureEffect::Gamma {
                    exponent_tenths,
                    bypass,
                    ..
                } => {
                    bounded_drag(
                        ui,
                        "Exponent in tenths (10 = unchanged)",
                        exponent_tenths,
                        MIN_GAMMA_EXPONENT_TENTHS..=MAX_GAMMA_EXPONENT_TENTHS,
                    );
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
                        bounded_drag(ui, name, value, 0..=u8::MAX);
                    }
                    bounded_drag(
                        ui,
                        "Midtone gamma (100 = 1.0)",
                        &mut settings.gamma_hundredths,
                        MIN_LEVELS_GAMMA_HUNDREDTHS..=MAX_LEVELS_GAMMA_HUNDREDTHS,
                    );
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
                    bounded_drag(
                        ui,
                        "Amount (basis points)",
                        &mut settings.amount_basis_points,
                        0..=MAX_TINT_AMOUNT_BASIS_POINTS,
                    );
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
                    let lbl = ui.label("Blur strength");
                    egui::ComboBox::from_id_salt("box-blur-strength")
                        .width(156.0)
                        .selected_text(strength.label())
                        .show_ui(ui, |ui| {
                            for value in BoxBlurStrength::ALL {
                                ui.selectable_value(
                                    strength,
                                    value,
                                    format!("{} · {} px radius", value.label(), value.radius()),
                                );
                            }
                        })
                        .response
                        .labelled_by(lbl.id);
                    ui.checkbox(bypass, "Bypass");
                }
                PictureEffect::DipToBlack { .. } => {
                    early_err = Some(Err("Use the paired transition controls".into()));
                }
                PictureEffect::Transform {
                    placement, bypass, ..
                } => {
                    ui.horizontal_wrapped(|ui| {
                        let lbl = ui.label("Rotation");
                        egui::ComboBox::from_id_salt("picture-rotation")
                            .width(156.0)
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
                            })
                            .response
                            .labelled_by(lbl.id);
                    });
                    ui.small("Position in basis points. Positive values move right or down.");
                    for (label, position) in [
                        ("Horizontal", &mut placement.horizontal_basis_points),
                        ("Vertical", &mut placement.vertical_basis_points),
                    ] {
                        bounded_drag(
                            ui,
                            label,
                            position,
                            -MAX_POSITION_BASIS_POINTS..=MAX_POSITION_BASIS_POINTS,
                        );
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
                        bounded_drag(ui, label, edge, 0..=MAX_CROP_BASIS_POINTS);
                    }
                    ui.checkbox(bypass, "Bypass");
                }
            }
            if early_err.is_some() {
                return;
            }
            ui.separator();
            ui.label(
                egui::RichText::new("Hold keys on the source clock")
                    .size(12.0)
                    .color(t.text_dim),
            );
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
            if self.keys.len() < MAX_ENABLE_KEYS {
                rational(ui, "New key time", &mut self.next_at);
                if ui.button("Add hold key").clicked()
                    && let Err(error) = self.add_key()
                {
                    early_err = Some(Err(error));
                }
            }
            ui.add_space(4.0);
            if theme::primary_button(ui, t, true, "Apply effect settings").clicked() {
                early_err = Some(self.item());
            }
        });
        early_err
    }
}
