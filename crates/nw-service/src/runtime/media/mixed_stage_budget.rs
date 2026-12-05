//! Budget the selected PCM bytes before creating a whole-source stage.
use super::*;
use nw_domain::media::declared_relative_stream_window;

pub(super) fn mixed_input_bytes(asset: &Asset, sources: &[BoundSource]) -> Result<u64> {
    const CONTAINER_RESERVE: u64 = 32 * 1024 * 1024;
    let baseline = execution::exact(&asset.identity.bytes)?
        .saturating_mul(24)
        .saturating_add(CONTAINER_RESERVE);
    let mut pcm_bytes = 0_u64;
    let mut video = false;
    for source in sources.iter().filter(|source| source.asset_id == asset.id) {
        if source.media_kind == nw_domain::projects::TrackKind::Video {
            video = true;
            continue;
        }
        let Some(details) = asset.probe.stream_details.get(&source.stream_index) else {
            continue;
        };
        let number = |key: &str| {
            details[key]
                .as_u64()
                .or_else(|| details[key].as_str()?.parse().ok())
        };
        let (Some(rate @ 8000..=384000), Some(channels @ 1..=256)) =
            (number("sample_rate"), number("channels"))
        else {
            continue;
        };
        let duration = declared_relative_stream_window(asset, source.stream_index)?
            .map(|window| window.end.checked_sub(window.start))
            .transpose()?
            .or(asset.probe.container_duration);
        let Some(duration) = duration.filter(|value| *value > nw_domain::time::Rational::ZERO)
        else {
            continue;
        };
        let numerator = i128::from(duration.numerator()) * i128::from(rate);
        let denominator = i128::from(duration.denominator());
        let samples = (numerator + denominator - 1) / denominator;
        let bytes = samples * i128::from(channels) * 2;
        pcm_bytes = pcm_bytes.saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX));
    }
    if pcm_bytes.saturating_add(CONTAINER_RESERVE) >= execution::MAX_OUTPUT_BYTES {
        return Err(DomainError::new(
            "SCRATCH_EXHAUSTED",
            "Selected audio staging exceeds its per-source byte cap",
        ));
    }
    let estimate = if video {
        baseline.saturating_add(pcm_bytes)
    } else {
        baseline.max(pcm_bytes.saturating_add(CONTAINER_RESERVE))
    };
    Ok(estimate.min(execution::MAX_OUTPUT_BYTES))
}

#[cfg(test)]
pub(in crate::runtime) fn exercise_mixed_pcm_budget() {
    exercise_original_capture_retry();
    let rate = 48_000;
    let duration = nw_domain::time::Rational::new(1200, 1).unwrap();
    let mut asset = Asset {
        source_object: None,
        display_name: "AAC budget fixture".into(),
        id: "budget-asset".into(),
        creator: "budget-owner".into(),
        identity: nw_domain::records::FileIdentity {
            path: String::new(),
            bytes: "1048576".into(),
            sha256: "a".repeat(64),
        },
        probe: nw_domain::records::MediaProbe {
            probe_timeout: None,
            streams: Vec::new(),
            stream_details: [(1, json!({"sample_rate":rate.to_string(),"channels":1}))].into(),
            format: "mov".into(),
            container_duration: Some(duration),
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: String::new(),
        },
    };
    let source = BoundSource {
        asset_id: asset.id.clone(),
        asset_row_sha256: "b".repeat(64),
        content_sha256: asset.identity.sha256.clone(),
        probe_sha256: "c".repeat(64),
        stream_index: 1,
        media_kind: nw_domain::projects::TrackKind::Audio,
        codec: "aac".into(),
        time_base: nw_domain::time::Rational::new(1, rate).unwrap(),
        asset_origin: nw_domain::time::Rational::ZERO,
        stream_start: nw_domain::time::Rational::ZERO,
    };
    assert_eq!(
        mixed_input_bytes(&asset, std::slice::from_ref(&source)).unwrap(),
        1200 * 48_000 * 2 + 32 * 1024 * 1024
    );
    asset.probe.container_duration = None;
    assert_eq!(
        mixed_input_bytes(&asset, &[source]).unwrap(),
        1024 * 1024 * 24 + 32 * 1024 * 1024
    );
}

#[cfg(test)]
fn exercise_original_capture_retry() {
    let mut retry_available = true;
    assert_eq!(capture_original(&mut retry_available, || Ok(1)).unwrap(), 1);
    assert!(retry_available);

    let mut calls = 0;
    let changed = capture_original::<()>(&mut retry_available, || {
        calls += 1;
        Err(DomainError::new("SOURCE_CHANGED", "First capture changed"))
    })
    .unwrap_err();
    assert_eq!(changed.code, "SOURCE_CHANGED");
    assert_eq!(calls, 1);
    assert!(retry_available);

    calls = 0;
    let recovered = capture_original(&mut retry_available, || {
        calls += 1;
        if calls == 1 {
            Err(DomainError::new("FILESYSTEM_ERROR", "First capture failed"))
        } else {
            Ok(2)
        }
    });
    assert_eq!(recovered.unwrap(), 2);
    assert_eq!(calls, 2);
    assert!(!retry_available);

    calls = 0;
    let next = capture_original::<()>(&mut retry_available, || {
        calls += 1;
        Err(DomainError::new("FILESYSTEM_ERROR", "Next original failed"))
    })
    .unwrap_err();
    assert_eq!(next.message, "Next original failed");
    assert_eq!(calls, 1);

    let mut retry_available = true;
    let mut failures = [
        DomainError::new("FILESYSTEM_ERROR", "First capture failed"),
        DomainError::new("FILESYSTEM_ERROR", "Second capture failed"),
    ]
    .into_iter();
    let failed =
        capture_original::<()>(&mut retry_available, || Err(failures.next().unwrap())).unwrap_err();
    assert_eq!(failed.code, "FILESYSTEM_ERROR");
    assert_eq!(failed.message, "Second capture failed");
    assert!(!retry_available);
    assert!(failures.next().is_none());
}
