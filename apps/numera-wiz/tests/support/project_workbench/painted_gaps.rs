//! Sequence gap verification for actual X11 and Chrome pointer and keyboard input.
use super::{Driver, Graph, Key, Observation, PAGE, id, ids, read, summary};
use nw_domain::{
    projects::gap_navigation::{COMMAND, Direction, Neighbor},
    time::{Rational, TimeRange},
};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{Read, Seek, Write},
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 861;
pub(super) const SPARSE_TEXT: &str = "11";
// Block segmentation reads action labels even when a button has a focus border.
pub(super) const BLOCK_TEXT: &str = "6";
const TOOLBAR_SCALE: u32 = 2;
const TOOLBAR_CROP: Rect = Rect {
    left: 259,
    top: 116,
    right: 1076,
    bottom: 139,
};
const TOOLBAR: Rect = Rect {
    left: 259,
    top: 112,
    right: 1076,
    bottom: 138,
};
const CENTRAL: Rect = Rect {
    left: 259,
    top: 139,
    right: 1076,
    bottom: 711,
};
const SIDEBAR: Rect = Rect {
    left: 8,
    top: 405,
    right: 247,
    bottom: 705,
};
const STATUS: Rect = Rect {
    left: 0,
    top: 749,
    right: 540,
    bottom: HEIGHT,
};

pub(super) async fn verify<D: Driver>(driver: &mut D, graph: &Graph, viewport: &Value) {
    let later_start = fixture_boundary(graph, viewport);
    let committed_before = summary(driver, graph).await;
    let jobs_before = job_ids(driver).await;
    assert_eq!(jobs_before.len(), 3, "Original workbench producer count");

    let head_before = verify_head(driver, graph).await;
    let range_header = "Visible sequence range (exact seconds)";
    let range_pointer = click_label(driver, "gap-before-range", range_header, SPARSE_TEXT).await;
    let gap_header = "Gap navigation";
    let gap_pointer = click_label(driver, "gap-before-expansion", gap_header, SPARSE_TEXT).await;

    let zero = Rational::ZERO;
    let one = Rational::new(1, 1).unwrap();
    let two = Rational::new(2, 1).unwrap();
    let three = Rational::new(3, 1).unwrap();
    let first = TimeRange {
        start: one,
        end: two,
    };
    let second = TimeRange {
        start: three,
        end: later_start,
    };
    let mut actions = Vec::new();
    for (name, direction, from, expected) in [
        ("next-first", Direction::Next, zero, first),
        ("next-second", Direction::Next, one, second),
        ("previous", Direction::Previous, three, first),
    ] {
        let label = match direction {
            Direction::Next => "Next sequence gap",
            Direction::Previous => "Previous sequence gap",
        };
        let before = format!("gap-{name}-button");
        let after = format!("gap-{name}-playhead");
        driver.mark().await;
        let pointer = click_label(driver, &before, label, BLOCK_TEXT).await;
        let observed = verify_query(driver, graph, from, direction, expected, &after).await;
        actions.push(json!({
            "button":label, "pointer":pointer,
            "query":observed.evidence(COMMAND), "wire_neighbor":observed.navigated_gap,
            "expected_source_anchor":from, "expected_gap":expected, "painted_playhead":expected.start,
            "button_png":driver.screenshot_path(&before).file_name().unwrap(),
            "playhead_png":driver.screenshot_path(&after).file_name().unwrap()
        }));
    }
    let head_after = verify_head(driver, graph).await;
    assert_ne!(head_before, head_after, "Each catalog read must be fresh");
    let committed_after = summary(driver, graph).await;
    assert_eq!(
        committed_before["project_revision"],
        committed_after["project_revision"]
    );
    assert_eq!(committed_before["history"], committed_after["history"]);
    assert_eq!(job_ids(driver).await, jobs_before);
    driver.write("gap-navigation", &json!({
        "schema_version":1, "identity":driver.metadata(),"project":graph.project,
        "sequence":graph.sequence,"revision":graph.revision,"history":committed_after["history"],
        "project_unchanged":true, "producer_job_count_unchanged":jobs_before.len(),
        "current_head_catalog_snapshots":{"before":head_before,"after":head_after},
        "source_viewport_rows":viewport["items"],
        "range_header_pointer":range_pointer, "gap_header_pointer":gap_pointer,
        "actions":actions,
        "oracle":"Actual Linux window or Chrome clicks located from painted labels, correlated owner query, and each exact painted playhead. Browser additionally retains its canonical query result."
    }));

    let keyboard = verify_shortcuts(driver, graph, first, second).await;
    let head_after_shortcuts = verify_head(driver, graph).await;
    assert_ne!(head_after, head_after_shortcuts);
    let after_shortcuts = summary(driver, graph).await;
    assert_eq!(committed_after["history"], after_shortcuts["history"]);
    assert_eq!(job_ids(driver).await, jobs_before);
    driver.write("gap-navigation-keyboard", &json!({
        "schema_version":1, "identity":driver.metadata(), "project":graph.project,
        "sequence":graph.sequence, "revision":graph.revision, "history":after_shortcuts["history"],
        "keyboard":keyboard, "project_unchanged":true, "producer_job_count_unchanged":jobs_before.len(),
        "current_head_catalog_snapshots":{"before":head_after,"after":head_after_shortcuts},
    }));

    // Restore the lane geometry before the next trim gesture. An open range
    // panel places the Close gap command at the clip selection point.
    click_label(
        driver,
        "gap-before-range-restore",
        range_header,
        SPARSE_TEXT,
    )
    .await;
    let collapsed = Rect {
        left: 267,
        top: 158,
        right: 518,
        bottom: 247,
    };
    wait_for_label(
        driver,
        "gap-range-restored",
        "Captured range",
        collapsed,
        SPARSE_TEXT,
        Some(collapsed),
    )
    .await;
}

async fn verify_shortcuts<D: Driver>(
    driver: &mut D,
    graph: &Graph,
    first: TimeRange,
    second: TimeRange,
) -> Value {
    // The fixed hosted viewport has an empty central region below all three lanes.
    let focus_pointer = (945, 650);
    driver.click(focus_pointer.0, focus_pointer.1).await;
    let focus = "gap-shortcut-timeline-focused";
    wait_for_status(driver, focus, &playhead_label(first.start)).await;

    let mut actions = Vec::with_capacity(2);
    for (key, chord, capture, from, direction, expected) in [
        (
            Key::ShiftSemicolon,
            "Shift+Semicolon",
            "gap-shortcut-next",
            first.start,
            Direction::Next,
            second,
        ),
        (
            Key::CtrlShiftSemicolon,
            "Ctrl+Shift+Semicolon",
            "gap-shortcut-previous",
            second.start,
            Direction::Previous,
            first,
        ),
    ] {
        driver.mark().await;
        driver.key(key).await;
        let observed = verify_query(driver, graph, from, direction, expected, capture).await;
        actions.push(json!({
            "chord":chord, "query":observed.evidence(COMMAND),
            "wire_neighbor":observed.navigated_gap, "expected_source_anchor":from,
            "expected_gap":expected, "painted_playhead":expected.start,
            "playhead_png":driver.screenshot_path(capture).file_name().unwrap(),
        }));
    }
    json!({
        "timeline_focus_pointer":focus_pointer,
        "timeline_focus_png":driver.screenshot_path(focus).file_name().unwrap(),
        "actions":actions
    })
}

fn playhead_label(at: Rational) -> String {
    format!(
        "Playhead at {}/{} seconds.",
        at.numerator(),
        at.denominator()
    )
}

async fn verify_query<D: Driver>(
    driver: &mut D,
    graph: &Graph,
    from: Rational,
    direction: Direction,
    expected: TimeRange,
    capture: &str,
) -> Observation {
    let observed = driver.observed(COMMAND).await;
    assert_eq!(observed.code, "OK", "{capture}");
    assert!(observed.receipt.is_none(), "Gap seeking is a query");
    if driver.browser() {
        let result = observed
            .navigated_gap
            .as_ref()
            .expect("Chrome gap wire observation");
        assert_eq!(result.project_id.as_str(), graph.project);
        assert_browser_gap(result, graph, from, direction, expected);
    } else {
        assert!(observed.navigated_gap.is_none());
    }
    wait_for_status(driver, capture, &playhead_label(expected.start)).await;
    observed
}

fn fixture_boundary(graph: &Graph, viewport: &Value) -> Rational {
    assert_eq!(viewport["project_revision"], graph.revision);
    assert_eq!(viewport["count_accuracy"], "exact");
    assert!(viewport["next_cursor"].is_null());
    let rows = viewport["items"]
        .as_array()
        .expect("Complete three-track viewport");
    assert_eq!(rows.len(), 5, "The five existing workbench clips");
    let mut occupied: Vec<_> = rows
        .iter()
        .map(|row| {
            let at: Rational = serde_json::from_value(row["sequence_start"].clone()).unwrap();
            let duration: Rational = serde_json::from_value(row["duration"].clone()).unwrap();
            (at, at.checked_add(duration).unwrap())
        })
        .collect();
    occupied.sort_unstable();
    let zero = Rational::ZERO;
    let one = Rational::new(1, 1).unwrap();
    let two = Rational::new(2, 1).unwrap();
    let three = Rational::new(3, 1).unwrap();
    assert_eq!(&occupied[..3], &[(zero, one), (zero, one), (two, three)]);
    assert!(
        occupied[3].0 > three,
        "Visible later media bounds the second gap"
    );
    occupied[3].0
}

fn assert_browser_gap(
    result: &Neighbor,
    graph: &Graph,
    from: Rational,
    direction: Direction,
    gap: TimeRange,
) {
    assert_eq!(result.selection.sequence_id.as_str(), graph.sequence);
    assert_eq!(result.selection.revision.to_string(), graph.revision);
    assert_eq!(result.selection.at, from);
    assert_eq!(result.selection.direction, direction);
    assert!(result.selection.track_id.is_none());
    assert_eq!(result.gap, Some(gap));
}

pub(super) async fn verify_head<D: Driver>(driver: &mut D, graph: &Graph) -> String {
    let catalog = read(driver, "projects.list", json!({"limit":64}), None).await;
    assert_eq!(catalog["projection"], "projects.summary.v1");
    assert_eq!(catalog["count_accuracy"], "exact");
    assert!(catalog["next_cursor"].is_null());
    let rows = catalog["items"]
        .as_array()
        .expect("Current scoped project catalog");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], graph.project);
    assert_eq!(
        rows[0]["revision"], graph.revision,
        "Live project head changed"
    );
    id(&catalog["snapshot_id"])
}

async fn job_ids<D: Driver>(driver: &mut D) -> Vec<String> {
    ids(&read(driver, "jobs.list", json!({"limit":PAGE}), None).await)
}

pub(super) async fn toolbar_label<D: Driver>(
    driver: &mut D,
    name: &str,
    label: &str,
) -> (u32, u32) {
    wait_for_label(
        driver,
        name,
        label,
        TOOLBAR,
        SPARSE_TEXT,
        Some(TOOLBAR_CROP),
    )
    .await
    .center()
}

pub(super) async fn click_label<D: Driver>(
    driver: &mut D,
    name: &str,
    label: &str,
    segmentation: &str,
) -> (u32, u32) {
    let target = wait_for_label(driver, name, label, CENTRAL, segmentation, None)
        .await
        .center();
    driver.click(target.0, target.1).await;
    target
}

pub(super) async fn sidebar_label<D: Driver>(
    driver: &mut D,
    name: &str,
    label: &str,
    vertical: std::ops::RangeInclusive<u32>,
) -> (u32, u32) {
    let bounds = Rect {
        top: *vertical.start(),
        bottom: *vertical.end(),
        ..SIDEBAR
    };
    wait_for_label(driver, name, label, bounds, SPARSE_TEXT, Some(SIDEBAR))
        .await
        .center()
}

pub(super) async fn lane_source_label<D: Driver>(
    driver: &mut D,
    name: &str,
    label: &str,
    vertical: std::ops::Range<u32>,
) -> (u32, u32) {
    let crop = Rect {
        left: 265,
        top: vertical.start,
        right: 490,
        bottom: vertical.end,
    };
    wait_for_label(driver, name, label, crop, SPARSE_TEXT, Some(crop))
        .await
        .center()
}

pub(super) async fn inspector_label<D: Driver>(
    driver: &mut D,
    name: &str,
    label: &str,
    vertical: std::ops::Range<u32>,
    caption: Option<&str>,
) -> (u32, u32) {
    let crop = Rect {
        left: 1100,
        top: vertical.start,
        right: 1430,
        bottom: vertical.end,
    };
    let started = Instant::now();
    loop {
        driver.screenshot(name).await;
        let path = driver.screenshot_path(name);
        let words = picture_words(&path, SPARSE_TEXT, Some(crop)).await;
        if let Some(target) = unique_label(&words, crop, label, Some(crop))
            && caption.is_none_or(|text| unique_label(&words, crop, text, Some(crop)).is_some())
        {
            return target.center();
        }
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "No uniquely painted inspector control {label:?} with caption {caption:?} in {}",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(125)).await;
    }
}

pub(in super::super) async fn painted_control<D: Driver>(
    driver: &mut D,
    name: &str,
    labels: &[&str],
    bounds: [u32; 4],
) -> Option<(u32, u32)> {
    driver.screenshot(name).await;
    picture_control(&driver.screenshot_path(name), labels, bounds).await
}

pub(in super::super) async fn picture_control(
    path: &Path,
    labels: &[&str],
    bounds: [u32; 4],
) -> Option<(u32, u32)> {
    let [left, top, right, bottom] = bounds;
    assert!(left < right && right <= WIDTH && top < bottom && bottom <= HEIGHT);
    // Bound each resized tile by the existing 239×300 screenshot locator.
    const MAX_TILE_PIXELS: u32 = 239 * 300;
    const ROW_OVERLAP: u32 = 32;
    let tile_height = MAX_TILE_PIXELS / (right - left);
    assert!(tile_height > ROW_OVERLAP);
    let mut found: Option<Rect> = None;
    let mut tile_top = top;
    loop {
        let crop = Rect {
            left,
            top: tile_top,
            right,
            bottom: (tile_top + tile_height).min(bottom),
        };
        let words = picture_words(path, SPARSE_TEXT, Some(crop)).await;
        match label_match(&words, crop, labels, Some(crop)) {
            LabelMatch::Missing => {}
            LabelMatch::Unique(candidate) => {
                if let Some(previous) = found {
                    let (x, y) = candidate.center();
                    let (previous_x, previous_y) = previous.center();
                    if x.abs_diff(previous_x) > 3
                        || y.abs_diff(previous_y) > 3
                        || !candidate.overlaps(previous)
                    {
                        return None;
                    }
                } else {
                    found = Some(candidate);
                }
            }
            LabelMatch::Ambiguous => return None,
        }
        if crop.bottom == bottom {
            return found.map(Rect::center);
        }
        tile_top = crop.bottom - ROW_OVERLAP;
    }
}

async fn wait_for_status<D: Driver>(driver: &mut D, name: &str, label: &str) {
    wait_for_label(driver, name, label, STATUS, SPARSE_TEXT, None).await;
}

pub(super) async fn wait_for_catalog_ready<D: Driver>(driver: &mut D) {
    // The single-project catalog paints its retirement status below the one row.
    let started = Instant::now();
    while painted_control(
        driver,
        "catalog-retirement-acknowledged",
        &["Readable projects loaded."],
        [0, 168, 290, 260],
    )
    .await
    .is_none()
    {
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "The final catalog was not painted"
        );
        tokio::time::sleep(Duration::from_millis(125)).await;
    }
}

async fn wait_for_label<D: Driver>(
    driver: &mut D,
    name: &str,
    label: &str,
    bounds: Rect,
    segmentation: &str,
    crop: Option<Rect>,
) -> Rect {
    let started = Instant::now();
    loop {
        driver.screenshot(name).await;
        let path = driver.screenshot_path(name);
        let words = picture_words(&path, segmentation, crop).await;
        if let Some(hit) = unique_label(&words, bounds, label, crop) {
            return hit;
        }
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "No uniquely painted {label:?} in {}",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(125)).await;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rect {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}
impl Rect {
    fn center(self) -> (u32, u32) {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }

    fn encloses(self, other: Self) -> bool {
        self.left <= other.left
            && other.right <= self.right
            && self.top <= other.top
            && other.bottom <= self.bottom
    }

    fn overlaps(self, other: Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

struct Word<'a> {
    line: [&'a str; 4],
    bounds: Rect,
    text: &'a str,
}

fn unique_label(tsv: &str, bounds: Rect, label: &str, crop: Option<Rect>) -> Option<Rect> {
    match label_match(tsv, bounds, &[label], crop) {
        LabelMatch::Unique(hit) => Some(hit),
        _ => None,
    }
}

enum LabelMatch {
    Missing,
    Unique(Rect),
    Ambiguous,
}

fn label_match(tsv: &str, bounds: Rect, labels: &[&str], crop: Option<Rect>) -> LabelMatch {
    fn normalized(text: &str) -> &str {
        text.trim_matches(|ch: char| !ch.is_ascii_alphanumeric())
    }
    let alternatives = labels.iter().map(|label| {
        label
            .split_ascii_whitespace()
            .map(normalized)
            .collect::<Vec<_>>()
    });
    let words: Vec<_> = tsv
        .lines()
        .skip(1)
        .filter_map(|row| {
            let cols: Vec<_> = row.splitn(12, '\t').collect();
            if cols.len() != 12 || cols[0] != "5" {
                return None;
            }
            let left: u32 = cols[6].parse().ok()?;
            let top: u32 = cols[7].parse().ok()?;
            let width: u32 = cols[8].parse().ok()?;
            let height: u32 = cols[9].parse().ok()?;
            let right = left.checked_add(width)?;
            let bottom = top.checked_add(height)?;
            let word = match crop {
                Some(crop) => Rect {
                    left: crop.left.checked_add(left / TOOLBAR_SCALE)?,
                    top: crop.top.checked_add(top / TOOLBAR_SCALE)?,
                    right: crop.left.checked_add(right.div_ceil(TOOLBAR_SCALE))?,
                    bottom: crop.top.checked_add(bottom.div_ceil(TOOLBAR_SCALE))?,
                },
                None => Rect {
                    left,
                    top,
                    right,
                    bottom,
                },
            };
            let text = normalized(cols[11]);
            if text.is_empty() || !bounds.encloses(word) {
                return None;
            }
            Some(Word {
                line: [cols[1], cols[2], cols[3], cols[4]],
                bounds: word,
                text,
            })
        })
        .collect();
    let mut found = None;
    for tokens in alternatives {
        for matched in words.windows(tokens.len()).filter(|words| {
            words.iter().zip(&tokens).all(|(word, token)| {
                word.line == words[0].line && word.text.eq_ignore_ascii_case(token)
            }) && words
                .windows(2)
                .all(|pair| pair[1].bounds.left.saturating_sub(pair[0].bounds.right) <= 30)
        }) {
            let bounds = matched
                .iter()
                .map(|word| word.bounds)
                .reduce(Rect::union)
                .expect("A painted phrase contains words");
            if found.is_some_and(|previous| previous != bounds) {
                return LabelMatch::Ambiguous;
            }
            found = Some(bounds);
        }
    }
    found.map_or(LabelMatch::Missing, LabelMatch::Unique)
}

async fn enlarge_crop(file: File, crop: Rect) -> File {
    // Focus outlines can hide control text from full-frame segmentation.
    let geometry = format!(
        "{}x{}+{}+{}",
        crop.right - crop.left,
        crop.bottom - crop.top,
        crop.left,
        crop.top,
    );
    let scale = format!("{}%", TOOLBAR_SCALE * 100);
    let args = [
        "-limit", "thread", "1", "-limit", "memory", "32MiB", "-limit", "map", "0", "-limit",
        "disk", "0", "png:-", "-crop", &geometry, "+repage", "-resize", &scale, "png:-",
    ]
    .map(str::to_owned);
    const MAX_CROP_BYTES: usize = 256 * 1024;
    let result = nw_platform::process::run_readonly(
        Path::new("/usr/bin/convert"),
        &args,
        Duration::from_secs(4),
        MAX_CROP_BYTES,
        file,
        CancellationToken::new(),
    )
    .await
    .expect("Enlarge the bounded screenshot crop");
    assert_eq!(result.exit_code, Some(0), "Decode the painted controls");
    assert!((24..MAX_CROP_BYTES).contains(&result.stdout.len()));
    let mut image = tempfile::tempfile().unwrap();
    image.write_all(&result.stdout).unwrap();
    image.rewind().unwrap();
    image
}

async fn picture_words(path: &Path, segmentation: &str, crop: Option<Rect>) -> String {
    let mut file = File::open(path).expect("Open retained workbench screenshot");
    let metadata = file.metadata().expect("Inspect workbench screenshot");
    assert!(metadata.is_file() && (24..=8 * 1024 * 1024).contains(&metadata.len()));
    let mut png = [0; 24];
    file.read_exact(&mut png)
        .expect("Read workbench PNG header");
    assert_eq!(&png[..16], b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    assert_eq!(png[16..20], WIDTH.to_be_bytes());
    assert_eq!(png[20..24], HEIGHT.to_be_bytes());
    file.rewind().expect("Rewind bounded workbench PNG");
    let file = match crop {
        Some(crop) => enlarge_crop(file, crop).await,
        None => file,
    };
    // Set the OCR worker count after the owned runner clears inherited variables.
    let args = [
        "OMP_THREAD_LIMIT=1",
        "/usr/bin/tesseract",
        "stdin",
        "stdout",
        "-l",
        "eng",
        "--dpi",
        "300",
        "--psm",
        segmentation,
        "tsv",
    ]
    .map(str::to_owned);
    let result = nw_platform::process::run_readonly(
        Path::new("/usr/bin/env"),
        &args,
        Duration::from_secs(6),
        96 * 1024,
        file,
        CancellationToken::new(),
    )
    .await
    .expect("Run the hosted English screenshot locator");
    assert_eq!(result.exit_code, Some(0), "Hosted screenshot OCR failed");
    assert!(
        result.stdout.len() < 96 * 1024,
        "Truncated screenshot locator output"
    );
    String::from_utf8(result.stdout).expect("UTF-8 workbench OCR")
}
