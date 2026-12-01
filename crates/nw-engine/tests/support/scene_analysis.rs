//! Verify original source PTS for a known black-to-white cut.
use nw_domain::{projects::SourceSpan, scene_analysis::Input, time::Rational};
use nw_engine::Engine;
use nw_platform::{files::SourceStamp, process};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) async fn exercise(engine: &Engine, folder: &Path, token: &CancellationToken) -> Value {
    let path = folder.join("scene-cut.mkv");
    let mut args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:size=64x48:rate=4:d=1",
        "-f",
        "lavfi",
        "-i",
        "color=c=white:size=64x48:rate=4:d=1",
        "-filter_complex",
        "[0:v][1:v]concat=n=2:v=1:a=0",
        "-c:v",
        "ffv1",
    ]
    .map(str::to_owned)
    .to_vec();
    args.push(path.to_str().unwrap().into());
    process::run(
        Path::new(&engine.ffmpeg.path),
        &args,
        Duration::from_secs(15),
        4096,
        token.clone(),
    )
    .await
    .unwrap();
    let asset = engine
        .register(path, "fixture-owner".into(), token.clone())
        .await
        .unwrap();
    let input = |end| Input {
        asset_id: asset.id.clone(),
        stream_index: 0,
        range: SourceSpan {
            start: Rational::ZERO,
            end: Rational::new(end, 1).unwrap(),
        },
        threshold_milli_percent: 10_000,
    };
    let stamp = || SourceStamp::capture_resolved(Path::new(&asset.identity.path)).unwrap();
    let full = engine
        .discover_source_scenes(&asset, stamp(), input(2), token.clone())
        .await
        .unwrap();
    assert_eq!(full.scanned_frames, 8);
    assert_eq!(full.source_sha256, asset.identity.sha256);
    assert_eq!(full.ffmpeg_sha256, engine.ffmpeg.sha256);
    assert_eq!(full.time_base, Rational::new(1, 1000).unwrap());
    assert_eq!(full.candidates.len(), 1);
    assert_eq!(full.candidates[0].timestamp, Rational::new(1, 1).unwrap());
    assert_eq!(full.candidates[0].source_tick, "1000");
    assert!((80_000..90_000).contains(&full.candidates[0].score_milli_percent));
    let before = engine
        .discover_source_scenes(&asset, stamp(), input(1), token.clone())
        .await
        .unwrap();
    assert_eq!(before.scanned_frames, 4);
    assert!(before.candidates.is_empty());
    json!({
        "input": {
            "generator_args": &args[..args.len() - 1], "source_sha256": asset.identity.sha256,
            "stream_index": 0, "threshold_milli_percent": 10_000,
            "full_end_seconds": 2, "prefix_end_seconds": 1,
        },
        "observed": {
            "source_sha256": full.source_sha256, "ffmpeg_sha256": full.ffmpeg_sha256,
            "frames": full.scanned_frames, "time_base": full.time_base,
            "candidates": full.candidates, "prefix_frames": before.scanned_frames,
            "prefix_candidates": before.candidates,
        },
    })
}
