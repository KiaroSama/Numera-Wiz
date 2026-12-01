//! Verify decoded scope pixels for a known three-band monitor frame.
use nw_domain::{preview, projects::hash, scopes::ScopeKind};
use nw_engine::Engine;
use std::path::Path;
use tokio_util::sync::CancellationToken;

pub(crate) async fn exercise(engine: &Engine, scratch: &Path, token: &CancellationToken) {
    let bars: Vec<u8> = (0..preview::HEIGHT)
        .flat_map(|_| {
            (0..preview::WIDTH).flat_map(|x| match x {
                0..=52 => [0, 0, 0, 255],
                53..=105 => [255, 255, 255, 255],
                _ => [255, 0, 0, 255],
            })
        })
        .collect();
    let mut graphs = std::collections::BTreeSet::new();
    let measured = engine
        .monitor_signal_statistics(bars.clone(), scratch.into(), token.clone())
        .await
        .unwrap();
    assert_eq!(measured.monitor_rgba_sha256, hash(&bars));
    assert!(graphs.insert(measured.graph_sha256));
    let measured = measured.statistics;
    // The fixture has 53 columns of black, 53 of white and 54 of red.
    // Their expected limited-range BT.709 codes are Y=(16,235,63),
    // Cb=(128,128,102), and Cr=(128,128,240).
    for (levels, min, mean, max) in [
        (measured.y, 16, 104.40625, 235),
        (measured.cb, 102, 119.225, 128),
        (measured.cr, 128, 165.8, 240),
    ] {
        assert!(levels.min.abs_diff(min) <= 1, "{levels:?}");
        assert!(levels.max.abs_diff(max) <= 1, "{levels:?}");
        assert_eq!(levels.p10, levels.min);
        assert_eq!(levels.p90, levels.max);
        assert!((levels.mean - mean).abs() <= 1.0, "{levels:?}");
    }
    for kind in [
        ScopeKind::LumaHistogram,
        ScopeKind::LumaWaveform,
        ScopeKind::RgbParade,
        ScopeKind::ChromaVectorscope,
    ] {
        let rendered = engine
            .monitor_scope(bars.clone(), kind, scratch.into(), token.clone())
            .await
            .unwrap();
        assert_eq!(rendered.monitor_rgba_sha256, hash(&bars));
        assert_eq!(rendered.rgba.len(), kind.rgba_bytes());
        assert!(graphs.insert(rendered.graph_sha256));
        let (width, height) = kind.dimensions();
        let sample = |x, y| rendered.rgba[4 * (y * width + x)];
        match kind {
            ScopeKind::LumaHistogram => {
                // Limited-range BT.709 codes for black, white and full red are
                // 16, 235 and 63, within one code of integer conversion.
                for code in [16, 63, 235] {
                    assert!(
                        (code - 1..=code + 1).any(|x| sample(x, height - 16) > 100),
                        "Missing histogram bin {code}"
                    );
                }
                assert!(sample(128, height - 16) < 48);
            }
            ScopeKind::LumaWaveform => {
                for (x, code) in [(25, 16), (80, 235), (130, 63)] {
                    assert!(
                        (254 - code..=256 - code).any(|y| sample(x, y) > 100),
                        "Missing waveform near code {code}"
                    );
                    assert!(sample(x, 128) < 48);
                }
            }
            ScopeKind::RgbParade => {
                // Each panel has 80 columns after downsampling. Black plots
                // at the bottom, white at the top, and red reaches the top
                // only in the red panel.
                for channel in 0..3 {
                    let pixel = |x, y| rendered.rgba[4 * (y * width + channel * 80 + x) + channel];
                    assert!(pixel(12, 127) > 80);
                    assert!(pixel(40, 0) > 80);
                    let (primary, empty) = if channel == 0 { (0, 127) } else { (127, 0) };
                    assert!(pixel(65, primary) > 80);
                    assert!(pixel(65, empty) < 24);
                    assert!(pixel(40, 64) < 24);
                }
            }
            ScopeKind::ChromaVectorscope => {
                // Neutral chroma maps to 96,96. Red is close to Cb 102,
                // Cr 240 before area reduction from 256 to 192 pixels.
                for (x, y) in [(96, 96), (76, 180)] {
                    assert!((x - 2..=x + 2).any(|u| (y - 2..=y + 2).any(|v| sample(u, v) > 48)));
                }
                assert!(sample(40, 40) < 48);
            }
        }
    }
}
