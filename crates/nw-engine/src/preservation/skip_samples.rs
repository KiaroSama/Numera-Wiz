//! Canonicalize trailing AAC `Skip Samples` packet duration for remux verification.
use nw_domain::time::Rational;
use serde_json::Value;

fn trailing_discard_padding(value: &Value) -> Option<i64> {
    let entries = value.get("side_data_list")?.as_array()?;
    let mut found = None;
    for item in entries {
        if item["side_data_type"].as_str() != Some("Skip Samples") {
            continue;
        }
        if item["skip_samples"].as_i64().unwrap_or(0) != 0 {
            return None;
        }
        let discard = item["discard_padding"].as_i64()?;
        if discard <= 0 || found.replace(discard).is_some() {
            return None;
        }
    }
    found
}

/// Normalize an AAC trailing frame whose container duration was expanded by
/// `discard_padding` to match the preceding constant frame duration.
///
/// Only applies when `skip_samples == 0`, `discard_padding > 0`, `clock` is `1/N`,
/// and `duration + discard_padding / N == prior_frame_duration`.
pub(super) fn canonical_duration(
    value: &Value,
    clock: Rational,
    duration: Option<Rational>,
    frame_duration: &mut Option<Rational>,
) -> Option<Rational> {
    let Some(discard) = trailing_discard_padding(value) else {
        if duration.is_some_and(|dur| dur > Rational::ZERO) {
            *frame_duration = duration;
        }
        return duration;
    };
    if clock.numerator() == 1
        && let (Some(dur), Some(prior), Ok(pad)) = (
            duration,
            *frame_duration,
            Rational::new(discard, clock.denominator()),
        )
        && dur.checked_add(pad).ok() == Some(prior)
    {
        return Some(prior);
    }
    duration
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_trailing_discard_padding_duration_only_when_exact() {
        let clock = Rational::new(1, 48_000).unwrap();
        let full = Rational::new(1024, 48_000).unwrap();
        let trimmed = Rational::new(896, 48_000).unwrap();
        let tampered = Rational::new(900, 48_000).unwrap();
        let tail = json!({
            "side_data_list": [{
                "side_data_type": "Skip Samples",
                "skip_samples": 0,
                "discard_padding": 128,
            }]
        });

        let mut prior = None;
        assert_eq!(
            canonical_duration(&json!({}), clock, Some(full), &mut prior),
            Some(full)
        );
        assert_eq!(prior, Some(full));
        assert_eq!(
            canonical_duration(&tail, clock, Some(trimmed), &mut prior),
            Some(full)
        );
        assert_eq!(
            canonical_duration(&tail, clock, Some(full), &mut prior),
            Some(full)
        );
        assert_eq!(
            canonical_duration(&tail, clock, Some(tampered), &mut prior),
            Some(tampered)
        );
    }
}
