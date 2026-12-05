//! Edit the captured Extract thresholds and feather settings.
use eframe::egui;
use nw_domain::projects::effects::{LumaRangeSettings, MAX_LUMA_SOFTNESS_BASIS_POINTS};

pub(super) fn controls(ui: &mut egui::Ui, settings: &mut LumaRangeSettings) {
    ui.horizontal(|ui| {
        let low = ui.label("Low luma code");
        ui.add(egui::DragValue::new(&mut settings.low_luma))
            .labelled_by(low.id);
        let high = ui.label("High luma code");
        ui.add(egui::DragValue::new(&mut settings.high_luma))
            .labelled_by(high.id);
    });
    ui.horizontal(|ui| {
        let label = ui.label("Softness (basis points)");
        ui.add(
            egui::DragValue::new(&mut settings.softness_basis_points)
                .range(0..=MAX_LUMA_SOFTNESS_BASIS_POINTS),
        )
        .labelled_by(label.id);
    });
    ui.checkbox(&mut settings.invert, "Invert mask");
}
