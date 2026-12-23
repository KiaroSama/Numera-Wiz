//! Verify decoded scope pixels for a known three-band monitor frame.
use nw_domain::{preview, projects::hash, scopes::ScopeKind};
use nw_engine::Engine;
use serde_json::{Value, json};
use std::path::Path;
use tokio_util::sync::CancellationToken;

pub(crate) async fn exercise(engine: &Engine, scratch: &Path, token: &CancellationToken) -> Value {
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
    assert!(graphs.insert(measured.graph_sha256.clone()));
    let statistics_graph = measured.graph_sha256;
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
    let mut witnesses = Vec::new();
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
        assert!(graphs.insert(rendered.graph_sha256.clone()));
        let (width, height) = kind.dimensions();
        let sample = |x, y| rendered.rgba[4 * (y * width + x)];
        let pixels = match kind {
            ScopeKind::LumaHistogram => {
                // Limited-range BT.709 codes for black, white and full red are
                // 16, 235 and 63, within one code of integer conversion.
                let peaks = [16, 63, 235].map(|code| {
                    let peak = (code - 1..=code + 1)
                        .map(|x| sample(x, height - 16))
                        .max()
                        .unwrap();
                    assert!(peak > 100, "Missing histogram bin {code}");
                    peak
                });
                let empty = sample(128, height - 16);
                assert!(empty < 48);
                json!({"peaks": peaks, "empty": empty})
            }
            ScopeKind::LumaWaveform => {
                let bands = [(25, 16), (80, 235), (130, 63)].map(|(x, code)| {
                    let peak = (254 - code..=256 - code)
                        .map(|y| sample(x, y))
                        .max()
                        .unwrap();
                    let empty = sample(x, 128);
                    assert!(peak > 100, "Missing waveform near code {code}");
                    assert!(empty < 48);
                    json!({"peak": peak, "empty": empty})
                });
                json!(bands)
            }
            ScopeKind::RgbParade => {
                // Each panel has 80 columns after downsampling. Black plots
                // at the bottom, white at the top, and red reaches the top
                // only in the red panel.
                let channels = [0, 1, 2].map(|channel| {
                    let pixel = |x, y| rendered.rgba[4 * (y * width + channel * 80 + x) + channel];
                    let (primary, empty) = if channel == 0 { (0, 127) } else { (127, 0) };
                    let values = [
                        pixel(12, 127),
                        pixel(40, 0),
                        pixel(65, primary),
                        pixel(65, empty),
                        pixel(40, 64),
                    ];
                    assert!(values[..3].iter().all(|value| *value > 80));
                    assert!(values[3..].iter().all(|value| *value < 24));
                    values
                });
                json!(channels)
            }
            ScopeKind::ChromaVectorscope => {
                // Cr increases upward. Neutral and red start at (128,127)
                // and (102,15) before area reduction to the 192-pixel raster.
                let peaks = [(96, 95), (76, 11)].map(|(x, y)| {
                    let mut peak = 0;
                    for u in x - 2..=x + 2 {
                        for v in y - 2..=y + 2 {
                            peak = peak.max(sample(u, v));
                        }
                    }
                    assert!(peak > 48);
                    peak
                });
                let empty = sample(40, 40);
                assert!(empty < 48);
                assert!(sample(76, 180) < 48, "Unexpected vertical mirror");
                json!({"peaks": peaks, "empty": empty})
            }
        };
        witnesses.push(json!({"kind": kind, "width": width, "height": height,
            "graph_sha256": rendered.graph_sha256, "rgba_sha256": hash(&rendered.rgba), "pixels": pixels}));
    }
    json!({
        "input": {"monitor_rgba_sha256": hash(&bars), "width": preview::WIDTH,
            "height": preview::HEIGHT, "band_widths": [53, 53, 54]},
        "observed": {"statistics": measured, "statistics_graph_sha256": statistics_graph,
            "rasters": witnesses},
    })
}
