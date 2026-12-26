//! Keep the real Chrome process, same-source WebAssembly and browser leases owned.
use super::{
    batch_case, cleanup_case, cleanup_parity, discovery, folder_case, inventory_journey,
    preview_journey, project_journey,
    test_harness::{driver, fixture, pairing},
};
use crate::client::registry_fingerprint;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;

#[path = "mcp_accepted_cleanup.rs"]
mod mcp_accepted_cleanup;

pub(super) async fn run() {
    use base64::Engine as _;
    assert!(
        std::env::var_os("NW_FIXTURE_COMPONENTS").is_some(),
        "The actual UI media journey requires the matching CI-built fixture components"
    );
    use std::process::Stdio;
    let driver_path = std::path::PathBuf::from(
        std::env::var_os("NW_CHROMEDRIVER").expect("CI supplies its identified ChromeDriver"),
    );
    assert!(
        driver_path.is_absolute() && driver_path.is_file(),
        "ChromeDriver path must be an absolute existing file"
    );
    let expected_name = if cfg!(windows) {
        "chromedriver.exe"
    } else {
        "chromedriver"
    };
    let canonical = std::fs::canonicalize(&driver_path).expect("canonical ChromeDriver path");
    let driver_parent = canonical
        .parent()
        .expect("ChromeDriver must reside in a parent directory");
    let resolved = driver_parent.join(expected_name);
    assert_eq!(
        canonical, resolved,
        "Unexpected ChromeDriver executable name; expected {expected_name}"
    );
    let driver_dir = std::fs::read_dir(driver_parent)
        .expect("read ChromeDriver directory")
        .filter_map(Result::ok)
        .find(|entry| entry.file_name() == expected_name)
        .expect("expected ChromeDriver binary not found in directory");
    let selected = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = selected.local_addr().unwrap().port();
    drop(selected);
    let mut process = tokio::process::Command::new(expected_name)
        .current_dir(driver_dir.path().parent().expect("driver directory"))
        .env("PATH", driver_parent)
        .arg(format!("--port={port}"))
        .arg("--allowed-ips=127.0.0.1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let start = Instant::now();
    loop {
        if client.get(format!("{base}/status")).send().await.is_ok() {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "ChromeDriver did not start"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let headful = std::env::var_os("NW_BROWSER_SAVE").is_some();
    let mut window_manager = if headful {
        assert!(
            std::env::var_os("DISPLAY").is_some(),
            "Real browser file picking requires the hosted X display"
        );
        Some(
            tokio::process::Command::new("/usr/bin/openbox")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .unwrap(),
        )
    } else {
        None
    };
    let mut chrome_args = vec![
        "--no-sandbox",
        "--enable-unsafe-swiftshader",
        "--use-angle=swiftshader",
        "--window-size=1440,1000",
        "--force-device-scale-factor=1",
    ];
    if !headful {
        chrome_args.push("--headless=new");
    }
    let session=driver(&client,&base,reqwest::Method::POST,"/session",json!({"capabilities":{"alwaysMatch":{"browserName":"chrome","goog:loggingPrefs":{"performance":"ALL"},"goog:chromeOptions":{"args":chrome_args}}}})).await;
    let id = session["sessionId"].as_str().expect("WebDriver session id");
    let route = format!("/session/{id}");
    if headful {
        driver(&client,&base,reqwest::Method::POST,&format!("{route}/goog/cdp/execute"),
            json!({"cmd":"Emulation.setDeviceMetricsOverride","params":{"width":1440,"height":861,"deviceScaleFactor":1,"mobile":false}})).await;
    }
    let fixture = fixture().await;
    driver(
        &client,
        &base,
        reqwest::Method::POST,
        &format!("{route}/url"),
        json!({"url":pairing(&fixture).await}),
    )
    .await;
    let element = driver(
        &client,
        &base,
        reqwest::Method::POST,
        &format!("{route}/element"),
        json!({"using":"css selector","value":"#boot-status"}),
    )
    .await;
    let element = element["element-6066-11e4-a52e-4f735466cecf"]
        .as_str()
        .unwrap();
    let start = Instant::now();
    loop {
        let hidden = driver(
            &client,
            &base,
            reqwest::Method::GET,
            &format!("{route}/element/{element}/property/hidden"),
            Value::Null,
        )
        .await;
        if hidden == true {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "Shared WASM bootstrap did not finish under CSP/MIME enforcement"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let location = driver(
        &client,
        &base,
        reqwest::Method::GET,
        &format!("{route}/url"),
        Value::Null,
    )
    .await;
    assert!(
        !location.as_str().unwrap().contains("#pair="),
        "One-use proof must leave the address before WASM loads"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/browser-evidence");
    std::fs::create_dir_all(&directory).unwrap();
    let screenshot = driver(
        &client,
        &base,
        reqwest::Method::GET,
        &format!("{route}/screenshot"),
        Value::Null,
    )
    .await;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(screenshot.as_str().unwrap())
        .unwrap();
    std::fs::write(directory.join("shared-workspace.png"), bytes).unwrap();
    if headful {
        discovery::run(&fixture, &client, &base, &route, &directory).await;
    }
    let media = cleanup_parity::generate().await;
    {
        let choose_media = cleanup_case::run(
            &fixture, &client, &base, &route, &directory, &media, headful,
        )
        .await;
        batch_case::run(
            &fixture,
            &client,
            &base,
            &route,
            &directory,
            &media,
            choose_media,
        )
        .await;
        folder_case::run(&fixture, &client, &base, &route, &directory, &media).await;
        project_journey::run(&fixture, &client, &base, &route, &directory).await;
    }
    std::fs::write(directory.join("boot.json"),serde_json::to_vec_pretty(&json!({"schema_version":1,"source":crate::web_assets::UI_SOURCE,"registry":registry_fingerprint(),"os":std::env::consts::OS,"architecture":std::env::consts::ARCH,"runner_image":std::env::var("ImageVersion").ok(),"capabilities":session["capabilities"],"observed":"Same-source WASM startup, one-use pairing, fragment removal, actual UI file intake, frozen plan review and byte-verified published output under real CSP/MIME","not_qualified":["media playback","other browser families","native desktop interaction","full B7-J01"]})).unwrap()).unwrap();
    driver(
        &client,
        &base,
        reqwest::Method::POST,
        &format!("{route}/url"),
        json!({"url":"about:blank"}),
    )
    .await;
    let start = Instant::now();
    while !fixture.owner.leases.lock().await.is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Page teardown did not release its browser lease"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    preview_journey::run(&client, &base, &route, &directory).await;
    inventory_journey::run(&client, &base, &route, &media, &directory).await;
    driver(&client, &base, reqwest::Method::DELETE, &route, Value::Null).await;
    process.kill().await.unwrap();
    let _ = process.wait().await;
    if let Some(manager) = &mut window_manager {
        let _ = manager.kill().await;
        let _ = manager.wait().await;
    }
    if headful {
        mcp_accepted_cleanup::run(&media, &directory).await;
    }
}
