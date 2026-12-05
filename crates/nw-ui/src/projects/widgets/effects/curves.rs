use super::{Clip, Group};
use eframe::egui;
use nw_domain::projects::{
    CompositionPolicy, EntityId,
    effects::{
        ClipEffect, CurvePoint, CurvesSettings, MAX_CURVE_POINTS, PictureEffect, SignalDomain,
    },
};

pub(super) fn initial() -> PictureEffect {
    PictureEffect::Curves {
        signal_domain: SignalDomain::Rgb8,
        settings: CurvesSettings::default(),
        bypass: false,
        enable_keys: Vec::new(),
    }
}

pub(super) fn can_update(group: &Group, clip: &Clip, item: &ClipEffect) -> bool {
    !item.effect.has_alpha_curve() || alpha_available(group, clip, &item.id)
}

pub(super) fn alpha_available(group: &Group, clip: &Clip, effect: &EntityId) -> bool {
    group.summary["read_only"] == false
        && group.view.sequence.as_deref() == Some(clip.sequence_id.as_str())
        && group.sequence.as_ref().is_some_and(|sequence| {
            sequence.settings.composition
                == Some(CompositionPolicy::EncodedRgb8StraightSourceOverV1)
        })
        && matches!(group.picture_effects.as_slice(), [item]
            if &item.id == effect && matches!(item.effect, PictureEffect::Curves { .. }))
        && group.source.as_ref().is_some_and(|source| {
            source["id"].as_str() == Some(clip.source_id.as_str())
                && source["kind"] == "source_binding"
                && source["kind_version"] == 1
                && source["envelope_version"] == 1
                && source["source_kind"] == "solid_color"
                && source["enabled"] == true
                && source["semantic_scope"] == "entity"
                && source["compatibility"] == "supported_or_optional_annotation"
                && group.summary["root_bin_id"]
                    .as_str()
                    .is_some_and(|root| source["owner_id"].as_str() == Some(root))
        })
}

pub(super) fn controls(ui: &mut egui::Ui, settings: &mut CurvesSettings, alpha_available: bool) {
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
    egui::CollapsingHeader::new("Alpha")
        .id_salt(("curves-channel", "Alpha"))
        .default_open(settings.alpha.is_some())
        .show(ui, |ui| {
            if !alpha_available {
                ui.small("Alpha editing needs an enabled, editable finite solid with only this Curves effect in a Straight-alpha solids (RGB8) sequence.");
            }
            let mut remap = settings.alpha.is_some();
            if ui.add_enabled(alpha_available, egui::Checkbox::new(&mut remap, "Remap alpha")).changed() {
                settings.alpha = remap.then(|| CurvePoint::IDENTITY.to_vec());
            }
            if let Some(points) = &mut settings.alpha {
                ui.small("0 is transparent. 255 is opaque.");
                ui.add_enabled_ui(alpha_available, |ui| channel(ui, "Alpha", points));
            }
        });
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
    initial: &ClipEffect,
    alpha: Option<&egui::Context>,
) -> ClipEffect {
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

    let key_denominator = if let Some(ctx) = alpha {
        let mut points = CurvePoint::IDENTITY.to_vec();
        let (index, mut point) = insert_candidate(&points).unwrap();
        point.output_code = 64;
        points[0].output_code = 255;
        points[1].output_code = 0;
        points.insert(index, point);
        settings.alpha = Some(points);
        let accepted = settings.clone();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            controls(ui, settings, false)
        })
        .drop_without_applying_deltas();
        assert_eq!(*settings, accepted);
        50
    } else {
        4
    };
    draft.next_at = time_form(Rational::new(1, key_denominator).unwrap());
    draft.add_key().unwrap();
    draft.keys[0].enabled = false;
    draft.item().unwrap()
}
