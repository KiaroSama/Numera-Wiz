//! Pure-Rust headless Chrome CDP E2E verifier for Numera Wiz embedded Web UI.
//! Launches the local server, verifies pairing and canvas rendering, and checks PNG output.

mod cdp;
mod png_check;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use cdp::CdpClient;

struct Config {
    mode: String,
    components_dir: PathBuf,
    port: u16,
    cdp_port: u16,
    screenshot_out: Option<PathBuf>,
    evidence_out: Option<PathBuf>,
}

fn parse_args(args: Vec<String>) -> Result<Config> {
    let mut mode = "ci-debug".to_owned();
    let mut components_dir: Option<PathBuf> = None;
    let mut port: u16 = 15780;
    let mut cdp_port: u16 = 9222;
    let mut screenshot_out: Option<PathBuf> = None;
    let mut evidence_out: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let next = |idx: usize| -> Result<&str> {
            args.get(idx + 1)
                .map(String::as_str)
                .with_context(|| format!("missing value for {flag}"))
        };
        match flag {
            "--mode" => {
                mode = next(i)?.to_owned();
                i += 2;
            }
            "--components-dir" => {
                components_dir = Some(PathBuf::from(next(i)?));
                i += 2;
            }
            "--port" => {
                port = next(i)?.parse().context("invalid --port")?;
                i += 2;
            }
            "--cdp-port" => {
                cdp_port = next(i)?.parse().context("invalid --cdp-port")?;
                i += 2;
            }
            "--screenshot-out" => {
                screenshot_out = Some(safe_output_path(next(i)?)?);
                i += 2;
            }
            "--evidence-out" => {
                evidence_out = Some(safe_output_path(next(i)?)?);
                i += 2;
            }
            other => bail!("Unknown browser-e2e argument: {other}"),
        }
    }
    ensure!(
        (1024..=65535).contains(&port) && (1024..=65535).contains(&cdp_port),
        "Ports must be in 1024..=65535"
    );
    let comp = components_dir.context("--components-dir is required")?;
    ensure!(
        comp.is_dir(),
        "components-dir is not a directory: {}",
        comp.display()
    );
    Ok(Config {
        mode,
        components_dir: comp.canonicalize()?,
        port,
        cdp_port,
        screenshot_out,
        evidence_out,
    })
}

fn safe_output_path(raw: &str) -> Result<PathBuf> {
    let path = PathBuf::from(raw);
    ensure!(
        !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)),
        "Output path must not contain '..': {raw}"
    );
    Ok(path)
}

fn resolve_app_binary(root: &Path, mode: &str) -> Result<PathBuf> {
    let candidates = match mode {
        "ci-debug" => vec![
            root.join("target/debug/Numera-Wiz"),
            root.join("target/debug/Numera-Wiz.exe"),
        ],
        "installed" => vec![root.join("bin/Numera-Wiz.exe"), root.join("bin/Numera-Wiz")],
        other => bail!("Unsupported mode: {other}"),
    };
    for p in candidates {
        if p.is_file() {
            return Ok(p);
        }
    }
    bail!("Numera-Wiz binary for mode='{mode}' not found")
}

fn find_chrome() -> Result<PathBuf> {
    let names = ["google-chrome", "chromium", "chromium-browser", "chrome"];
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in names {
                let candidate = dir.join(if cfg!(windows) {
                    format!("{name}.exe")
                } else {
                    name.to_owned()
                });
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    for win_path in [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    ] {
        let p = PathBuf::from(win_path);
        if p.is_file() {
            return Ok(p);
        }
    }
    bail!("No Chrome/Chromium executable found for browser E2E.")
}

fn read_chunked_body(stream: &mut TcpStream, initial: &[u8]) -> Result<Vec<u8>> {
    let mut buf = initial.to_vec();
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut scratch = [0u8; 4096];
    loop {
        while buf[pos..].windows(2).position(|w| w == b"\r\n").is_none() {
            let n = stream.read(&mut scratch)?;
            ensure!(n > 0, "truncated chunked HTTP response");
            buf.extend_from_slice(&scratch[..n]);
        }
        let line_end = pos
            + buf[pos..]
                .windows(2)
                .position(|w| w == b"\r\n")
                .context("missing chunk size terminator")?;
        let size_line = String::from_utf8_lossy(&buf[pos..line_end]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .with_context(|| format!("invalid chunk size '{size_hex}'"))?;
        pos = line_end + 2;
        if size == 0 {
            break;
        }
        let needed = pos + size + 2;
        while buf.len() < needed {
            let n = stream.read(&mut scratch)?;
            ensure!(n > 0, "truncated chunk payload");
            buf.extend_from_slice(&scratch[..n]);
        }
        out.extend_from_slice(&buf[pos..pos + size]);
        pos += size + 2;
    }
    Ok(out)
}

fn loopback_request(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    extra_headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<(u16, String, Vec<u8>)> {
    ensure!(
        (1024..=65535).contains(&port),
        "Invalid loopback port: {port}"
    );
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(payload) = body {
        req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes())?;
    if let Some(payload) = body
        && !payload.is_empty()
    {
        stream.write_all(payload)?;
    }

    let mut raw = Vec::new();
    let mut scratch = [0u8; 4096];
    let split = loop {
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        let n = stream.read(&mut scratch)?;
        ensure!(n > 0, "malformed HTTP response: missing header terminator");
        raw.extend_from_slice(&scratch[..n]);
        ensure!(
            raw.len() < 128 * 1024,
            "HTTP response headers exceeded 128 KiB"
        );
    };
    let header_str = String::from_utf8_lossy(&raw[..split]).into_owned();
    let initial_body = &raw[split + 4..];
    let status = header_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .context("missing HTTP status code")?;
    let content_type = header_str
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-type")
                .then(|| v.trim().to_owned())
        })
        .unwrap_or_default();
    let content_length = header_str.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case("content-length")
            .then(|| v.trim().parse::<usize>().ok())
            .flatten()
    });
    let is_chunked = header_str.lines().any(|l| {
        l.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        })
    });
    // Chrome's CDP HTTP server ignores `Connection: close`, so read exact framed length.
    let resp_body = if let Some(len) = content_length {
        let mut out = initial_body.to_vec();
        while out.len() < len {
            let need = (len - out.len()).min(scratch.len());
            let n = stream.read(&mut scratch[..need])?;
            ensure!(
                n > 0,
                "truncated HTTP body: got {} of {len} bytes",
                out.len()
            );
            out.extend_from_slice(&scratch[..n]);
        }
        out.truncate(len);
        out
    } else if is_chunked {
        read_chunked_body(&mut stream, initial_body)?
    } else {
        let mut out = initial_body.to_vec();
        stream.read_to_end(&mut out)?;
        out
    };
    Ok((status, content_type, resp_body))
}

fn wait_loopback_get(port: u16, path: &str, timeout: Duration) -> Result<(u16, String, Vec<u8>)> {
    let deadline = Instant::now() + timeout;
    let mut last_err = None;
    while Instant::now() < deadline {
        match loopback_request(port, "GET", path, None, &[], Duration::from_secs(3)) {
            Ok(resp) => return Ok(resp),
            Err(err) => {
                last_err = Some(err);
                std::thread::sleep(Duration::from_millis(350));
            }
        }
    }
    bail!(
        "Timed out waiting for http://127.0.0.1:{port}{path}: {:?}",
        last_err
    )
}

fn request_pairing_url(data_dir: &Path, public_port: u16) -> Result<String> {
    let owner_path = data_dir.join("runtime").join("owner.json");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !owner_path.is_file() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    ensure!(
        owner_path.is_file(),
        "Owner record runtime/owner.json did not appear"
    );
    let record: Value = serde_json::from_slice(&fs::read(&owner_path)?)?;
    let owner_port = record["port"].as_u64().context("missing owner port")? as u16;
    ensure!((1024..=65535).contains(&owner_port), "invalid owner port");
    let bearer = record["bearer"].as_str().unwrap_or("").trim();
    ensure!(!bearer.is_empty(), "Owner record bearer is empty");
    let auth = format!("Bearer {bearer}");
    let (status, _, body) = loopback_request(
        owner_port,
        "POST",
        "/internal/pair",
        Some(br#"{"profile":"browser"}"#),
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Duration::from_secs(5),
    )?;
    ensure!(
        status == 200,
        "POST /internal/pair failed with HTTP {status}"
    );
    let parsed: Value = serde_json::from_slice(&body)?;
    let url = parsed["url"].as_str().unwrap_or("").to_owned();
    let expected_prefix = format!("http://127.0.0.1:{public_port}/#pair=");
    ensure!(
        url.starts_with(&expected_prefix) && url.len() > expected_prefix.len(),
        "Owner /internal/pair returned an unexpected pairing URL shape"
    );
    Ok(url)
}

struct ChildGuard(Option<Child>);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn run(root: &Path, args: Vec<String>) -> Result<()> {
    let cfg = parse_args(args)?;
    let binary = resolve_app_binary(root, &cfg.mode)?;
    let chrome = find_chrome()?;
    let tmp = tempfile::Builder::new()
        .prefix("nw-browser-e2e-")
        .tempdir()?;
    let data_dir = nw_platform::security::private_directory(&tmp.path().join("owner-data"))?;
    let token_file = data_dir.join("session.token");

    let _server = ChildGuard(Some(
        Command::new(&binary)
            .args(["serve", "--data-dir"])
            .arg(&data_dir)
            .arg("--components-dir")
            .arg(&cfg.components_dir)
            .args(["--port", &cfg.port.to_string(), "--token-file"])
            .arg(&token_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("spawn Numera-Wiz serve")?,
    ));

    let (root_status, root_ct, root_html) =
        wait_loopback_get(cfg.port, "/", Duration::from_secs(25))?;
    ensure!(
        root_status == 200 && root_html.windows(10).any(|w| w == b"Numera Wiz"),
        "Unexpected root response: status={root_status} ct={root_ct}"
    );
    let (health_status, _, _) = wait_loopback_get(cfg.port, "/health", Duration::from_secs(10))?;

    let token = fs::read_to_string(&token_file)?.trim().to_owned();
    ensure!(!token.is_empty(), "Token file is empty");
    let auth = format!("Bearer {token}");
    let (session_status, _, session_body) = loopback_request(
        cfg.port,
        "POST",
        "/api/v1/session",
        Some(b"{}"),
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Duration::from_secs(5),
    )?;
    ensure!(
        session_status == 200 && !session_body.is_empty(),
        "Authenticated /api/v1/session failed: status={session_status}"
    );
    let (unauth_status, _, _) = loopback_request(
        cfg.port,
        "POST",
        "/api/v1/session",
        Some(b"{}"),
        &[("Content-Type", "application/json")],
        Duration::from_secs(3),
    )?;
    ensure!(
        matches!(unauth_status, 401 | 403),
        "Unauthenticated /api/v1/session was not rejected: status={unauth_status}"
    );

    let pair_url = request_pairing_url(&data_dir, cfg.port)?;
    let profile = tmp.path().join("chrome-profile");
    fs::create_dir_all(&profile)?;

    let _chrome = ChildGuard(Some(
        Command::new(&chrome)
            .args([
                "--headless=new",
                "--no-sandbox",
                "--disable-gpu-sandbox",
                "--disable-dev-shm-usage",
                "--use-gl=angle",
                "--use-angle=swiftshader",
                "--enable-unsafe-swiftshader",
                "--window-size=1280,800",
            ])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(format!("--remote-debugging-port={}", cfg.cdp_port))
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("spawn headless Chrome")?,
    ));

    let (_, _, targets_raw) =
        wait_loopback_get(cfg.cdp_port, "/json/list", Duration::from_secs(20))?;
    let targets: Value = serde_json::from_slice(&targets_raw)?;
    let ws_url = targets
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|t| t["type"].as_str() == Some("page"))
                .and_then(|t| t["webSocketDebuggerUrl"].as_str())
        })
        .context("No Chrome page target exposed by CDP")?
        .to_owned();

    let mut cdp = CdpClient::connect(&ws_url)?;
    cdp.call("Page.enable", json!({}))?;
    cdp.call("Runtime.enable", json!({}))?;
    cdp.call("Page.navigate", json!({ "url": pair_url }))?;

    let expr = "(() => { const c = document.querySelector('canvas'); const s = document.getElementById('boot-status'); const bootHidden = s ? Boolean(s.hidden) : true; const pairStripped = !location.href.includes('#pair='); if (!c) return JSON.stringify({exists:false,width:0,height:0,boot_hidden:bootHidden,pair_stripped:pairStripped}); const r = c.getBoundingClientRect(); return JSON.stringify({exists:true,width:Math.round(r.width),height:Math.round(r.height),boot_hidden:bootHidden,pair_stripped:pairStripped}); })()";
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut canvas_info = json!({
        "exists": false, "width": 0, "height": 0, "boot_hidden": false, "pair_stripped": false
    });
    while Instant::now() < deadline {
        let res = cdp.call(
            "Runtime.evaluate",
            json!({ "expression": expr, "returnByValue": true }),
        )?;
        let raw = res
            .pointer("/result/value")
            .and_then(Value::as_str)
            .unwrap_or("{}");
        canvas_info = serde_json::from_str(raw).unwrap_or(json!({}));
        if canvas_info["exists"].as_bool() == Some(true)
            && canvas_info["width"].as_u64().unwrap_or(0) > 100
            && canvas_info["height"].as_u64().unwrap_or(0) > 100
            && canvas_info["boot_hidden"].as_bool() == Some(true)
            && canvas_info["pair_stripped"].as_bool() == Some(true)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    ensure!(
        canvas_info["exists"].as_bool() == Some(true)
            && canvas_info["width"].as_u64().unwrap_or(0) > 100,
        "Studio canvas did not initialize: {canvas_info}"
    );
    ensure!(
        canvas_info["boot_hidden"].as_bool() == Some(true),
        "Paired bootstrap did not complete: {canvas_info}"
    );
    ensure!(
        canvas_info["pair_stripped"].as_bool() == Some(true),
        "One-use #pair= fragment was not stripped from address bar"
    );

    std::thread::sleep(Duration::from_secs(2));
    let shot = cdp.call("Page.captureScreenshot", json!({ "format": "png" }))?;
    let b64 = shot["data"].as_str().context("missing screenshot data")?;
    let png_bytes = STANDARD.decode(b64).context("decode screenshot base64")?;
    let (pw, ph, distinct) = png_check::sample_distinct_colors(&png_bytes, 64)?;
    ensure!(
        png_bytes.len() >= 4096,
        "Screenshot unexpectedly tiny/blank: {} bytes",
        png_bytes.len()
    );
    ensure!(
        distinct >= 4,
        "Screenshot appears blank/uniform: only {distinct} distinct RGB samples"
    );
    if let Some(shot_path) = &cfg.screenshot_out {
        if let Some(parent) = shot_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(shot_path, &png_bytes)?;
    }
    ensure!(
        cdp.exceptions.is_empty(),
        "Uncaught JS/WASM exceptions: {:?}",
        cdp.exceptions
    );

    let report = json!({
        "ok": true,
        "platform": std::env::consts::OS,
        "root_http_status": root_status,
        "root_content_type": root_ct,
        "health_http_status": health_status,
        "auth_session_status": session_status,
        "auth_session_non_empty": !session_body.is_empty(),
        "unauth_session_status": unauth_status,
        "unauth_session_rejected": matches!(unauth_status, 401 | 403),
        "paired_boot_status_hidden": true,
        "pair_fragment_stripped": true,
        "canvas": {
            "exists": true,
            "width": canvas_info["width"].as_u64().unwrap_or(0),
            "height": canvas_info["height"].as_u64().unwrap_or(0),
        },
        "screenshot_width": pw,
        "screenshot_height": ph,
        "screenshot_bytes": png_bytes.len(),
        "distinct_rgb_samples": distinct,
        "non_blank_canvas": true,
        "js_wasm_exceptions": 0,
    });
    let pretty = format!("{}\n", serde_json::to_string_pretty(&report)?);
    if let Some(ev_path) = &cfg.evidence_out {
        if let Some(parent) = ev_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(ev_path, &pretty)?;
    }
    print!("{pretty}");
    Ok(())
}
