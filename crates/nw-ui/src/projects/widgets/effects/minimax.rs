//! Edit the shared RGB8 Minimax settings in the clip Inspector.
use super::channel_label;
use eframe::egui;
use nw_domain::projects::effects::{
    InvertChannels, MAX_MINIMAX_RADIUS_PIXELS, MinimaxDirection, MinimaxOperation, MinimaxSettings,
    PictureEffect, SignalDomain,
};

pub(super) fn initial() -> PictureEffect {
    PictureEffect::Minimax {
        signal_domain: SignalDomain::Rgb8,
        settings: MinimaxSettings::default(),
        bypass: false,
        enable_keys: Vec::new(),
    }
}

pub(super) fn controls(ui: &mut egui::Ui, settings: &mut MinimaxSettings) {
    ui.horizontal(|ui| {
        ui.label("Operation");
        egui::ComboBox::from_id_salt("minimax-operation")
            .selected_text(settings.operation.label())
            .show_ui(ui, |ui| {
                for operation in MinimaxOperation::ALL {
                    ui.selectable_value(&mut settings.operation, operation, operation.label());
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label("Direction");
        egui::ComboBox::from_id_salt("minimax-direction")
            .selected_text(settings.direction.label())
            .show_ui(ui, |ui| {
                for direction in MinimaxDirection::ALL {
                    ui.selectable_value(&mut settings.direction, direction, direction.label());
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label("Channels");
        egui::ComboBox::from_id_salt("minimax-channels")
            .selected_text(channel_label(settings.channels))
            .show_ui(ui, |ui| {
                for channels in [
                    InvertChannels::Rgb,
                    InvertChannels::Red,
                    InvertChannels::Green,
                    InvertChannels::Blue,
                ] {
                    ui.selectable_value(&mut settings.channels, channels, channel_label(channels));
                }
            });
    });
    ui.horizontal(|ui| {
        let radius = ui.label("Radius (pixels)");
        ui.add(
            egui::DragValue::new(&mut settings.radius_pixels).range(0..=MAX_MINIMAX_RADIUS_PIXELS),
        )
        .labelled_by(radius.id);
    });
}
