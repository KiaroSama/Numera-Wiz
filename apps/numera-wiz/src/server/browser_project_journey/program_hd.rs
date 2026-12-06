//! Verify Program raster selection through the real paired browser workspace.

use super::{BrowserProjects, driver, shared, shared::Driver as _};
use crate::server::browser::tests::{Fixture, pairing};
use nw_domain::preview::{
    MAX_SOURCE_SEGMENT_BYTES, MAX_SOURCE_SEGMENT_FRAGMENTS, PROGRAM_SEGMENT_COMMAND,
    ProgramSegment, ProgramSegmentInput,
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::time::{Instant, timeout};

const TOP_BAR: [u32; 4] = [295, 0, 430, 36];
const CATALOG: [u32; 4] = [0, 48, 630, 525];
const INSPECTOR: [u32; 4] = [1100, 45, 1430, 754];
const COMPACT: &[&str] = &["Compact 320 180", "Compact 320 x 180"];
const HD: &[&str] = &[
    "720p 1280 720",
    "720p 1280 x 720",
    "720 p 1280 720",
    "720 p 1280 x 720",
];
const PREPARE: &[&str] = &["Prepare timeline playback"];
const VIDEO: &str = "section[aria-label='Timeline preview'] video";

pub(in super::super) struct Expected<'a> {
    pub(in super::super) project: &'a str,
    pub(in super::super) selection: &'a Value,
    pub(in super::super) compact_sha256: &'a Value,
    pub(in super::super) compact_pixel: &'a Value,
    pub(in super::super) hd_sha256: &'a Value,
    pub(in super::super) detail_x: [usize; 8],
    pub(in super::super) detail_y: usize,
    pub(in super::super) has_detail: fn([u8; 8]) -> bool,
}

async fn open_fixture(browser: &mut BrowserProjects<'_>) {
    browser.fixture.observed_reports.lock().await.projects = true;
    browser.mark().await;
    driver(
        browser.client,
        browser.base,
        reqwest::Method::POST,
        &format!("{}/url", browser.route),
        json!({"url":pairing(browser.fixture).await}),
    )
    .await;
    browser.wait_for_workspace().await;

    let projects = painted(browser, "program-workspace", &["Projects"], TOP_BAR).await;
    browser.mark().await;
    press(browser, projects).await;
    assert_eq!(browser.observed("projects.list").await.code, "OK");
    let project = painted(
        browser,
        "program-project",
        &["Open Program detail verification"],
        CATALOG,
    )
    .await;
    browser.mark().await;
    press(browser, project).await;
    assert_eq!(browser.observed("projects.list").await.code, "OK");
    browser.loaded(8).await;
    let disclosure = painted(
        browser,
        "program-disclosure",
        &["Timeline frame"],
        INSPECTOR,
    )
    .await;
    press(browser, disclosure).await;
}

async fn painted(
    browser: &mut BrowserProjects<'_>,
    name: &str,
    labels: &[&str],
    bounds: [u32; 4],
) -> (u32, u32) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        browser.painted().await;
        if let Some(point) =
            shared::painted_gaps::painted_control(browser, name, labels, bounds).await
        {
            return point;
        }
        assert!(
            Instant::now() < deadline,
            "No unique painted Program control {labels:?}; inspect {name}.png"
        );
    }
}

async fn evaluate(
    browser: &BrowserProjects<'_>,
    asynchronous: bool,
    script: &str,
    args: Value,
) -> Value {
    let mode = if asynchronous { "async" } else { "sync" };
    driver(
        browser.client,
        browser.base,
        reqwest::Method::POST,
        &format!("{}/execute/{mode}", browser.route),
        json!({"script":script,"args":args}),
    )
    .await
}

async fn press(browser: &mut BrowserProjects<'_>, point: (u32, u32)) {
    assert_eq!(
        evaluate(
            browser,
            false,
            "return document.elementFromPoint(...arguments) instanceof HTMLCanvasElement;",
            json!([point.0, point.1])
        )
        .await,
        true,
        "The painted control is covered by another surface"
    );
    browser.click(point.0, point.1).await;
}

async fn wire(
    browser: &mut BrowserProjects<'_>,
    expected: &Expected<'_>,
    resolution: Option<&str>,
) -> (String, ProgramSegment) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let reply = loop {
        {
            let mut observed = browser.fixture.observed_reports.lock().await;
            observed.assert_project_evidence_complete();
            if let Some(index) = observed
                .iter()
                .position(|response| response.command_id == PROGRAM_SEGMENT_COMMAND)
            {
                assert_eq!(
                    observed
                        .iter()
                        .filter(|response| response.command_id == PROGRAM_SEGMENT_COMMAND)
                        .count(),
                    1
                );
                break observed.remove(index).unwrap();
            }
        }
        assert!(
            Instant::now() < deadline,
            "The physical Program button sent no canonical request"
        );
        browser.painted().await;
    };
    assert!(
        reply.succeeded(),
        "The physical Program request failed: {}",
        reply.response["error"]["code"]
    );
    assert!(!reply.request_id.is_empty() && !reply.request_id.starts_with(shared::OBSERVER_PREFIX));
    assert_eq!(reply.response["request_id"], reply.request_id);
    assert_eq!(reply.project_id.as_deref(), Some(expected.project));
    assert!(reply.expected_revision.is_none() && reply.response["receipt_id"].is_null());
    let params = reply
        .program_request
        .expect("The observer captured actual Program query parameters");
    let mut expected_params = expected.selection.clone();
    if let Some(value) = resolution {
        expected_params["resolution"] = json!(value);
    }
    assert_eq!(params, expected_params, "Actual Program selection changed");
    let requested: ProgramSegmentInput = serde_json::from_value(params).unwrap();
    let decoded: ProgramSegment = serde_json::from_value(reply.response["result"].clone()).unwrap();
    assert_eq!(decoded.project_id.as_str(), expected.project);
    assert_eq!(decoded.selection, requested);
    (reply.request_id, decoded)
}

const OBSERVE_APPENDS: &str = r#"
const [byteLimit, unitLimit] = arguments;
const mediaUrls = new Map();
const buffers = new WeakMap();
const create = URL.createObjectURL;
const revoke = URL.revokeObjectURL;
const add = MediaSource.prototype.addSourceBuffer;
const append = SourceBuffer.prototype.appendBuffer;
URL.createObjectURL = function(object) {
    const url = create.call(this, object);
    if (object instanceof MediaSource) mediaUrls.set(url, object);
    return url;
};
URL.revokeObjectURL = function(url) {
    const result = revoke.call(this, url);
    mediaUrls.delete(url);
    return result;
};
MediaSource.prototype.addSourceBuffer = function(...args) {
    const buffer = add.apply(this, args);
    const capture = {media: this, bytes: 0, parts: [], pending: null, invalid: false};
    buffers.set(buffer, capture);
    buffer.addEventListener('error', () => capture.invalid = true);
    buffer.addEventListener('abort', () => capture.invalid = true);
    buffer.addEventListener('updateend', () => {
        if (!capture.pending) {
            capture.invalid = true;
            return;
        }
        capture.bytes += capture.pending.length;
        capture.parts.push(capture.pending);
        capture.pending = null;
    });
    return buffer;
};
SourceBuffer.prototype.appendBuffer = function(data) {
    const capture = buffers.get(this);
    if (!capture) return append.call(this, data);
    const view = ArrayBuffer.isView(data)
        ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data);
    if (capture.invalid || capture.pending || !view.length || capture.parts.length >= unitLimit ||
        view.length > byteLimit - capture.bytes) throw new Error('Unexpected Program append extent');
    const snapshot = view.slice();
    const result = append.call(this, data);
    capture.pending = snapshot;
    return result;
};
window.__nwHostedProgramAppends = async function(video) {
    const media = mediaUrls.get(video.currentSrc);
    if (!media || media.readyState !== 'ended' || media.sourceBuffers.length !== 1) return null;
    const capture = buffers.get(media.sourceBuffers[0]);
    if (!capture || capture.media !== media || capture.pending || capture.invalid || !capture.bytes) return null;
    const stream = new Uint8Array(capture.bytes);
    let offset = 0;
    for (const part of capture.parts) {
        stream.set(part, offset);
        offset += part.length;
    }
    const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', stream));
    const sha256 = Array.from(hash, value => value.toString(16).padStart(2, '0')).join('');
    return {sha256, bytes: capture.bytes, units: capture.parts.length};
};
return true;
"#;

const READ_VIDEO: &str = r#"
const [selector, segment, raster, xs, y, compact, done] = arguments;
(async () => {
    const delivery = new URL(`/api/v1/previews/${segment}/mp4`, location.origin).href;
    const until = performance.now() + 4500;
    let video;
    let appended;
    for (;;) {
        const nodes = document.querySelectorAll(selector);
        if (nodes.length > 1) throw new Error('Multiple Program video nodes');
        video = nodes[0];
        if (video && !video.hidden && video.readyState >= 2 &&
            performance.getEntriesByName(delivery).some(entry => entry.initiatorType === 'fetch')) {
            appended = await window.__nwHostedProgramAppends(video);
            if (appended) break;
        }
        if (performance.now() >= until) throw new Error('Real Program delivery or raster did not settle');
        await new Promise(resolve => requestAnimationFrame(resolve));
    }
    if (video.videoWidth !== raster[0] || video.videoHeight !== raster[1]) throw new Error('Unexpected decoded Program raster');
    const attachedSource = video.currentSrc;
    const former = window.__nwHostedCompactProgram;
    if (!compact && (!former || former === video || former.isConnected || former.hasAttribute('src'))) {
        throw new Error('The old Compact video survived selection');
    }
    await new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('Program seek timed out')), 4500);
        video.addEventListener('seeked', () => { clearTimeout(timer); resolve(); }, {once: true});
        video.currentTime = 1.125;
    });
    if (!video.isConnected || video.hidden || video.currentSrc !== attachedSource ||
        video.getVideoPlaybackQuality().totalVideoFrames < 1) {
        throw new Error('No decoded picture in the connected Program preview');
    }
    const canvas = document.createElement('canvas');
    canvas.width = 1280;
    canvas.height = 720;
    const output = canvas.getContext('2d', {willReadFrequently:true});
    output.drawImage(video, 0, 0, 1280, 720);
    const detail = xs.map(x => output.getImageData(x,y,1,1).data[0]);
    let pixel = null;
    if (compact) {
        window.__nwHostedCompactProgram = video;
        canvas.width = video.videoWidth;
        canvas.height = video.videoHeight;
        output.drawImage(video, 0, 0);
        pixel = Array.from(output.getImageData(160,90,1,1).data);
    } else {
        delete window.__nwHostedCompactProgram;
    }
    done({ok:true,width:video.videoWidth,height:video.videoHeight,at:video.currentTime,
        decoded_frames:video.getVideoPlaybackQuality().totalVideoFrames,appended,detail,pixel,
        old_node_retired:!compact});
})().catch(error => done({ok:false,error:error.message}));
"#;

async fn actual_video(
    browser: &BrowserProjects<'_>,
    segment: &ProgramSegment,
    expected: &Expected<'_>,
    compact: bool,
) -> Value {
    let (raster, digest) = if compact {
        ([320, 180], expected.compact_sha256)
    } else {
        ([1280, 720], expected.hd_sha256)
    };
    assert_eq!(
        json!(segment.playback.sha256),
        *digest,
        "UI and direct/typed CLI playback bytes differ"
    );
    let readback = evaluate(
        browser,
        true,
        READ_VIDEO,
        json!([
            VIDEO,
            segment.playback.segment_id,
            raster,
            expected.detail_x,
            expected.detail_y,
            compact
        ]),
    )
    .await;
    assert_eq!(readback["ok"], true, "{readback}");
    assert_eq!(readback["width"], raster[0]);
    assert_eq!(readback["height"], raster[1]);
    assert_eq!(readback["at"], 1.125);
    assert_eq!(readback["appended"]["sha256"], segment.playback.sha256);
    assert_eq!(readback["appended"]["bytes"], segment.playback.bytes);
    assert_eq!(
        readback["appended"]["units"],
        segment.playback.fragments.len() + 1
    );
    if compact {
        assert_eq!(
            readback["pixel"], *expected.compact_pixel,
            "The painted Compact video lost the verified picture"
        );
    }
    let detail: [u8; 8] = serde_json::from_value(readback["detail"].clone()).unwrap();
    assert_eq!(
        (expected.has_detail)(detail),
        !compact,
        "Unexpected decoded stripe detail {detail:?}"
    );
    readback
}

async fn verify_playback(browser: &mut BrowserProjects<'_>, expected: &Expected<'_>) -> Value {
    open_fixture(browser).await;
    assert_eq!(
        evaluate(
            browser,
            false,
            OBSERVE_APPENDS,
            json!([MAX_SOURCE_SEGMENT_BYTES, MAX_SOURCE_SEGMENT_FRAGMENTS + 1]),
        )
        .await,
        true,
        "Could not observe the actual Program media appends"
    );
    let compact_control = painted(browser, "program-compact-initial", COMPACT, INSPECTOR).await;
    // Put the painted selector above the eventual lower-right video overlay.
    if compact_control.1 > 420 {
        browser
            .scroll_viewport(compact_control, (compact_control.1 - 370) as i32)
            .await;
    }
    painted(
        browser,
        "program-compact-selected",
        COMPACT,
        [1100, 45, 1430, 480],
    )
    .await;
    let start = painted(browser, "program-compact-prepare", PREPARE, INSPECTOR).await;
    browser.mark().await;
    press(browser, start).await;
    let (compact_request, compact) = wire(browser, expected, None).await;
    let compact_movie = actual_video(browser, &compact, expected, true).await;
    browser.screenshot("program-compact-decoded").await;

    let selector = painted(
        browser,
        "program-selector-before",
        COMPACT,
        [1100, 45, 1430, 480],
    )
    .await;
    press(browser, selector).await;
    let menu = [
        1100,
        selector.1.saturating_sub(104).max(45),
        1430,
        (selector.1 + 104).min(754),
    ];
    let hd_option = painted(browser, "program-selector-menu", HD, menu).await;
    press(browser, hd_option).await;
    let hd_selector = painted(browser, "program-hd-selected", HD, [1100, 45, 1430, 480]).await;
    assert_eq!(evaluate(browser, false, r#"
        const video = window.__nwHostedCompactProgram;
        return !!video && !video.isConnected && !video.hasAttribute('src') && !document.querySelector(arguments[0]);
    "#, json!([VIDEO])).await, true, "Compact was still attached after choosing 720p");
    let prepare_hd = painted(browser, "program-hd-prepare", PREPARE, INSPECTOR).await;
    browser.mark().await;
    press(browser, prepare_hd).await;
    let (hd_request, hd) = wire(browser, expected, Some("hd720p")).await;
    assert_ne!(compact_request, hd_request);
    assert_ne!(compact.playback.segment_id, hd.playback.segment_id);
    assert_eq!(compact.capture_sha256, hd.capture_sha256);
    let hd_movie = actual_video(browser, &hd, expected, false).await;
    browser.screenshot("program-hd-decoded").await;
    json!({"schema_version":1,"identity":browser.metadata(),"project":expected.project,
        "capture_sha256":hd.capture_sha256,"compact":{"request_id":compact_request,"selection":compact.selection,
        "sha256":compact.playback.sha256,"decode":compact_movie,"prepare_point":start},
        "hd":{"request_id":hd_request,"selection":hd.selection,"sha256":hd.playback.sha256,"decode":hd_movie,
        "selector_point":selector,"menu_point":hd_option,"selected_point":hd_selector,"prepare_point":prepare_hd}})
}

pub(in super::super) async fn verify(
    fixture: &Fixture,
    transport: (&reqwest::Client, &str, &str),
    directory: &Path,
    expected: Expected<'_>,
) {
    let (client, base, route) = transport;
    let original = fixture
        .owner
        .service
        .store
        .get("profile/browser")
        .unwrap()
        .unwrap();
    let mut browser = BrowserProjects {
        fixture,
        client,
        base,
        route,
        directory,
        watermark: 0,
        original,
    };
    let proof = timeout(
        Duration::from_secs(55),
        verify_playback(&mut browser, &expected),
    )
    .await
    .expect("The physical Program resolution fixture exceeded its deadline");
    browser.write("program-resolution", &proof);
    driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/url"),
        json!({"url":"about:blank"}),
    )
    .await;
    timeout(Duration::from_secs(10), async {
        loop {
            if fixture.owner.leases.lock().await.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("Closing the Program workspace did not release its browser lease");
    let mut observed = fixture.observed_reports.lock().await;
    observed.assert_project_evidence_complete();
    observed.projects = false;
    observed.clear();
}
