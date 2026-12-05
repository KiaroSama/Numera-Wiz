use nw_domain::projects::effects::{
    CurvePoint, CurvesSettings, MAX_CURVE_POINTS, PictureEffect, SignalDomain,
};

pub(super) fn initial() -> PictureEffect {
    PictureEffect::Curves {
        signal_domain: SignalDomain::Rgb8,
        settings: CurvesSettings::default(),
        bypass: false,
        enable_keys: Vec::new(),
    }
}

pub(super) fn controls(ui: &mut egui::Ui, settings: &mut CurvesSettings) {
    if let Err(error) = settings.validate() {
        ui.label(error.message);
        return;
    }
    ui.small("Master follows the individual color curves. Codes range from 0 to 255.");
    for (label, points) in [
        ("Master", &mut settings.master),
        ("Red", &mut settings.red),
        ("Green", &mut settings.green),
        ("Blue", &mut settings.blue),
    ] {
        egui::CollapsingHeader::new(label)
            .id_salt(("curves-channel", label))
            .default_open(label == "Master")
            .show(ui, |ui| channel(ui, label, points));
    }
}

fn channel(ui: &mut egui::Ui, label: &str, points: &mut Vec<CurvePoint>) {
    let mut remove = None;
    let last = points.len() - 1;
    for index in 0..=last {
        let input_range = if index == 0 || index == last {
            None
        } else {
            Some((points[index - 1].input_code + 1)..=(points[index + 1].input_code - 1))
        };
        let point = &mut points[index];
        ui.push_id(index, |ui| {
            ui.horizontal_wrapped(|ui| {
                let input = ui.label(format!("Input {}", index + 1));
                if let Some(range) = input_range {
                    ui.add(egui::DragValue::new(&mut point.input_code).range(range))
                        .labelled_by(input.id);
                } else {
                    ui.monospace(point.input_code.to_string());
                }
                let output = ui.label(format!("Output {}", index + 1));
                ui.add(egui::DragValue::new(&mut point.output_code).range(0..=u8::MAX))
                    .labelled_by(output.id);
                if index != 0
                    && index != last
                    && ui.button(format!("Remove point {}", index + 1)).clicked()
                {
                    remove = Some(index);
                }
            });
        });
    }
    if let Some(index) = remove {
        points.remove(index);
    }
    let candidate = insert_candidate(points);
    if ui
        .add_enabled(
            candidate.is_some(),
            egui::Button::new(format!("Add {label} point")),
        )
        .clicked()
        && let Some((index, point)) = candidate
    {
        points.insert(index, point);
    }
}

fn insert_candidate(points: &[CurvePoint]) -> Option<(usize, CurvePoint)> {
    if points.len() >= MAX_CURVE_POINTS {
        return None;
    }
    let (left, neighbors) = points
        .windows(2)
        .enumerate()
        .max_by_key(|(_, pair)| pair[1].input_code - pair[0].input_code)?;
    let first = &neighbors[0];
    let second = &neighbors[1];
    (second.input_code - first.input_code > 1).then_some((
        left + 1,
        CurvePoint {
            input_code: u8::midpoint(first.input_code, second.input_code),
            output_code: u8::midpoint(first.output_code, second.output_code),
        },
    ))
}

#[cfg(test)]
pub(in crate::projects) fn exercise_draft(
    group: &super::Group,
    clip_id: &str,
    initial: &nw_domain::projects::effects::ClipEffect,
) -> nw_domain::projects::effects::ClipEffect {
    use super::{EffectDraft, Rational, time_form};

    let mut draft = EffectDraft::new(group, clip_id, initial, Rational::ZERO);
    let PictureEffect::Curves {
        settings, bypass, ..
    } = &mut draft.effect
    else {
        panic!("Expected a Curves draft");
    };
    *bypass = true;
    let (index, mut point) = insert_candidate(&settings.master).unwrap();
    assert_eq!((index, point.input_code, point.output_code), (1, 127, 127));
    point.output_code = 175;
    settings.master.insert(index, point);
    settings.red[0].output_code = 255;
    settings.red[1].output_code = 0;
    let mut bounded = settings.blue.clone();
    while let Some((index, point)) = insert_candidate(&bounded) {
        bounded.insert(index, point);
    }
    assert_eq!(bounded.len(), MAX_CURVE_POINTS);
    assert!(
        bounded
            .windows(2)
            .all(|pair| pair[0].input_code < pair[1].input_code)
    );

    draft.next_at = time_form(Rational::new(1, 4).unwrap());
    draft.add_key().unwrap();
    draft.keys[0].enabled = false;
    draft.item().unwrap()
}
