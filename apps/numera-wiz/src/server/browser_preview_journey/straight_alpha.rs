//! Observe generated source-over bytes through the real paired browser endpoint.
use super::super::tests::Fixture;
use super::t;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{
    commands::{self, ProjectRef, Request, Response},
    preview::{FRAME_EXPORT_COMMAND, HEIGHT, MAX_INLINE_PNG_BYTES, WIDTH},
    projects,
};
use reqwest::{Client, StatusCode, header};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

const MONITOR: &str = "timeline.preview_frame";
const PIXEL: [u8; 4] = [128, 0, 127, 255];

struct BrowserCommands<'a> {
    client: &'a Client,
    origin: &'a str,
    bearer: &'a str,
}

impl BrowserCommands<'_> {
    fn request(&self, request: &Request) -> reqwest::RequestBuilder {
        self.client
            .post(format!("{}/api/v1/commands", self.origin))
            .header(header::ORIGIN, self.origin)
            .timeout(Duration::from_secs(20))
            .json(request)
    }

    async fn send(&self, request: &Request) -> Response {
        let mut response = self
            .request(request)
            .bearer_auth(self.bearer)
            .send()
            .await
            .unwrap();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.unwrap() {
            assert!(body.len() + chunk.len() <= commands::MAX_RESULT_BYTES);
            body.extend_from_slice(&chunk);
        }
        let response: Response =
            serde_json::from_value(commands::decode_json(&body).unwrap()).unwrap();
        assert_eq!(response.request_id, request.request_id);
        response
    }

    async fn accepted(&self, request: &Request, durable: bool) -> Value {
        let response = self.send(request).await;
        assert!(
            response.ok,
            "{}",
            response
                .error
                .as_ref()
                .map_or("Missing result", |error| error.code.as_str())
        );
        assert_eq!(response.receipt_id.is_some(), durable);
        response.result.unwrap()
    }

    async fn author(
        &self,
        id: &str,
        key: &str,
        scope: &str,
        project: Option<ProjectRef>,
        params: Value,
    ) -> Value {
        let mut request = Request::query(id, params);
        request.project = project;
        request.replay_scope = Some(scope.into());
        request.idempotency_key = Some(key.into());
        self.accepted(&request, true).await
    }
}

pub(super) async fn verify(
    client: &Client,
    fixture: &Fixture,
    bearer: &str,
    ffmpeg: &Path,
    evidence: &Path,
) {
    let browser = BrowserCommands {
        client,
        origin: &fixture.endpoint,
        bearer,
    };
    let profile = fixture.owner.service.profile_context("browser").unwrap();
    let scope = browser
        .accepted(
            &Request::query("access.replay_scope.create", json!({})),
            false,
        )
        .await;
    let scope = scope["replay_scope"].as_str().unwrap();
    let project = browser
        .author(
            "projects.create",
            "paired-alpha-project",
            scope,
            None,
            json!({"name":"Paired browser straight-alpha solids"}),
        )
        .await;
    assert_eq!(project["revision"], "0");
    let project_id = project["project_id"].as_str().unwrap();
    assert_eq!(
        fixture
            .owner
            .service
            .store
            .project_creator(project_id)
            .unwrap(),
        profile.principal,
    );
    let project_ref = |revision| ProjectRef {
        id: project_id.into(),
        expected_revision: revision,
    };
    let sequence = browser
        .author(
            "sequences.create",
            "paired-alpha-sequence",
            scope,
            Some(project_ref(Some("0".into()))),
            json!({
                "name":"Ordered generated colors",
                "settings":{"width":64,"height":48,"frame_rate":t(4,1),"sample_rate":48000,
                    "audio_layout":"mono","composition":"encoded_rgb8_straight_source_over_v1"},
                "tracks":[{"kind":"video","name":"Background"},{"kind":"video","name":"Foreground"}]
            }),
        )
        .await;
    assert_eq!(sequence["revision"], "1");
    let created = &sequence["created"];
    let sequence_id = &created["sequence_id"];
    let mut contributors = Vec::with_capacity(2);
    for (index, rgba) in [[0.0, 0.0, 1.0, 1.0], [1.0, 0.0, 0.0, 128.0 / 255.0]]
        .into_iter()
        .enumerate()
    {
        let receipt = browser
            .author(
                "clips.place",
                &format!("paired-alpha-solid-{index}"),
                scope,
                Some(project_ref(Some((index + 1).to_string()))),
                json!({
                    "sequence_id":sequence_id,"track_id":created["tracks"][index]["id"],
                    "source":{"kind":"solid_color","rgba":rgba,"duration":t(3,4)},
                    "source_range":{"start":t(0,1),"end":t(3,4)},
                    "sequence_start":t(u32::try_from(index).unwrap(),4),"collision":"reject"
                }),
            )
            .await;
        assert_eq!(
            receipt["revision"].as_str(),
            Some((index + 2).to_string().as_str())
        );
        contributors.push(receipt["created"]["clip_ids"][0].clone());
    }
    assert_ne!(contributors[0], contributors[1]);
    let request = |id, revision| {
        let mut request = Request::query(
            id,
            json!({"sequence_id":sequence_id,"revision":revision,"at":t(1,4)}),
        );
        request.project = Some(project_ref(None));
        request
    };
    for operation in [MONITOR, FRAME_EXPORT_COMMAND] {
        assert_eq!(
            browser
                .request(&request(operation, "3"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let refused = browser.send(&request(operation, "2")).await;
        assert!(!refused.ok && refused.receipt_id.is_none() && refused.result.is_none());
        assert_eq!(refused.error.unwrap().code, "STALE_REVISION");
    }

    let monitor_request = request(MONITOR, "3");
    let monitor = browser.accepted(&monitor_request, false).await;
    let origin = json!({"kind":"solid_source_over","foreground_clip_id":contributors[1],
        "background_clip_id":contributors[0]});
    assert_eq!(monitor["origin"], origin);
    assert_eq!(monitor["project_id"], project_id);
    assert_eq!(&monitor["sequence_id"], sequence_id);
    assert_eq!(monitor["revision"], "3");
    assert_eq!(monitor["at"], t(1, 4));
    assert_eq!(monitor["width"], WIDTH);
    assert_eq!(monitor["height"], HEIGHT);
    let rgba = STANDARD
        .decode(monitor["rgba_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(rgba, PIXEL.repeat(WIDTH * HEIGHT));

    let still_request = request(FRAME_EXPORT_COMMAND, "3");
    let still = browser.accepted(&still_request, false).await;
    let metadata = &still["metadata"];
    assert_eq!(metadata["timeline"]["origin"], origin);
    assert_eq!(metadata["display_profile"], "timeline_export_rgba8");
    assert_eq!(metadata["mime_type"], "image/png");
    assert_eq!(
        metadata["target"],
        json!({"kind":"timeline_frame","project_id":project_id,
        "sequence_id":sequence_id,"revision":"3","at":t(1,4)})
    );
    assert_eq!(metadata["timing"]["pts"], t(1, 4));
    assert_eq!(metadata["timing"]["duration"], t(1, 4));
    assert_eq!(
        metadata["timeline"]["interval"],
        json!({"start":t(1,4),"end":t(1,2)})
    );
    assert_eq!(metadata["width"], 64);
    assert_eq!(metadata["height"], 48);
    let png = STANDARD
        .decode(still["png_base64"].as_str().unwrap())
        .unwrap();
    assert!(!png.is_empty() && png.len() <= MAX_INLINE_PNG_BYTES);
    assert_eq!(metadata["encoded_byte_count"], png.len());
    assert_eq!(metadata["encoded_sha256"], projects::hash(&png));

    let path = fixture
        .root
        .path()
        .join("paired-browser-straight-alpha.png");
    assert!(!path.exists());
    std::fs::write(&path, &png).unwrap();
    let decoded = nw_platform::process::run(
        ffmpeg,
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-filter_threads",
            "1",
            "-f",
            "png_pipe",
            "-i",
            path.to_str().unwrap(),
            "-frames:v",
            "1",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(str::to_owned),
        Duration::from_secs(10),
        64 * 48 * 4,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout;
    assert_eq!(decoded, PIXEL.repeat(64 * 48));
    std::fs::remove_file(path).unwrap();

    // Compare the same committed frame as the same named browser principal.
    let owner = &fixture.owner.service;
    let compare_monitor = owner.dispatch(profile.clone(), monitor_request).await;
    assert!(compare_monitor.ok && compare_monitor.receipt_id.is_none());
    assert_eq!(compare_monitor.result.unwrap(), monitor);
    let compare_still = owner.dispatch(profile, still_request).await;
    assert!(compare_still.ok && compare_still.receipt_id.is_none());
    let compare_still = compare_still.result.unwrap();
    assert_eq!(compare_still["png_base64"], still["png_base64"]);
    assert_eq!(
        compare_still["metadata"]["graph_sha256"],
        metadata["graph_sha256"]
    );
    assert_eq!(compare_still["metadata"]["timeline"], metadata["timeline"]);

    let retained = serde_json::to_vec_pretty(&json!({
        "schema_version":1,"source":crate::web_assets::UI_SOURCE,
        "scope":"paired_browser_authorized_http_generated_source_over",
        "profile":"browser","paired_principal_owns_project":true,
        "project_id":project_id,"sequence_id":sequence_id,"revision":"3",
        "origin":origin,"at":t(1,4),"expected_pixel_rgba":PIXEL,
        "raw_monitor":{"width":WIDTH,"height":HEIGHT,"sha256":projects::hash(&rgba)},
        "png":{"width":64,"height":48,"bytes":png.len(),"sha256":metadata["encoded_sha256"],
            "rgba_sha256":projects::hash(&decoded),"graph_sha256":metadata["graph_sha256"],
            "component_sha256":metadata["component_sha256"]},
        "same_principal_direct_dispatch_equal":true,"missing_bearer_denied":true,
        "stale_revision_denied":true,"profile_changed":false,
        "painted_browser_or_packaged_qualification":false,
    }))
    .unwrap();
    assert!(retained.len() < 4096);
    std::fs::write(evidence.join("straight-alpha-browser-http.json"), retained).unwrap();
}
