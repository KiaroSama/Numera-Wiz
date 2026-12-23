//! Render actual registered inventory output in the hosted Chrome session.
use super::{
    media_fixture::Media,
    tests::{driver, fixture_with_components},
};
use axum::{Router, http::header, routing::get};
use base64::Engine as _;
use nw_domain::{
    commands::Request,
    projects::hash,
    records::{Asset, Job},
    reports::registered_inventory::{COMMAND, MAX_HTML_BYTES, Origin, Report},
};
use serde_json::{Value, json};
use std::{net::Ipv4Addr, path::Path, time::Duration};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const MARKUP: &str = "</dd><img src=x> متن & \"' café";
const POLICY: &str = "default-src 'none'; base-uri 'none'; form-action 'none'";
const INSPECT_DOCUMENT: &str = r#"
const titles = Array.from(document.querySelectorAll('dt'))
    .filter(field => field.textContent.toLowerCase() === 'title')
    .map(field => ({
        section: field.parentElement.previousElementSibling.textContent,
        text: field.nextElementSibling.textContent,
        children: field.nextElementSibling.childElementCount,
    }));
return {
    charset: document.characterSet,
    policy: document.querySelector('meta[http-equiv="Content-Security-Policy"]').content,
    active_elements: document.querySelectorAll('img,script,iframe,object,embed,link,base,form').length,
    resources: performance.getEntriesByType('resource').length,
    titles,
};
"#;
const PROBE_POLICY: &str = r#"
const done = arguments[0];
const expected = ['base-uri', 'form-action', 'img-src', 'script-src-elem'];
const observed = new Set();
const originalBase = document.baseURI;
function finish() {
    clearTimeout(deadline);
    done({ blocked: Array.from(observed).sort(), base_unchanged: document.baseURI === originalBase,
        inline_script_did_not_execute: window.__inventoryProbeRan !== true });
}
const deadline = setTimeout(finish, 2000);
addEventListener('securitypolicyviolation', event => {
    if (event.disposition === 'enforce') observed.add(event.effectiveDirective);
    if (expected.every(directive => observed.has(directive))) finish();
});
const image = new Image();
image.src = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';
document.body.append(image);
const script = document.createElement('script');
script.textContent = 'window.__inventoryProbeRan = true';
document.body.append(script);
const base = document.createElement('base');
base.href = new URL('/probe-base/', location.href).href;
document.head.append(base);
const form = document.createElement('form');
form.action = new URL('/probe-form', location.href).href;
document.body.append(form);
form.requestSubmit();
"#;

pub(super) async fn run(
    client: &reqwest::Client,
    base: &str,
    route: &str,
    media: &Media,
    evidence: &Path,
) {
    let source = media
        .directory
        .path()
        .join("browser-registered-inventory.mkv");
    let title = format!("title={MARKUP}");
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-i",
        media.source.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-c",
        "copy",
        "-metadata",
        &title,
        "-metadata:s:a:0",
        &title,
        source.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let cancellation = CancellationToken::new();
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &args,
        Duration::from_secs(15),
        4096,
        cancellation.clone(),
    )
    .await
    .unwrap();
    let source_identity = nw_platform::files::identity(&source, &cancellation).unwrap();

    // This owner is separate from the existing Chrome Save, batch and project fixtures.
    let fixture = fixture_with_components("NW_FIXTURE_COMPONENTS").await;
    let service = &fixture.owner.service;
    let owner = service.owner();
    let scope = service
        .dispatch(
            owner.clone(),
            Request::query("access.replay_scope.create", json!({})),
        )
        .await;
    assert!(scope.ok, "{:?}", scope.error);
    let mut registration = Request::query("assets.register", json!({"path":source}));
    registration.replay_scope = Some(
        scope.result.unwrap()["replay_scope"]
            .as_str()
            .unwrap()
            .into(),
    );
    registration.idempotency_key = Some("hosted-browser-registered-inventory".into());
    let registered = service.dispatch(owner.clone(), registration).await;
    assert!(registered.ok, "{:?}", registered.error);
    let asset: Asset = serde_json::from_value(registered.result.unwrap()).unwrap();
    assert_eq!(asset.identity.sha256, source_identity.sha256);
    assert_eq!(asset.probe.streams.len(), 2);
    assert!(asset.probe.global_tags.values().any(|tag| tag == MARKUP));
    assert!(
        asset.probe.streams[1]
            .tags
            .values()
            .any(|tag| tag == MARKUP)
    );

    let response = service
        .dispatch(owner, Request::query(COMMAND, json!({"asset_id":asset.id})))
        .await;
    assert!(response.ok, "{:?}", response.error);
    assert!(response.receipt_id.is_none());
    let report: Report = serde_json::from_value(response.result.unwrap()).unwrap();
    assert_eq!(report.asset_id, asset.id);
    assert_eq!(report.source_sha256, source_identity.sha256);
    assert!(matches!(report.origin, Origin::RegisteredProbe));
    assert!(!report.document.contains(source.to_str().unwrap()));
    assert!(report.document.len() <= MAX_HTML_BYTES);
    assert_eq!(report.document_sha256, hash(report.document.as_bytes()));
    std::fs::write(
        evidence.join("browser-registered-inventory.html"),
        &report.document,
    )
    .unwrap();

    // Use the returned document bytes and let Chrome enforce the document's own policy.
    let document = report.document.clone();
    let router = Router::new().route(
        "/inventory.html",
        get(move || {
            let document = document.clone();
            async move { ([(header::CONTENT_TYPE, "text/html")], document) }
        }),
    );
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let url = format!("http://{}/inventory.html", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/url"),
        json!({"url":url}),
    )
    .await;
    let dom = driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/execute/sync"),
        json!({"script":INSPECT_DOCUMENT,"args":[]}),
    )
    .await;
    assert_eq!(
        dom,
        json!({
            "charset":"UTF-8","policy":POLICY,"active_elements":0,"resources":0,
            "titles":[
                {"section":"Container tags","text":MARKUP,"children":0},
                {"section":"Original stream 1","text":MARKUP,"children":0},
            ],
        })
    );
    let image = driver(
        client,
        base,
        reqwest::Method::GET,
        &format!("{route}/screenshot"),
        Value::Null,
    )
    .await;
    let image = base64::engine::general_purpose::STANDARD
        .decode(image.as_str().unwrap())
        .unwrap();
    let enforced = driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/execute/async"),
        json!({"script":PROBE_POLICY,"args":[]}),
    )
    .await;
    assert_eq!(
        enforced,
        json!({
            "blocked":["base-uri","form-action","img-src","script-src-elem"],
            "base_unchanged":true,"inline_script_did_not_execute":true,
        })
    );
    server.abort();
    let _ = server.await;
    assert_eq!(service.store.list::<Asset>("asset/", 2).unwrap().len(), 1);
    assert!(service.store.list::<Job>("job/", 1).unwrap().is_empty());

    std::fs::write(evidence.join("browser-registered-inventory.png"), &image).unwrap();
    std::fs::write(
        evidence.join("browser-registered-inventory.json"),
        serde_json::to_vec_pretty(&json!({
            "source":crate::web_assets::UI_SOURCE,"command":COMMAND,"asset_id":report.asset_id,
            "source_sha256":report.source_sha256,"document_sha256":report.document_sha256,
            "document_bytes":report.document.len(),"screenshot_sha256":hash(&image),
            "assets":1,"producer_jobs":0,"dom":dom,"policy_enforcement":enforced,
            "scope":"Canonical owner report rendered as HTML in actual Chrome",
        }))
        .unwrap(),
    )
    .unwrap();
}
