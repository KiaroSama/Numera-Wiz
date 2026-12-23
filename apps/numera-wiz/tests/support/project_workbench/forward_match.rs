//! Observe a physical Match Frame click and the texture it paints in Chrome.
use super::{
    Driver, Graph, PAGE, activate, catalog_open, clip_at, entity, id, ids,
    painted_gaps::{BLOCK_TEXT, SPARSE_TEXT, click_label, verify_head},
    read, select_clip, select_track, summary,
    track_input::{HEIGHT, WIDTH, open_screenshot},
    viewport,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{
    preview::{self, Frame},
    projects::{
        frame_match::{COMMAND, Match},
        hash,
    },
    time::Rational,
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const PREVIEW_COMMAND: &str = "media.preview_frame";

pub(super) async fn verify<D: Driver>(
    driver: &mut D,
    graph: &Graph,
    name: &str,
    clip_id: &str,
    jobs: &[String],
) {
    // Restore the blank monitor and zero playhead through the retained session.
    activate(driver, 70, 95, "projects.list", 0).await;
    let reopen = driver.reopen().await;
    activate(driver, 358, 13, "projects.list", 0).await;
    catalog_open(driver, &graph.project, name, "match-frame-reopened-catalog").await;
    select_track(driver, 0, 1, 8, "match-frame-track").await;
    let page = viewport(driver, graph, &graph.source_track).await;
    assert_eq!(page["items"][0]["id"], clip_id);
    select_clip(driver, 0).await;

    let clip = entity(driver, graph, clip_id).await;
    clip_at(&clip, 0, 1, 0, 1);
    let binding = entity(driver, graph, &id(&clip["source_id"])).await;
    assert_eq!(binding["source_kind"], "registered");
    assert_eq!(binding["stream_index"], 0);
    let asset_id = id(&binding["asset_id"]);
    let sha256 = id(&binding["content_sha256"]);
    let asset = read(driver, "assets.inspect", json!({"id":asset_id}), None).await;
    assert_eq!(asset["display_name"], "a-registered.mkv");
    assert_eq!(asset["identity"]["sha256"], sha256);
    assert_eq!(asset["probe"]["streams"][0]["codec"], "ffv1");

    let head_before = verify_head(driver, graph).await;
    let before = summary(driver, graph).await;
    assert_eq!(
        ids(&read(driver, "jobs.list", json!({"limit":PAGE}), None).await),
        jobs
    );
    assert_eq!(jobs.len(), 3);

    let range = click_label(
        driver,
        "match-frame-before-range",
        "Visible sequence range (exact seconds)",
        SPARSE_TEXT,
    )
    .await;
    let control = "match-frame-before-click";
    driver.mark().await;
    let click = click_label(driver, control, "Match selected clip frame", BLOCK_TEXT).await;
    let match_query = driver.observed(COMMAND).await;
    let inspected = driver.observed("assets.inspect").await;
    let preview_query = driver.observed(PREVIEW_COMMAND).await;
    for read in [&match_query, &inspected, &preview_query] {
        assert_eq!(read.code, "OK");
        assert!(read.receipt.is_none());
        assert!(read.expected_revision.is_none());
    }
    assert_ne!(match_query.request_id, inspected.request_id);
    assert_ne!(match_query.request_id, preview_query.request_id);
    assert_ne!(inspected.request_id, preview_query.request_id);
    assert_eq!(
        inspected.inspected_asset.as_deref(),
        Some(asset_id.as_str())
    );
    let matched: Match = serde_json::from_value(match_query.matched_source_result.clone().unwrap())
        .expect("Actual paired Match Frame result");
    assert_eq!(matched.project_id.as_str(), graph.project);
    assert_eq!(matched.selection.sequence_id.as_str(), graph.sequence);
    assert_eq!(matched.selection.revision.to_string(), graph.revision);
    assert_eq!(matched.selection.clip_id.as_str(), clip_id);
    assert_eq!(matched.selection.at, Rational::ZERO);
    assert_eq!(matched.asset_id, asset_id);
    assert_eq!(matched.source_sha256, sha256);
    assert_eq!(matched.stream_index, 0);
    assert_eq!(matched.frame.frame_index, 0);
    assert_eq!(matched.frame.source_pts, Rational::ZERO);
    assert_eq!(matched.frame.time_base, Rational::new(1, 1000).unwrap());
    matched.frame.validate().unwrap();

    let frame: Frame = serde_json::from_value(preview_query.matched_source_result.clone().unwrap())
        .expect("Actual paired source preview result");
    assert_eq!(frame.asset_id, asset_id);
    assert_eq!(frame.source_sha256, sha256);
    assert_eq!(frame.stream_index, 0);
    assert_eq!(frame.frame, 0);
    assert_eq!(
        (frame.width, frame.height),
        (preview::WIDTH, preview::HEIGHT)
    );
    assert!(frame.native_nvdec.is_none());
    let rgba = STANDARD.decode(frame.rgba_base64).unwrap();
    assert_eq!(rgba.len(), preview::RGBA_BYTES);
    let samples = picture_samples(&rgba);
    let prior = screenshot_rgb(&driver.screenshot_path(control)).await;
    assert!(
        painted_origin(&prior, &samples).is_none(),
        "The frame is absent before the click"
    );
    let painted = "match-frame-source-monitor";
    let origin = wait_for_monitor(driver, painted, &samples).await;

    let head_after = verify_head(driver, graph).await;
    assert_ne!(head_before, head_after);
    let after = summary(driver, graph).await;
    assert_eq!(after["history"], before["history"]);
    assert_eq!(entity(driver, graph, clip_id).await, clip);
    assert_eq!(
        ids(&read(driver, "jobs.list", json!({"limit":PAGE}), None).await),
        jobs
    );
    driver.write(
        "forward-match-frame",
        &json!({
            "schema_version":1, "identity":driver.metadata(), "session_reopen":reopen,
            "range_header_pointer":range, "match_pointer":click, "match": matched,
            "requests":[match_query.evidence(COMMAND), inspected.evidence("assets.inspect"),
                preview_query.evidence(PREVIEW_COMMAND)],
            "source_frame":{"rgba_sha256":hash(&rgba), "size":[frame.width,frame.height],
                "painted_rgb_samples":samples.len(), "sample_tolerance":6, "monitor_origin":origin,
                "before_png":driver.screenshot_path(control).file_name().unwrap(),
                "after_png":driver.screenshot_path(painted).file_name().unwrap()},
            "catalog_snapshots":{"before":head_before,"after":head_after},
            "project_revision_unchanged":true, "edit_history_unchanged":true,
            "producer_job_count_unchanged":jobs.len(),
        }),
    );
}

type Sample = (usize, usize, [u8; 3]);

fn picture_samples(rgba: &[u8]) -> Vec<Sample> {
    let pixel = |x: usize, y: usize| {
        let index = (y * preview::WIDTH + x) * 4;
        &rgba[index..index + 4]
    };
    let mut samples = Vec::new();
    for y in (7..preview::HEIGHT - 4).step_by(7) {
        for x in (7..preview::WIDTH - 4).step_by(9) {
            let center = pixel(x, y);
            // Interior samples avoid interpolation at the edge of a decoded pixel.
            if center[3] == 255
                && [
                    pixel(x - 1, y),
                    pixel(x + 1, y),
                    pixel(x, y - 1),
                    pixel(x, y + 1),
                ]
                .into_iter()
                .all(|nearby| center.iter().zip(nearby).all(|(a, b)| a.abs_diff(*b) <= 3))
            {
                let color: [u8; 3] = center[..3].try_into().unwrap();
                samples.push((2 * x + 1, 2 * y + 1, color));
            }
        }
    }
    assert!(
        samples.len() >= 24,
        "The retained source must supply stable interior samples"
    );
    assert!(
        samples
            .iter()
            .map(|sample| sample.2)
            .collect::<BTreeSet<_>>()
            .len()
            >= 6,
        "The retained source must have a distinctive multicolor raster"
    );
    // Test distinctive colored pixels first when searching the frozen window.
    samples.sort_by_key(|sample| {
        std::cmp::Reverse(sample.2.iter().max().unwrap() - sample.2.iter().min().unwrap())
    });
    samples
}

fn painted_origin(rgb: &[u8], samples: &[Sample]) -> Option<(usize, usize)> {
    // The source window opens over the central workspace. Search its canvas area,
    // including scroll to the frame, within the retained 1440 × 861 capture.
    let width = WIDTH as usize;
    for top in 90..=HEIGHT as usize - 2 * preview::HEIGHT {
        for left in 250..=920 - 2 * preview::WIDTH {
            if samples.iter().all(|&(x, y, color)| {
                let at = ((top + y) * width + left + x) * 3;
                color
                    .iter()
                    .zip(&rgb[at..at + 3])
                    .all(|(a, b)| a.abs_diff(*b) <= 6)
            }) {
                return Some((left, top));
            }
        }
    }
    None
}

async fn wait_for_monitor<D: Driver>(
    driver: &mut D,
    name: &str,
    samples: &[Sample],
) -> (usize, usize) {
    let start = Instant::now();
    loop {
        driver.screenshot(name).await;
        let path = driver.screenshot_path(name);
        if let Some(origin) = painted_origin(&screenshot_rgb(&path).await, samples) {
            return origin;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "The matched source frame did not paint in {}",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(125)).await;
    }
}

async fn screenshot_rgb(path: &Path) -> Vec<u8> {
    let bytes = WIDTH as usize * HEIGHT as usize * 3;
    let result = nw_platform::process::run_readonly(
        Path::new("/usr/bin/convert"),
        &[
            "-limit", "thread", "1", "-limit", "memory", "32MiB", "-limit", "map", "0", "-limit",
            "disk", "0", "png:-", "-alpha", "off", "-depth", "8", "rgb:-",
        ]
        .map(str::to_owned),
        Duration::from_secs(5),
        bytes,
        open_screenshot(path),
        CancellationToken::new(),
    )
    .await
    .expect("Decode the bounded Match Frame PNG");
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.diagnostic_bytes, 0);
    assert_eq!(result.stdout.len(), bytes);
    result.stdout
}
