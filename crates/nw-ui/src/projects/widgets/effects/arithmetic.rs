//! Controls for the admitted RGB8 channel arithmetic effect.
use eframe::egui;
use nw_domain::projects::effects::{
    ArithmeticOperation, ArithmeticOverflow, PictureEffect, SignalDomain,
};

pub(super) fn initial() -> PictureEffect {
    PictureEffect::Arithmetic {
        signal_domain: SignalDomain::Rgb8,
        operation: ArithmeticOperation::Add,
        operands_rgb: [0; 3],
        overflow: ArithmeticOverflow::Clip,
        bypass: false,
        enable_keys: Vec::new(),
    }
}

pub(super) fn controls(
    ui: &mut egui::Ui,
    operation: &mut ArithmeticOperation,
    operands_rgb: &mut [u8; 3],
) {
    ui.horizontal(|ui| {
        let label = ui.label("Operation");
        egui::ComboBox::from_id_salt("channel-arithmetic-operation")
            .selected_text(operation.label())
            .show_ui(ui, |ui| {
                for option in ArithmeticOperation::ALL {
                    ui.selectable_value(operation, option, option.label());
                }
            })
            .response
            .labelled_by(label.id);
    });
    ui.horizontal_wrapped(|ui| {
        for (channel, operand) in ["Red", "Green", "Blue"].into_iter().zip(operands_rgb) {
            let label = ui.label(channel);
            ui.add(egui::DragValue::new(operand).range(0..=u8::MAX))
                .labelled_by(label.id);
        }
    });
}
