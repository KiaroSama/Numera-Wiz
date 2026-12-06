//! Verify the real Cleanup TextEdit captures the shortcut before Projects opens.

use super::{Driver, Key, PAGE, ids, painted_gaps::painted_control, read};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const INPUT_ROW: [u32; 4] = [260, 105, 600, 165];
const PLAN_HEADER: [u32; 4] = [1112, 35, 1430, 196];
const WITNESS: &str = "Cleanup focus witness";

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
    driver.mark().await;
    driver.key(Key::CtrlEnter).await;
    painted(driver, "text-focus-shortcut-blocked", WITNESS, INPUT_ROW).await;
    painted(
        driver,
        "cleanup-reviewed-after-focus",
        "Destination",
        PLAN_HEADER,
    )
    .await;
    assert_eq!(
        ids(&read(driver, "jobs.list", json!({"limit":PAGE}), None).await),
        jobs
    );
    driver.no_cleanup_submission().await;
    json!({"checkpoint":"cleanup_input_focus", "pointer":point,"reviewed_plan_retained":true,
        "canonical_jobs":jobs,"painted_focus":driver.screenshot_path("text-focus-shortcut-blocked").file_name().unwrap()})
}
