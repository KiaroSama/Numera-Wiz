//! Observe both real timeline trim handles and their committed source-window changes.
use super::super::track_input::open_screenshot;
use super::*;
use nw_domain::{projects::Clip, time::Rational};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

const TRIM: &str = "clips.trim";
const LEFT: usize = 402;
const TOP: usize = 253;
const WIDTH: usize = 143;
const HEIGHT: usize = 18;
const GUIDE: &[u8] = &[255, 192, 92];
type Point = (u32, u32);

pub(super) async fn verify<D: Driver>(driver: &mut D, graph: &mut Graph, clip: &str, undo: Point) {
    let before = lanes_viewport(driver, graph).await;
    let original: Clip = serde_json::from_value(entity(driver, graph, clip).await).unwrap();
    assert_eq!(original.sequence_start, Rational::ZERO);
    assert_eq!(original.duration, Rational::new(1, 1).unwrap());
    assert!(original.link_group_id.is_none());
    let amount = Rational::new(6, 25).unwrap();
    let mut changes = Vec::new();
    for (heading, head) in [("head", true), ("tail", false)] {
        // This is the incumbent frozen fixture's real clip-body coordinate.
        activate(driver, 448, 262, "projects.list", 8).await;
        let capture = format!("track-lanes-trim-{heading}-handles");
        let [left, right] = paint(driver, &capture).await;

        // The guides are centered in nine-point handles within the one-second
        // clip. Measure its rendered width and move six of the 25 frame ticks.
        let width = right.0 - left.0 + 9;
        let step = (width * 6 + 12) / 25;
        assert!((15..=25).contains(&step));
        let from = if head { left } else { right };
        let to = (if head { from.0 + step } else { from.0 - step }, from.1);
        driver.mark().await;
        driver.drag(from, to).await;
        let action = driver.observed(TRIM).await;
        graph.accept(&action);
        driver.loaded(8).await;

        let mut expected = original.clone();
        expected.duration = expected.duration.checked_sub(amount).unwrap();
        if head {
            expected.sequence_start = expected.sequence_start.checked_add(amount).unwrap();
            expected.source_range.start = expected.source_range.start.checked_add(amount).unwrap();
        } else {
            expected.source_range.end = expected.source_range.end.checked_sub(amount).unwrap();
        }
        let current = entity(driver, graph, clip).await;
        let actual: Clip = serde_json::from_value(current.clone()).unwrap();
        assert_eq!(json!(actual), json!(expected));
        let updated = lanes_viewport(driver, graph).await;
        let mut expected_rows = before["items"].clone();
        let edited_row = expected_rows
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["id"] == clip)
            .unwrap();
        edited_row["sequence_start"] = json!(expected.sequence_start);
        edited_row["duration"] = json!(expected.duration);
        assert_eq!(
            updated["items"], expected_rows,
            "Only the independently captured clip geometry can change"
        );

        driver
            .screenshot(&format!("track-lanes-trim-{heading}-committed"))
            .await;
        let reverted = activate(driver, undo.0, undo.1, "history.undo", 8).await;
        graph.accept(&reverted);
        let restored: Clip = serde_json::from_value(entity(driver, graph, clip).await).unwrap();
        assert_eq!(json!(restored), json!(original));
        let restored_page = lanes_viewport(driver, graph).await;
        assert_eq!(restored_page["items"], before["items"]);
        changes.push(json!({
            "edge":heading,
            "from":from,
            "to":to,
            "painted_handles":driver.screenshot_path(&capture).file_name().unwrap(),
            "command":observed_edit(&action,TRIM),
            "expected_head_trim":if head { amount } else { Rational::ZERO },
            "expected_tail_trim":if head { Rational::ZERO } else { amount },
            "accepted_clip":current,
            "independent_viewport_after_trim":viewport_fact(&updated),
            "undo":observed_edit(&reverted,"history.undo"),
            "independent_viewport_after_undo":viewport_fact(&restored_page)
        }));
    }
    driver.write(
        "track-lanes-trim",
        &json!({
            "schema_version":1,"identity":driver.metadata(),"project":graph.project,
            "sequence":graph.sequence,"track":graph.solid_track,"clip":clip,
            "initial_viewport":viewport_fact(&before),"changes":changes,
            "oracle":"Real pointer drag on both painted trim handles. Exact rational source and timeline readback, unchanged neighbors and committed undo."
        }),
    );
}

async fn paint<D: Driver>(driver: &mut D, capture: &str) -> [Point; 2] {
    let crop = format!("{WIDTH}x{HEIGHT}+{LEFT}+{TOP}");
    let args = [
        "-limit", "thread", "1", "-limit", "memory", "32MiB", "-limit", "map", "0", "-limit",
        "disk", "0", "png:-", "-crop", &crop, "+repage", "-alpha", "off", "-depth", "8", "rgb:-",
    ]
    .map(str::to_owned);
    let png = driver.screenshot_path(capture);
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            driver.screenshot(capture).await;
            let decoded = nw_platform::process::run_readonly(
                Path::new("/usr/bin/convert"),
                &args,
                Duration::from_secs(5),
                WIDTH * HEIGHT * 3,
                open_screenshot(&png),
                CancellationToken::new(),
            )
            .await
            .unwrap();
            assert_eq!(decoded.exit_code, Some(0));
            assert_eq!(decoded.diagnostic_bytes, 0);
            assert_eq!(decoded.stdout.len(), WIDTH * HEIGHT * 3);
            if let Some(points) = centers(&decoded.stdout) {
                return points;
            }
            tokio::time::sleep(Duration::from_millis(125)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("No two painted trim guides in {}", png.display()))
}

fn centers(rgb: &[u8]) -> Option<[Point; 2]> {
    // Require the vertical color run of each real trim guide, not an isolated pixel.
    let eligible = |x: usize| {
        (0..HEIGHT)
            .filter(|y| {
                let offset = (y * WIDTH + x) * 3;
                &rgb[offset..offset + 3] == GUIDE
            })
            .count()
            >= 8
    };
    let mut groups = Vec::new();
    let mut start = None;
    for x in 0..=WIDTH {
        if x < WIDTH && eligible(x) {
            start.get_or_insert(x);
        } else if let Some(first) = start.take() {
            groups.push((
                (LEFT + (first + x - 1) / 2) as u32,
                (TOP + HEIGHT / 2) as u32,
            ));
        }
    }
    let guides: [Point; 2] = groups.try_into().ok()?;
    (60..=90)
        .contains(&(guides[1].0 - guides[0].0))
        .then_some(guides)
}
