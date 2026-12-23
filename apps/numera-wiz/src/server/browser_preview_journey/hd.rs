//! Exercise the explicit Program raster with real Chrome, typed CLI, and native decoding.
use super::super::tests::Fixture;
use super::{CHROME_SEGMENT, ProjectRef, Request, driver, native_decode, project_edit, t};
use nw_service::Context;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) const CHROME_CONTINUOUS: &str = r#"
const [bearer, input, observation, finish] = arguments;
const {positions, detail_x, detail_y} = typeof observation === 'number'
    ? {positions: [observation]} : observation;
function waiting(video, name, start) {
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(name + ' deadline')), 4500);
        video.addEventListener(name, () => { clearTimeout(timer); resolve(); }, {once: true});
        video.addEventListener('error', () => { clearTimeout(timer); reject(new Error('video decode')); }, {once: true});
        start();
    });
}
(async () => {
    const response = await fetch('/api/v1/previews/program', {
        method: 'POST', redirect: 'error',
        headers: {'Authorization': `Bearer ${bearer}`, 'Content-Type': 'application/json'},
        body: JSON.stringify(input)
    });
    if (!response.ok || response.headers.get('Cache-Control') !== 'no-store') throw new Error('Program stream unavailable');
    const bytes = await response.blob();
    if (bytes.size < 1 || bytes.size > 2 * 1024 * 1024) throw new Error('Unexpected sample extent');
    const url = URL.createObjectURL(bytes);
    const video = document.createElement('video');
    video.muted = true;
    document.body.append(video);
    try {
        await waiting(video, 'loadeddata', () => video.src = url);
        const canvas = document.createElement('canvas');
        canvas.width = video.videoWidth;
        canvas.height = video.videoHeight;
        const image = canvas.getContext('2d', {willReadFrequently: true});
        const samples = [];
        for (const position of positions) {
            await waiting(video, 'seeked', () => video.currentTime = position);
            image.drawImage(video, 0, 0);
            const pixel = Array.from(image.getImageData(canvas.width / 2, canvas.height / 2, 1, 1).data);
            const detail = detail_x?.map(x => image.getImageData(x, detail_y, 1, 1).data[0]);
            samples.push({at: video.currentTime, pixel, detail});
        }
        finish({ok: true, duration: video.duration, at: video.currentTime,
            width: video.videoWidth, height: video.videoHeight, pixel: samples[samples.length - 1].pixel, samples});
    } finally {
        video.removeAttribute('src');
        video.load();
        video.remove();
        URL.revokeObjectURL(url);
    }
})().catch(error => finish({ok: false, code: error.message}));
"#;
const DETAIL_X: [usize; 8] = [40, 42, 44, 46, 48, 50, 52, 54];
const DETAIL_Y: usize = 64;
const DETAIL_FILTER: &str = concat!(
    "drawbox=32:32:32:128:black:t=fill,",
    "drawbox=36:32:2:128:white:t=fill,",
    "drawbox=40:32:2:128:white:t=fill,",
    "drawbox=44:32:2:128:white:t=fill,",
    "drawbox=48:32:2:128:white:t=fill,",
    "drawbox=52:32:2:128:white:t=fill,",
    "drawbox=56:32:2:128:white:t=fill,",
    "drawbox=60:32:2:128:white:t=fill"
);

pub(super) fn detail(rgba: &[u8]) -> [u8; 8] {
    DETAIL_X.map(|x| rgba[(DETAIL_Y * 1280 + x) * 4])
}

pub(super) fn has_source_detail(detail: [u8; 8]) -> bool {
    detail
        .chunks_exact(2)
        .all(|pair| pair[0] >= 180 && pair[1] <= 75)
}

async fn run_media(tool: &Path, args: &[&str], limit: usize) -> Vec<u8> {
    let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
    nw_platform::process::run(
        tool,
        &args,
        Duration::from_secs(30),
        limit,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

async fn register_source(
    client: &reqwest::Client,
    fixture: &Fixture,
    context: &Context,
    scope: &str,
    bearer: &str,
    components: &Path,
) -> Value {
    let path = fixture.root.path().join("program-detail-720p.mkv");
    run_media(
        &components.join("ffmpeg"),
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=24:duration=2",
            "-vf",
            DETAIL_FILTER,
            "-an",
            "-c:v",
            "ffv1",
            "-threads:v",
            "1",
            path.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let source = std::fs::read(path).unwrap();
    let digest = nw_domain::projects::hash(&source);
    let uploads = format!("{}/api/v1/uploads", fixture.endpoint);
    let upload: nw_domain::ingest::UploadTicket = client
        .post(&uploads)
        .bearer_auth(bearer)
        .json(&nw_domain::ingest::UploadInput {
            display_name: "program-detail-720p.mkv".into(),
            bytes: source.len().to_string(),
            sha256: Some(digest.clone()),
        })
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let completed: nw_domain::ingest::UploadTicket = client
        .put(format!("{uploads}/{}", upload.upload_id))
        .bearer_auth(bearer)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
        .body(source)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(completed.upload_id, upload.upload_id);
    let asset = project_edit(
        &fixture.owner.service,
        context,
        scope,
        "hd-program-register",
        "assets.register",
        None,
        json!({"upload_id":completed.upload_id}),
    )
    .await;
    assert_eq!(asset["identity"]["sha256"], digest);
    asset["id"].clone()
}

async fn new_sequence(
    fixture: &Fixture,
    context: &Context,
    scope: &str,
    project: &str,
    revision: &str,
    rate: u32,
) -> Value {
    project_edit(&fixture.owner.service, context, scope, &format!("hd-program-sequence-{rate}"), "sequences.create",
        Some(ProjectRef {id: project.into(), expected_revision: Some(revision.into())}),
        json!({"name":"Program detail","settings":{
            "width":1280,"height":720,"frame_rate":t(rate,1),"sample_rate":48000,"audio_layout":"stereo"
        },"tracks":[{"kind":"video","name":"Picture"},{"kind":"audio","name":"Audio"}]}),
    ).await["created"].clone()
}

fn program(project: &str, sequence: &Value, revision: &str, hd: bool) -> Request {
    let mut params =
        json!({"sequence_id":sequence,"revision":revision,"range":{"start":t(0,1),"end":t(2,1)}});
    if hd {
        params["resolution"] = json!("hd720p");
    }
    let mut request = Request::query(nw_domain::preview::PROGRAM_SEGMENT_COMMAND, params);
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    request
}

async fn observe_chrome(
    client: &reqwest::Client,
    driver_route: (&str, &str),
    fixture: &Fixture,
    bearer: &str,
    request: &Request,
    size: (u32, u32),
) -> (Value, Vec<u8>) {
    let (base, route) = driver_route;
    let observed = driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/execute/async"),
        json!({"script":CHROME_SEGMENT,"args":[bearer,null,null,request]}),
    )
    .await;
    assert_eq!(observed["ok"], true, "{observed}");
    assert_eq!(
        (observed["width"].as_u64(), observed["height"].as_u64()),
        (Some(u64::from(size.0)), Some(u64::from(size.1)))
    );
    assert_eq!(observed["position"], 1.125);
    let id = observed["manifest"]["segment_id"].as_str().unwrap();
    let bytes = client
        .get(format!("{}/api/v1/previews/{id}/mp4", fixture.endpoint))
        .bearer_auth(bearer)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes()
        .await
        .unwrap()
        .to_vec();
    assert_eq!(
        nw_domain::projects::hash(&bytes),
        observed["digest"].as_str().unwrap()
    );
    (observed, bytes)
}

async fn cli_save(fixture: &Fixture, project: &str, sequence: &Value, output: &Path) {
    use clap::Parser;
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let owner = fixture.owner.clone();
    let mut record = owner.record.clone();
    record.port = port;
    let router = super::super::super::router(owner.clone(), port, owner.stop.child_token(), None);
    let _server = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    }));
    let Some(crate::Mode::Timeline { command }) = crate::Args::try_parse_from([
        "test",
        "timeline",
        "preview-segment",
        "--project",
        project,
        "--sequence",
        sequence.as_str().unwrap(),
        "--revision",
        "2",
        "--start",
        "0",
        "--end",
        "2",
        "--resolution",
        "hd720p",
        "--out",
        output.to_str().unwrap(),
    ])
    .unwrap()
    .command
    else {
        panic!("Expected the typed CLI Program preview")
    };
    let client =
        crate::client::NativeClient::for_test_owner(record, Some("browser".into()), true).unwrap();
    crate::human::run(&client, crate::human::Command::Timeline(command))
        .await
        .unwrap();
    assert_eq!(client.finish().await.code, "complete");
}

pub(super) async fn verify(
    client: &reqwest::Client,
    driver_route: (&str, &str),
    fixture: &Fixture,
    paired: (&Context, &str, &str),
    components: &Path,
    evidence: &Path,
) {
    let (context, scope, bearer) = paired;
    let source = register_source(client, fixture, context, scope, bearer, components).await;
    let service = &fixture.owner.service;
    let identity = project_edit(
        service,
        context,
        scope,
        "hd-program-project",
        "projects.create",
        None,
        json!({"name":"Program detail verification"}),
    )
    .await;
    let project = identity["project_id"].as_str().unwrap();
    let selected = new_sequence(fixture, context, scope, project, "0", 24).await;
    let sequence = &selected["sequence_id"];
    project_edit(service, context, scope, "hd-program-place", "clips.place",
        Some(ProjectRef {id:project.into(),expected_revision:Some("1".into())}),
        json!({"sequence_id":sequence,"track_id":selected["tracks"][0]["id"],"sequence_start":t(0,1),
            "source":{"kind":"registered","asset_id":source,"stream_index":0},
            "source_range":{"start":t(0,1),"end":t(2,1)},"collision":"reject"})).await;
    let compact_request = program(project, sequence, "2", false);
    let (compact, compact_bytes) = observe_chrome(
        client,
        driver_route,
        fixture,
        bearer,
        &compact_request,
        (320, 180),
    )
    .await;
    let high_request = program(project, sequence, "2", true);
    let (hd, hd_bytes) = observe_chrome(
        client,
        driver_route,
        fixture,
        bearer,
        &high_request,
        (1280, 720),
    )
    .await;
    assert_ne!(compact["digest"], hd["digest"]);
    let (base, route) = driver_route;
    let continuous = driver(client, base, reqwest::Method::POST, &format!("{route}/execute/async"),
        json!({"script":CHROME_CONTINUOUS,"args":[bearer,{"project_id":project,"selection":high_request.params},
            {"positions":[1.125,1.875],"detail_x":DETAIL_X,"detail_y":DETAIL_Y}]})).await;
    assert_eq!(continuous["ok"], true, "{continuous}");
    assert_eq!(continuous["width"], 1280);
    assert_eq!(continuous["height"], 720);
    let duration = continuous["duration"].as_f64().unwrap();
    assert!((duration - 2.0).abs() <= 1024.0 / 48_000.0, "{continuous}");
    assert_eq!(continuous["at"], 1.875);
    let samples = continuous["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 2);
    for (sample, position) in samples.iter().zip([1.125, 1.875]) {
        assert_eq!(sample["at"], position);
        let observed: [u8; 8] = serde_json::from_value(sample["detail"].clone()).unwrap();
        assert!(
            has_source_detail(observed),
            "Chrome lost the source stripes at {position}: {observed:?}"
        );
    }

    let saved = fixture.root.path().join("typed-cli-720p-preview.mp4");
    cli_save(fixture, project, sequence, &saved).await;
    assert_eq!(std::fs::read(&saved).unwrap(), hd_bytes);
    let probe = run_media(
        &components.join("ffprobe"),
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "json",
            saved.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let probe: Value = serde_json::from_slice(&probe).unwrap();
    assert_eq!(probe["streams"], json!([{"width":1280,"height":720}]));

    let compact_path = fixture.root.path().join("checked-program-compact.mp4");
    std::fs::write(&compact_path, &compact_bytes).unwrap();
    let compact_upscale = run_media(&components.join("ffmpeg"), &[
        "-hide_banner", "-nostdin", "-v", "error", "-i", compact_path.to_str().unwrap(), "-an",
        "-vf", "scale=1280:720:flags=lanczos:in_color_matrix=bt709:in_range=limited:out_range=full,format=rgba",
        "-frames:v", "1", "-c:v", "rawvideo", "-threads:v", "1", "-f", "rawvideo", "pipe:1",
    ], 1280 * 720 * 4).await;
    assert_eq!(compact_upscale.len(), 1280 * 720 * 4);
    let native =
        native_decode::exercise_hd(components, &hd_bytes, &compact_bytes, &compact_upscale).await;

    let receipt = evidence.join("program-720p-chrome-native.json");
    let mut direct = json!({
        "compact_chrome":compact,"hd_chrome":hd,"continuous_hd_chrome":continuous,
        "typed_cli_dimensions":probe["streams"], "retained_native":native,
    });
    std::fs::write(&receipt, serde_json::to_vec_pretty(&direct).unwrap()).unwrap();

    super::super::project_journey::program_hd::verify(
        fixture,
        (client, base, route),
        evidence,
        super::super::project_journey::program_hd::Expected {
            project,
            selection: &compact_request.params,
            compact_sha256: &compact["digest"],
            compact_pixel: &compact["pixels"][1],
            hd_sha256: &hd["digest"],
            detail_x: DETAIL_X,
            detail_y: DETAIL_Y,
            has_detail: has_source_detail,
        },
    )
    .await;

    let mut oversized = high_request.clone();
    oversized.params["range"]["end"] = t(3, 1);
    let refused = service.dispatch(context.clone(), oversized).await;
    assert_eq!(refused.error.unwrap().code, "RESOURCE_LIMIT");
    let fast = new_sequence(fixture, context, scope, project, "2", 60).await;
    let refused = service
        .dispatch(
            context.clone(),
            program(project, &fast["sequence_id"], "3", true),
        )
        .await;
    assert_eq!(refused.error.unwrap().code, "RESOURCE_LIMIT");

    direct["unsupported_range_and_rate_refused"] = json!(true);
    std::fs::write(receipt, serde_json::to_vec_pretty(&direct).unwrap()).unwrap();
}
