//! Edit exact color settings without changing the drag controls.
use eframe::egui;
use nw_domain::{avc_export::PictureAdjustment, time::Rational};
use std::cell::Cell;

fn label(kind: PictureAdjustment) -> &'static str {
    match kind {
        PictureAdjustment::Brightness => "Brightness",
        PictureAdjustment::Contrast => "Contrast",
        PictureAdjustment::Saturation => "Saturation",
        PictureAdjustment::Gamma => "Gamma",
    }
}

fn approx(value: Rational) -> f64 {
    value.numerator() as f64 / value.denominator() as f64
}

fn decimal_or_fraction(text: &str) -> Option<Rational> {
    if let Some((num, den)) = text.split_once('/') {
        return Rational::new(num.parse().ok()?, den.parse().ok()?).ok();
    }
    let (decimal, exponent) = match text.split_once(['e', 'E']) {
        Some((decimal, exponent)) => (decimal, exponent.parse::<i32>().ok()?),
        None => (text, 0),
    };
    let (sign, unsigned) = if let Some(unsigned) = decimal.strip_prefix('-') {
        ("-", unsigned)
    } else {
        ("", decimal.strip_prefix('+').unwrap_or(decimal))
    };
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if (whole.is_empty() && fraction.is_empty())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{whole}{fraction}");
    let significant = digits.trim_end_matches('0');
    if significant.is_empty() {
        return Some(Rational::ZERO);
    }
    let exponent = exponent
        .checked_sub(fraction.len() as i32)?
        .checked_add((digits.len() - significant.len()) as i32)?;
    let numerator = format!("{sign}{significant}").parse::<i64>().ok()?;
    let factor = 10_i64.checked_pow(exponent.unsigned_abs())?;
    if exponent < 0 {
        Rational::new(numerator, factor).ok()
    } else {
        Rational::new(numerator.checked_mul(factor)?, 1).ok()
    }
}

pub(super) fn parse(text: &str, kind: PictureAdjustment) -> Result<Option<Rational>, String> {
    let invalid = || {
        let bounds = kind.bounds();
        format!(
            "Enter {} as a number or fraction from {} to {}.",
            label(kind),
            approx(*bounds.start()),
            approx(*bounds.end())
        )
    };
    if text.len() > 96 {
        return Err(invalid());
    }
    let text: String = text
        .chars()
        .filter(|character| !character.is_whitespace())
        .map(|character| if character == '−' { '-' } else { character })
        .collect();
    if text.is_empty() {
        return Ok(None);
    }
    decimal_or_fraction(&text)
        .filter(|value| kind.bounds().contains(value))
        .map(Some)
        .ok_or_else(invalid)
}

pub(super) fn control(
    ui: &mut egui::Ui,
    kind: PictureAdjustment,
    value: &mut Option<Rational>,
    error: &mut Option<String>,
) -> bool {
    let previous = *value;
    let neutral = if kind == PictureAdjustment::Brightness {
        0.0
    } else {
        1.0
    };
    let mut drag = previous.map_or(neutral, approx);
    let bounds = kind.bounds();
    let typed = Cell::new(None);
    let formatter = ui.style().number_formatter.clone();
    let caption = if let Some(message) = error.as_ref() {
        ui.colored_label(ui.visuals().error_fg_color, label(kind))
            .on_hover_text(message.as_str())
    } else {
        ui.label(label(kind))
    };
    let response = ui
        .add(
            egui::DragValue::new(&mut drag)
                .range(approx(*bounds.start())..=approx(*bounds.end()))
                .speed(0.01)
                .update_while_editing(false)
                .custom_formatter(|number, decimals| {
                    if let Some(exact) = previous
                        && 1000 % exact.denominator() != 0
                        && number == approx(exact)
                    {
                        format!("{}/{}", exact.numerator(), exact.denominator())
                    } else {
                        formatter.format(number, decimals)
                    }
                })
                .custom_parser(|text| {
                    typed.set(Some(parse(text, kind)));
                    // The text result stays exact. The widget's float is for dragging.
                    None
                }),
        )
        .labelled_by(caption.id)
        .on_hover_text(
            "Drag to adjust. Click to enter a number or fraction. Clear the entry to reset.",
        );
    let was_invalid = error.is_some();
    match typed.into_inner() {
        Some(Ok(exact)) => {
            *error = None;
            *value = exact;
        }
        Some(Err(message)) => *error = Some(message),
        None if response.changed() => {
            *error = None;
            let numerator = (drag * 1000.0).round() as i64;
            *value = (numerator != (neutral * 1000.0) as i64)
                .then(|| Rational::new(numerator, 1000).expect("Fixed drag precision"));
        }
        None => {}
    }
    *value != previous || error.is_some() != was_invalid
}
