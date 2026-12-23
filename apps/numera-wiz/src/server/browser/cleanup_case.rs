//! Drive file intake, plan review and the genuine Chrome OS Save As interaction.
mod parity;
use super::{
    cleanup_parity, media_fixture,
    project_journey::{REVIEW_CLEANUP_BUTTON, SELECTION_REPORT_BUTTON},
    test_harness::{Fixture, browser_click, driver},
};
use base64::Engine as _;
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Duration, Instant},
};

use tokio_util::sync::CancellationToken;

async fn browser_xdo(args: &[&str]) -> std::process::Output {
    tokio::time::timeout(
        Duration::from_secs(5),
        tokio::process::Command::new("/usr/bin/xdotool")
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("Browser OS input deadline")
    .expect("Browser OS input command")
}
async fn browser_input(args: &[&str]) {
    assert!(
        browser_xdo(args).await.status.success(),
        "Browser OS input failed"
    );
}
async fn browser_desktop_diagnostic(path: &std::path::Path) {
    use std::io::Read as _;
    let status = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::process::Command::new("/usr/bin/import")
            .args(["-window", "root"])
            .arg(path)
            .kill_on_drop(true)
            .status(),
    )
    .await
    .expect("Browser desktop capture deadline")
    .expect("Browser desktop capture");
    assert!(status.success());
    let mut png = Vec::new();
    std::fs::File::open(path)
        .unwrap()
        .take(256 * 1024 + 1)
        .read_to_end(&mut png)
        .unwrap();
    if png.len() <= 256 * 1024 {
        println!(
            "NW_BROWSER_DESKTOP_FAILURE_IMAGE:{}",
            base64::engine::general_purpose::STANDARD.encode(png)
        );
    }
    let windows = browser_xdo(&["search", "--onlyvisible", "--name", "."]).await;
    let mut titles = Vec::new();
    for id in String::from_utf8_lossy(&windows.stdout).lines().take(32) {
        if !id.bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let title = browser_xdo(&["getwindowname", id]).await;
        if title.status.success() {
            let title: String = String::from_utf8_lossy(&title.stdout)
                .chars()
                .filter(|c| !c.is_control())
                .take(256)
                .collect();
            titles.push(title);
        }
    }
    // This isolated display contains only the test browser and OS dialog.
    println!("NW_BROWSER_VISIBLE_TITLES:{}", json!(titles));
}

pub(super) async fn run(
    fixture: &Fixture,
    client: &reqwest::Client,
    base: &str,
    route: &str,
    directory: &Path,
    media: &media_fixture::Media,
    headful: bool,
) -> (u32, u32) {
    driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/goog/cdp/execute"),
        json!({"cmd":"Page.setInterceptFileChooserDialog","params":{"enabled":true}}),
    )
    .await;
    // Center of the Choose media button in the 1440 × 861 Vazirmatn layout.
    let (choose_media_x, choose_media_y) = (322, 116);
    driver(client,base,reqwest::Method::POST,&format!("{route}/actions"),json!({"actions":[{"type":"pointer","id":"mouse","parameters":{"pointerType":"mouse"},"actions":[{"type":"pointerMove","duration":0,"origin":"viewport","x":choose_media_x,"y":choose_media_y},{"type":"pause","duration":150},{"type":"pointerDown","button":0},{"type":"pause","duration":150},{"type":"pointerUp","button":0}]}]})).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let after_click = driver(
        client,
        base,
        reqwest::Method::GET,
        &format!("{route}/screenshot"),
        Value::Null,
    )
    .await;
    std::fs::write(
        directory.join("file-chooser-workspace.png"),
        base64::engine::general_purpose::STANDARD
            .decode(after_click.as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    let start = Instant::now();
    let input = loop {
        let response = client
            .post(format!("{base}{route}/element"))
            .json(&json!({"using":"css selector","value":"#media-file-input"}))
            .send()
            .await
            .unwrap();
        if response.status().is_success() {
            let result: Value = response.json().await.unwrap();
            break result["value"]["element-6066-11e4-a52e-4f735466cecf"]
                .as_str()
                .unwrap()
                .to_owned();
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "Shared choose-media control did not create its file input"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/element/{input}/value"),
        json!({"text":media.source.to_str().unwrap()}),
    )
    .await;
    let start = Instant::now();
    let asset = loop {
        let assets = fixture
            .owner
            .service
            .store
            .list::<nw_domain::records::Asset>("asset/", 128)
            .unwrap();
        if let Some(asset) = assets.into_iter().next() {
            break asset;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "Actual UI file selection did not complete upload and canonical registration"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(
        asset.creator,
        fixture
            .owner
            .service
            .profile_context("browser")
            .unwrap()
            .principal
    );
    assert_eq!(
        std::fs::read(&asset.identity.path).unwrap(),
        std::fs::read(&media.source).unwrap()
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    let screenshot = driver(
        client,
        base,
        reqwest::Method::GET,
        &format!("{route}/screenshot"),
        Value::Null,
    )
    .await;
    std::fs::write(
        directory.join("loaded-workspace.png"),
        base64::engine::general_purpose::STANDARD
            .decode(screenshot.as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    driver(client, base, reqwest::Method::POST, &format!("{route}/goog/cdp/execute"), json!({
        "cmd":"Network.enable",
        "params":{"maxTotalBufferSize":1048576,"maxResourceBufferSize":262144,"maxPostDataSize":16384}
    })).await;
    let (report_x, report_y) = SELECTION_REPORT_BUTTON;
    browser_click(client, base, route, report_x, report_y).await;
    let started = Instant::now();
    let mut report_request = None::<String>;
    let mut report_correlation = None::<String>;
    let mut report_response_polls = 0usize;
    let mut report_cancelled_event = false;
    let mut completed_requests = std::collections::VecDeque::new();
    let mut last_report_input = Instant::now();
    let mut report_input_attempts = 1;
    let report_response = loop {
        // Inspect actual Chrome network events in memory. Never retain
        // raw headers, cookies, pairing proof or unrelated request bodies.
        let events = driver(
            client,
            base,
            reqwest::Method::POST,
            &format!("{route}/se/log"),
            json!({"type":"performance"}),
        )
        .await;
        for entry in events.as_array().unwrap() {
            let Ok(event) = serde_json::from_str::<Value>(entry["message"].as_str().unwrap())
            else {
                continue;
            };
            let message = &event["message"];
            let params = &message["params"];
            if message["method"] == "Network.requestWillBeSent"
                && let Some(post) = params["request"]["postData"].as_str()
                && let Ok(request) = nw_domain::commands::decode_json(post.as_bytes())
                && request["command"]["id"] == "streams.clean.report"
            {
                assert_ne!(request["request_id"], "local");
                report_correlation = Some(request["request_id"].as_str().unwrap().to_owned());
                report_request = Some(params["requestId"].as_str().unwrap().to_owned());
            }
            if message["method"] == "Network.loadingFailed"
                && params["requestId"].as_str() == report_request.as_deref()
                && params["canceled"] == true
            {
                report_cancelled_event = true;
            }
            if message["method"] == "Network.loadingFinished"
                && let Some(id) = params["requestId"].as_str()
            {
                completed_requests.push_back(id.to_owned());
                if completed_requests.len() > 64 {
                    completed_requests.pop_front();
                }
            }
        }
        if let Some(correlation) = &report_correlation {
            report_response_polls += 1;
            let mut responses = fixture.observed_reports.lock().await;
            if let Some(index) = responses
                .iter()
                .position(|value| &value.request_id == correlation)
            {
                let observed = responses.remove(index).unwrap();
                assert_eq!(observed.status, 200);
                assert_eq!(
                    observed.response["request_id"].as_str(),
                    Some(correlation.as_str())
                );
                break observed.response;
            }
        }
        if started.elapsed() >= Duration::from_secs(15) {
            let png = driver(
                client,
                base,
                reqwest::Method::GET,
                &format!("{route}/screenshot"),
                Value::Null,
            )
            .await;
            let png = png.as_str().unwrap();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(png)
                .unwrap();
            std::fs::write(directory.join("selection-report-input-timeout.png"), &bytes).unwrap();
            if bytes.len() <= 256 * 1024 {
                println!("NW_BROWSER_FAILURE_IMAGE:{png}");
            }
            panic!(
                "Actual browser Selection report response deadline; request_seen={}, pointer_attempts={}, retained_finished_ids={}, response_polls={}, cancelled_event={}",
                report_request.is_some(),
                report_input_attempts,
                completed_requests.len(),
                report_response_polls,
                report_cancelled_event
            );
        }
        // Registration is durable before the form's final async details/
        // output-suggestion reply. Retry only this nonmutating pointer
        // action while no report request is observed; UI guards remain.
        if report_request.is_none() && last_report_input.elapsed() >= Duration::from_secs(1) {
            browser_click(client, base, route, report_x, report_y).await;
            last_report_input = Instant::now();
            report_input_attempts += 1;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(report_response["ok"], true, "{report_response}");
    assert_eq!(report_response["result"]["resolved_files"], 1);
    assert_eq!(
        report_response["result"]["files"][0]["selected_original_indices"],
        json!([0, 1, 2])
    );
    std::fs::write(directory.join("selection-report.json"), serde_json::to_vec_pretty(&json!({
        "actual_ui_response":report_response,
        "scope":"Actual Chrome Selection report mouse input, observed request correlation and bounded canonical HTTP response forwarded unchanged by test-only middleware; no direct handler or mocked UI response"
    })).unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let report_png = driver(
        client,
        base,
        reqwest::Method::GET,
        &format!("{route}/screenshot"),
        Value::Null,
    )
    .await;
    let report_png = report_png.as_str().unwrap();
    let report_bytes = base64::engine::general_purpose::STANDARD
        .decode(report_png)
        .unwrap();
    std::fs::write(directory.join("selection-report.png"), &report_bytes).unwrap();
    if report_bytes.len() <= 256 * 1024 {
        println!("NW_BROWSER_SELECTION_IMAGE:{report_png}");
    }
    driver(client,base,reqwest::Method::POST,&format!("{route}/actions"),json!({"actions":[{"type":"key","id":"keyboard","actions":[{"type":"keyDown","value":"\u{E00C}"},{"type":"keyUp","value":"\u{E00C}"}]}]})).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let store = &fixture.owner.service.store;
    assert!(
        store
            .list::<nw_domain::records::Plan>("plan/", 1)
            .unwrap()
            .is_empty(),
        "Selection report must not create a cleanup plan"
    );
    let fresh_evidence = headful.then(|| tempfile::tempdir_in(directory).unwrap());
    let parity = if let Some(stage) = &fresh_evidence {
        Some(parity::Case::begin(fixture, client, base, route, stage.path()).await)
    } else {
        None
    };
    let (review_x, review_y) = REVIEW_CLEANUP_BUTTON;
    browser_click(client, base, route, review_x, review_y).await;
    let start = Instant::now();
    loop {
        if !store
            .list::<nw_domain::records::Plan>("plan/", 128)
            .unwrap()
            .is_empty()
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "Shared review control did not create its frozen plan"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let screenshot = driver(
        client,
        base,
        reqwest::Method::GET,
        &format!("{route}/screenshot"),
        Value::Null,
    )
    .await;
    std::fs::write(
        directory.join("reviewed-workspace.png"),
        base64::engine::general_purpose::STANDARD
            .decode(screenshot.as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    let reviewed = match parity {
        Some(case) => Some(case.compare(&asset).await),
        None => None,
    };
    driver(client,base,reqwest::Method::POST,&format!("{route}/actions"),json!({"actions":[{"type":"key","id":"keyboard","actions":[{"type":"keyDown","value":"\u{E009}"},{"type":"keyDown","value":"\u{E007}"},{"type":"pause","duration":150},{"type":"keyUp","value":"\u{E007}"},{"type":"keyUp","value":"\u{E009}"}]}]})).await;
    let start = Instant::now();
    let job = loop {
        let jobs = fixture
            .owner
            .service
            .store
            .list::<nw_domain::records::Job>("job/", 128)
            .unwrap();
        if let Some(job) = jobs.into_iter().next()
            && job.state.terminal()
        {
            break job;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "Shared Run control did not produce an observed terminal job"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(job.state, nw_domain::records::JobState::Succeeded);
    let submitted = match reviewed {
        Some(reviewed) => Some(reviewed.submitted(&job).await),
        None => None,
    };
    let artifact = job
        .artifact
        .as_ref()
        .expect("A verified published artifact is required");
    assert_eq!(job.plan.source.id, asset.id);
    cleanup_parity::assert_copy(
        media,
        &job.plan.resolution,
        &job.plan.source.identity.sha256,
        Path::new(&artifact.path),
        &artifact.sha256,
        &artifact.bytes,
    );
    std::fs::write(directory.join("media-output.json"),serde_json::to_vec_pretty(&json!({"job_id":job.id,"plan_hash":job.plan.hash,"state":job.state,"artifact":artifact,"verification":job.verification,"oracle":"Full independent source/output byte equality after actual shared UI file selection, review and Run"})).unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let screenshot = driver(
        client,
        base,
        reqwest::Method::GET,
        &format!("{route}/screenshot"),
        Value::Null,
    )
    .await;
    std::fs::write(
        directory.join("completed-workspace.png"),
        base64::engine::general_purpose::STANDARD
            .decode(screenshot.as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    if headful {
        // Release file-input interception: the save path must use the genuine OS picker.
        driver(
            client,
            base,
            reqwest::Method::POST,
            &format!("{route}/goog/cdp/execute"),
            json!({"cmd":"Page.setInterceptFileChooserDialog","params":{"enabled":false}}),
        )
        .await;
        driver(client,base,reqwest::Method::POST,&format!("{route}/actions"),json!({"actions":[{"type":"pointer","id":"mouse","parameters":{"pointerType":"mouse"},"actions":[{"type":"pointerMove","duration":150,"origin":"viewport","x":533,"y":850},{"type":"pointerDown","button":0},{"type":"pause","duration":150},{"type":"pointerUp","button":0}]}]})).await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        let manifest_png = driver(
            client,
            base,
            reqwest::Method::GET,
            &format!("{route}/screenshot"),
            Value::Null,
        )
        .await;
        let manifest_png = manifest_png.as_str().unwrap();
        let manifest_bytes = base64::engine::general_purpose::STANDARD
            .decode(manifest_png)
            .unwrap();
        std::fs::write(
            directory.join("browser-output-details.png"),
            &manifest_bytes,
        )
        .unwrap();
        if manifest_bytes.len() <= 256 * 1024 {
            println!("NW_BROWSER_MANIFEST_IMAGE:{manifest_png}");
        }
        // Center of Save verified copy after the manifest has painted.
        driver(client,base,reqwest::Method::POST,&format!("{route}/actions"),
            json!({"actions":[{"type":"pointer","id":"mouse","parameters":{"pointerType":"mouse"},"actions":[{"type":"pointerMove","duration":150,"origin":"viewport","x":100,"y":406},{"type":"pointerDown","button":0},{"type":"pause","duration":150},{"type":"pointerUp","button":0}]}]})).await;
        let started = Instant::now();
        let dialog = loop {
            let found = browser_xdo(&[
                "search",
                "--onlyvisible",
                "--name",
                "^([Ss]ave|[Ff]ile|[Cc]hoose|Warning: this site can see edits you make)",
            ])
            .await;
            if found.status.success() {
                let found = String::from_utf8(found.stdout).unwrap();
                if let Some(window) = found.lines().last() {
                    break window.to_owned();
                }
            }
            if started.elapsed() >= Duration::from_secs(12) {
                let png = driver(
                    client,
                    base,
                    reqwest::Method::GET,
                    &format!("{route}/screenshot"),
                    Value::Null,
                )
                .await;
                let png = png.as_str().unwrap();
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(png)
                    .unwrap();
                std::fs::write(directory.join("browser-save-picker-timeout.png"), &bytes).unwrap();
                if bytes.len() <= 256 * 1024 {
                    println!("NW_BROWSER_SAVE_FAILURE_IMAGE:{png}");
                }
                browser_desktop_diagnostic(
                    &directory.join("browser-save-picker-desktop-timeout.png"),
                )
                .await;
                panic!("Actual browser Save control did not open its real OS file picker");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let stage = fresh_evidence.as_ref().unwrap();
        let saved_path = stage.path().join("browser-client-saved-copy.mkv");
        assert!(
            !saved_path.exists(),
            "Browser Save As qualification requires a fresh destination"
        );
        let status = tokio::process::Command::new("/usr/bin/import")
            .args(["-window", &dialog])
            .arg(directory.join("browser-save-picker.png"))
            .status()
            .await
            .unwrap();
        assert!(status.success());
        browser_input(&["windowactivate", "--sync", &dialog]).await;
        browser_input(&["key", "--clearmodifiers", "ctrl+l"]).await;
        browser_input(&["key", "--clearmodifiers", "ctrl+a"]).await;
        browser_input(&[
            "type",
            "--clearmodifiers",
            "--delay",
            "1",
            saved_path.to_str().unwrap(),
        ])
        .await;
        browser_input(&["key", "--clearmodifiers", "Return"]).await;
        tokio::time::sleep(Duration::from_millis(250)).await;
        if browser_xdo(&[
            "search",
            "--onlyvisible",
            "--name",
            "^([Ss]ave|[Ff]ile|[Cc]hoose|Warning: this site can see edits you make)",
        ])
        .await
        .status
        .success()
        {
            browser_input(&["key", "--clearmodifiers", "alt+s"]).await;
        }
        let started = Instant::now();
        loop {
            if saved_path.exists()
                && let Ok(saved) =
                    nw_platform::files::identity(&saved_path, &CancellationToken::new())
                && saved.sha256 == artifact.sha256
                && saved.bytes == artifact.bytes
            {
                break;
            }
            if started.elapsed() >= Duration::from_secs(20) {
                let png = driver(
                    client,
                    base,
                    reqwest::Method::GET,
                    &format!("{route}/screenshot"),
                    Value::Null,
                )
                .await;
                let png = png.as_str().unwrap();
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(png)
                    .unwrap();
                std::fs::write(directory.join("browser-save-timeout.png"), &bytes).unwrap();
                if bytes.len() <= 256 * 1024 {
                    println!("NW_BROWSER_SAVE_FAILURE_IMAGE:{png}");
                }
                browser_desktop_diagnostic(&directory.join("browser-save-desktop-timeout.png"))
                    .await;
                panic!(
                    "Actual browser picker/stream/close did not produce the selected verified bytes"
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(
            std::fs::read(&saved_path).unwrap(),
            std::fs::read(&media.source).unwrap()
        );
        assert_eq!(
            fixture
                .owner
                .service
                .store
                .list::<nw_domain::records::Job>("job/", 128)
                .unwrap()
                .len(),
            1
        );
        if let Some(submitted) = &submitted {
            submitted.emit(&job, &saved_path);
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let png = driver(
            client,
            base,
            reqwest::Method::GET,
            &format!("{route}/screenshot"),
            Value::Null,
        )
        .await;
        let png = png.as_str().unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(png)
            .unwrap();
        std::fs::write(directory.join("browser-client-saved.png"), &bytes).unwrap();
        if bytes.len() <= 256 * 1024 {
            println!("NW_BROWSER_SAVE_IMAGE:{png}");
        }
        std::fs::write(directory.join("browser-client-save.json"), serde_json::to_vec_pretty(&json!({
            "artifact_id":format!("job-{}",job.id),"sha256":artifact.sha256,"bytes":artifact.bytes,
            "oracle":"Actual Output details and Save pointer input, genuine Chrome OS Save picker and independent saved/source byte equality",
            "producer_job_count":1,
            "not_qualified":["other browsers/platforms","native OS Save As picker","browser existing-file overwrite/crash guarantees"]
        })).unwrap()).unwrap();
        if let Some(submitted) = submitted {
            submitted.reconnect_completed(&job, &saved_path).await;
        }
        let verified = std::fs::read_dir(stage.path())
            .unwrap()
            .collect::<std::io::Result<Vec<_>>>()
            .unwrap();
        assert!(
            verified
                .iter()
                .all(|entry| entry.file_type().unwrap().is_file())
        );
        for entry in verified {
            std::fs::rename(entry.path(), directory.join(entry.file_name())).unwrap();
        }
    }
    (choose_media_x, choose_media_y)
}
