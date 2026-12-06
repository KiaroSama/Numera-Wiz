//! Edit all output rows of the shared Channel Mix effect.
use eframe::egui;
use nw_domain::projects::effects::{ChannelMixSettings, MAX_CHANNEL_MIX_BASIS_POINTS};

pub(super) fn controls(ui: &mut egui::Ui, settings: &mut ChannelMixSettings) {
    ui.small("Basis points (10,000 = ×1)");
    ui.checkbox(&mut settings.monochrome, "Use red row for all channels");

    egui::Grid::new("channel_mix_matrix").show(ui, |ui| {
        ui.label("Output");
        let columns =
            ["Red input", "Green input", "Blue input", "Offset"].map(|column| ui.label(column).id);
        ui.end_row();
        let multichannel = !settings.monochrome;
        for (output, row, enabled) in [
            ("Red output", &mut settings.red, true),
            ("Green output", &mut settings.green, multichannel),
            ("Blue output", &mut settings.blue, multichannel),
        ] {
            let label = ui.label(output);
            for (value, column) in row.iter_mut().zip(columns) {
                ui.add_enabled(
                    enabled,
                    egui::DragValue::new(value)
                        .range(-MAX_CHANNEL_MIX_BASIS_POINTS..=MAX_CHANNEL_MIX_BASIS_POINTS),
                )
                .labelled_by(label.id)
                .labelled_by(column);
            }
            ui.end_row();
        }
    });
}
