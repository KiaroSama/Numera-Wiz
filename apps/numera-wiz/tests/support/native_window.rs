//! X11 input, window evidence and read-only local owner queries.
#[path = "native_cleanup_parity.rs"]
pub(super) mod cleanup;
#[path = "native_discovery.rs"]
pub(super) mod discovery;
use nw_domain::commands::Request;
use serde_json::{Value, json};
use std::{
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};

pub(super) fn desktop_command(
    executable: &Path,
    root: &Path,
    components: Option<&Path>,
    stderr: std::fs::File,
) -> tokio::process::Command {
    let mut app = tokio::process::Command::new(executable);
    app.arg("--data-dir").arg(root);
    if let Some(directory) = components {
        app.arg("--components-dir").arg(directory);
    }
    app.env("LIBGL_ALWAYS_SOFTWARE", "1")
        .env("WINIT_X11_SCALE_FACTOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr)
        .kill_on_drop(true);
    app
}

pub(super) async fn xdo(args: &[&str]) -> std::process::Output {
    tokio::time::timeout(
        Duration::from_secs(5),
        tokio::process::Command::new("/usr/bin/xdotool")
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("X11 input deadline")
    .expect("X11 input command")
}
pub(super) async fn input(args: &[&str]) {
    assert!(
        xdo(args).await.status.success(),
        "X11 input operation failed"
    );
}
pub(super) async fn click(window: &str, x: &str, y: &str) {
    input(&["mousemove", "--window", window, x, y]).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    input(&["mousedown", "1"]).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    input(&["mouseup", "1"]).await;
}
pub(super) async fn screenshot(window: &str, path: &Path) {
    let status = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::process::Command::new("/usr/bin/import")
            .args(["-window", window])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(status.success(), "Native screenshot failed");
}

pub(super) async fn observe_opened_source(window: &str, path: &Path, display_name: &str) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            screenshot(window, path).await;
            // The center pane paints the selected source. The adjacent
            // catalog also lists the registered file before the Open action.
            if super::project_workbench::painted_gaps::picture_control(
                path,
                &[display_name],
                [263, 151, 418, 181],
            )
            .await
            .is_some()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(125)).await;
        }
    })
    .await
    .expect("Folder Open selected the registered source in the workspace");
}
pub(super) async fn query(root: &Path, id: &str) -> Option<Value> {
    query_params(root, id, json!({})).await
}
pub(super) async fn query_params(root: &Path, id: &str, params: Value) -> Option<Value> {
    let bytes =
        nw_platform::security::read_private(&root.join("runtime/owner.json"), 16384).ok()?;
    let record: Value = serde_json::from_slice(&bytes).ok()?;
    let port = record["port"].as_u64()?;
    let bearer = record["bearer"].as_str()?;
    let response = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?
        .post(format!("http://127.0.0.1:{port}/api/v1/commands"))
        .bearer_auth(bearer)
        .json(&Request::query(id, params))
        .send()
        .await
        .ok()?;
    let value: Value = response.json().await.ok()?;
    if value["ok"] == true {
        Some(value["result"].clone())
    } else {
        None
    }
}
pub(super) async fn ui_event(
    root: &Path,
    message: &str,
    command: Option<&str>,
    after: usize,
) -> Value {
    let started = Instant::now();
    loop {
        let log = std::fs::read_to_string(root.join("logs/owner.jsonl")).unwrap();
        if let Some(event) = log
            .lines()
            .skip(after)
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|event| {
                event["fields"]["message"] == message
                    && event["fields"]["request_id"] != "local"
                    && command.is_none_or(|id| {
                        event["fields"]["command"] == id && event["fields"]["ok"] == true
                    })
            })
        {
            return event;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "Actual native input did not complete {message} for {}",
            command.unwrap_or("the active native control")
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
pub(super) fn window_manager() -> tokio::process::Child {
    tokio::process::Command::new("/usr/bin/openbox")
        .arg("--sm-disable")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("Hosted X11 window manager")
}

pub(super) async fn first_window(app: &mut tokio::process::Child, start: Instant) -> String {
    loop {
        let output = xdo(&["search", "--onlyvisible", "--name", "^Numera Wiz$"]).await;
        let text = String::from_utf8(output.stdout).unwrap();
        if output.status.success()
            && let Some(window) = text.lines().next()
            && !window.is_empty()
            && window.bytes().all(|byte| byte.is_ascii_digit())
        {
            return window.to_owned();
        }
        if let Some(status) = app.try_wait().unwrap() {
            panic!("Native application exited before showing its workspace: {status}");
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "Native workspace did not open within the functional CI deadline; inspect retained startup timings"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
