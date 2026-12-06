//! Verify the real Cleanup TextEdit captures the shortcut before Projects opens.

use super::{
    Driver, Key, Observation, PAGE, SOURCE_TABS_Y, TIMELINE_TOOLBAR_Y, ids,
    painted_gaps::painted_control, read,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const INPUT_ROW: [u32; 4] = [260, 105, 600, 165];
const PLAN_HEADER: [u32; 4] = [1112, 35, 1430, 196];
const WITNESS: &str = "Cleanup focus witness";
const CHORD_ACK: &str = "Finish editing the text field before using Cleanup shortcuts.";
const ACK_ROW: [u32; 4] = [260, 146, 1076, 195];
const JOBS_ROW: [u32; 4] = [0, 713, 175, 757];

async fn painted<D: Driver>(
    driver: &mut D,
    name: &str,
    label: &str,
    bounds: [u32; 4],
) -> (u32, u32) {
    let started = Instant::now();
    loop {
        if let Some(point) = painted_control(driver, name, &[label], bounds).await {
            return point;
        }
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "No unique painted Cleanup label {label:?} in {}",
            driver.screenshot_path(name).display()
        );
        tokio::time::sleep(Duration::from_millis(125)).await;
    }
}

pub(super) async fn verify<D: Driver>(driver: &mut D, jobs: &[String]) -> Value {
    // The plan panel's Destination label is rendered only after a review is applied.
    painted(
        driver,
        "cleanup-reviewed-before-focus",
        "Destination",
        PLAN_HEADER,
    )
    .await;
    let input = painted(driver, "cleanup-input-before-focus", "Input", INPUT_ROW).await;
    // The real TextEdit is the next widget in this painted horizontal row.
    let point = (input.0 + 52, input.1);
    driver.click(point.0, point.1).await;
    driver.replace(WITNESS).await;
    painted(driver, "cleanup-text-focused", WITNESS, INPUT_ROW).await;
    assert!(
        painted_control(
            driver,
            "cleanup-before-focused-chord",
            &[CHORD_ACK],
            ACK_ROW
        )
        .await
        .is_none(),
        "The keyboard acknowledgement must be fresh"
    );
    driver.mark().await;
    driver.key(Key::CtrlEnter).await;
    painted(driver, "text-focus-shortcut-blocked", CHORD_ACK, ACK_ROW).await;
    painted(
        driver,
        "cleanup-input-after-focused-chord",
        WITNESS,
        INPUT_ROW,
    )
    .await;
    painted(
        driver,
        "cleanup-reviewed-after-focus",
        "Destination",
        PLAN_HEADER,
    )
    .await;

    // The button uses the same UI request slot as Cleanup submission. Its
    // observed response is later than any earlier request from this chord.
    let refresh = painted(driver, "cleanup-jobs-barrier", "Refresh jobs", JOBS_ROW).await;
    driver.click(refresh.0, refresh.1).await;
    let barrier = driver.observed("jobs.list").await;
    let owner = settled(driver, "jobs.list", &barrier, jobs).await;
    json!({"checkpoint":"cleanup_input_focus", "pointer":point, "reviewed_plan_retained":true,
        "input_observation":"app_painted_focused_ctrl_enter_acknowledgement",
        "painted_focus":driver.screenshot_path("text-focus-shortcut-blocked").file_name().unwrap(),
        "owner":owner})
}

pub(super) async fn settled<D: Driver>(
    driver: &mut D,
    command: &str,
    barrier: &Observation,
    jobs: &[String],
) -> Value {
    assert_eq!(barrier.code, "OK", "Same-UI barrier {command}");
    driver.no_cleanup_submission(barrier).await;
    assert_eq!(
        ids(&read(driver, "jobs.list", json!({"limit":PAGE}), None).await),
        jobs
    );
    json!({"barrier":barrier.evidence(command), "canonical_jobs":jobs})
}

fn project_isolation<D: Driver>(driver: &D, checkpoint: &str, owner: Value) -> Value {
    json!({"checkpoint":checkpoint, "input_observation":"driver_sent_ctrl_enter",
        "screenshot":driver.screenshot_path(checkpoint).file_name().unwrap(), "owner":owner})
}

pub(super) async fn project_catalog_shortcut<D: Driver>(driver: &mut D) {
    // The heading is outside the name editor and does not activate a control.
    let heading = painted(driver, "projects-focus-away", "Projects", [2, 35, 270, 69]).await;
    driver.click(heading.0, heading.1).await;
    driver.mark().await;
    driver.key(Key::CtrlEnter).await;
    driver.screenshot("projects-cleanup-isolation").await;

    // Keep the chord watermark through a new acknowledged request on the same UI slot.
    let create = painted(
        driver,
        "projects-create-after-chord",
        "Create project",
        [395, 89, 530, 126],
    )
    .await;
    driver.click(create.0, create.1).await;
}

pub(super) async fn catalog_isolation<D: Driver>(
    driver: &mut D,
    created: &Observation,
    jobs: &[String],
) -> Value {
    let owner = settled(driver, "projects.create", created, jobs).await;
    project_isolation(driver, "projects-cleanup-isolation", owner)
}

pub(super) async fn source_picker_barrier<D: Driver>(
    driver: &mut D,
    shortcut_jobs: Option<&[String]>,
) -> Option<Value> {
    driver.click(318, TIMELINE_TOOLBAR_Y).await;
    driver.reveal_sources().await;
    driver.click(420, SOURCE_TABS_Y).await;
    if shortcut_jobs.is_none() {
        driver.mark().await;
    }
    driver.click(363, 200).await;
    let refreshed = driver.observed("assets.list").await;
    assert_eq!(refreshed.code, "OK");
    match shortcut_jobs {
        Some(jobs) => Some(settled(driver, "assets.list", &refreshed, jobs).await),
        None => None,
    }
}
