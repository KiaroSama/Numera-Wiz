//! Prove actual packaged cancellation and durable response-loss continuity.
#[path = "http_continuity_hold.rs"]
mod http_continuity_hold;
use super::scoped_http::{COMMAND_URL, ScopedHttp};
use super::{
    FIXTURE_SHA256, LocalApp, Peer, call, digest, env_path, file_identity, result, string, text,
};
use anyhow::{Context as _, Result, ensure};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Request as Incoming, State},
    http::{StatusCode, header},
    response::{IntoResponse as _, Response},
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use http_continuity_hold::EncoderHold;
use nw_domain::commands::{self, Request};
use nw_platform::security;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::Path,
    pin::Pin,
    process::Stdio,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::Mutex,
    time::{Instant, timeout, timeout_at},
};

pub(super) const PROFILE: &str = "packaged-http-continuity";
pub(super) const COMMANDS: &[&str] = &[
    "access.replay_scope.create",
    "assets.register",
    "media.encode",
    "plans.inspect",
    "jobs.submit",
    "jobs.inspect",
    "jobs.list",
    "jobs.cancel",
    "artifacts.manifest",
    "artifacts.read_chunk",
];
const LOST_SUBMIT: &str = "packaged-lost-ack-submit";
const VOLUME_LIMIT: u64 = 64 * 1024 * 1024;

fn durable(command: &str, params: Value, scope: &str, id: &str) -> Request {
    let mut request = Request::query(command, params);
    request.request_id = id.to_owned();
    request.idempotency_key = Some(id.to_owned());
    request.replay_scope = Some(scope.to_owned());
    request
}

async fn via_cli(app: &LocalApp<'_>, path: &Path, bytes: &[u8]) -> Result<Value> {
    security::write_private(path, bytes, false)?;
    let document =
        commands::decode_json(&app.cli(&["request", "--file", text(path)?], true).await?)?;
    ensure!(
        document["ok"] == true,
        "The packaged scoped CLI refused the exact fixture request"
    );
    Ok(document)
}

fn scope_actor(value: &Value) -> Result<Value> {
    let body = string(value, "replay_scope")?
        .split_once('.')
        .context("The authentic replay scope has no signed body")?
        .0;
    let claims = commands::decode_json(&URL_SAFE_NO_PAD.decode(body)?)?;
    Ok(json!({"principal":string(&claims, "principal")?,"root":string(&claims,"root")?}))
}

async fn review(
    app: &LocalApp<'_>,
    peer: &Peer,
    scope: &str,
    source: &Path,
    output: &Path,
    idempotency: &str,
    preset: &str,
) -> Result<Value> {
    let identity = file_identity(source)?;
    let asset = call(
        peer,
        "assets.register",
        json!({"path":source}),
        json!({"replay_scope":scope,"idempotency_key":idempotency}),
    )
    .await?;
    ensure!(
        asset["ok"] == true && asset["result"]["identity"]["sha256"] == identity["sha256"],
        "The real HTTP SDK did not register the exact fixture"
    );
    let id = string(&asset["result"], "id")?;
    let preview = result(
        peer,
        "media.encode",
        json!({
            "asset_id":id,"output":output,"settings":{
                "video_stream":0,"container":"mp4","crf":18,"preset":preset,
                "audio":{"kind":"drop"},"compute":{"mode":"cpu_only"}
            },
        }),
    )
    .await?;
    let id = string(&preview, "id")?;
    let plan = result(peer, "plans.inspect", json!({"id":id})).await?;
    let cli = app.typed(&["plans", "inspect", id], true).await?;
    ensure!(
        preview == plan
            && cli == plan
            && plan["source_sha256"] == identity["sha256"]
            && plan["avc_export"]["compute"]["mode"] == "cpu_only"
            && plan.get("nvidia_binding").is_none(),
        "The scoped HTTP and CLI adapters did not review the identical CPU plan"
    );
    require_absent(output)?;
    Ok(plan)
}

fn require_absent(path: &Path) -> Result<()> {
    ensure!(
        matches!(
            std::fs::symlink_metadata(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        ),
        "An output exists before authorized verified publication"
    );
    Ok(())
}

async fn observe_job(peer: &Peer, id: &str, plan: &Value, target: &str) -> Result<Value> {
    timeout(Duration::from_secs(30), async {
        loop {
            let view = result(peer, "jobs.inspect", json!({"id":id})).await?;
            let state = string(&view, "state")?;
            ensure!(
                view["id"] == id && view["plan"]["hash"] == plan["hash"],
                "A different job or reviewed plan was observed"
            );
            if state == target {
                return Ok(view);
            }
            ensure!(
                match target {
                    "running" => state == "queued",
                    "cancelled" => matches!(state, "running" | "verifying"),
                    "succeeded" =>
                        matches!(state, "queued" | "running" | "verifying" | "publishing"),
                    _ => false,
                },
                "The requested job state was not actually established"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .context("A bounded actual job state observation timed out")?
}

async fn cancel_running(
    app: &LocalApp<'_>,
    peer: &Peer,
    scope: &str,
    private: &Path,
    source: &Path,
    output: &Path,
) -> Result<Value> {
    let plan = review(
        app,
        peer,
        scope,
        source,
        output,
        "continuity-register-active",
        "slow",
    )
    .await?;
    let mut encoder = EncoderHold::start(app, scope, &plan, source, output).await?;
    let submit = call(peer, "jobs.submit",
        json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        json!({"request_id":"continuity-submit-active","replay_scope":scope,"idempotency_key":"continuity-submit-active"})).await?;
    ensure!(
        submit["ok"] == true && submit["request_id"] == "continuity-submit-active",
        "The real HTTP SDK did not accept the cancellation fixture job"
    );
    let accepted = string(&submit, "receipt_id")?;
    let id = string(&submit["result"], "job_id")?;
    encoder.stopped().await?;
    let before = observe_job(peer, id, &plan, "running").await?;
    let stop = durable(
        "jobs.cancel",
        json!({"id":id}),
        scope,
        "continuity-cancel-running",
    );
    let cancel = via_cli(
        app,
        &private.join("cancel-request.json"),
        &serde_json::to_vec(&stop)?,
    )
    .await?;
    ensure!(
        cancel["request_id"] == stop.request_id
            && cancel["result"]["job_id"] == id
            && cancel["result"]["cancel_requested"] == true,
        "The actual scoped packaged CLI did not request cancellation of the observed job"
    );
    let stopped = string(&cancel, "receipt_id")?;
    ensure!(
        accepted != stopped,
        "Submission and cancellation receipts are distinct"
    );
    encoder.release().await?;
    let terminal = observe_job(peer, id, &plan, "cancelled").await?;
    let cli = app.typed(&["jobs", "inspect", id], true).await?;
    ensure!(
        cli["id"] == id
            && cli["state"] == terminal["state"]
            && cli["plan"]["hash"] == plan["hash"]
            && terminal["artifact"].is_null(),
        "HTTP and CLI did not observe the same cancelled unpublished job"
    );
    require_absent(output)?;
    let unavailable = call(
        peer,
        "artifacts.manifest",
        json!({"artifact_id": format!("job-{id}")}),
        json!({}),
    )
    .await?;
    ensure!(
        unavailable["ok"] == false && unavailable["error"]["code"] == "ARTIFACT_UNAVAILABLE",
        "The cancelled job retained an accessible publication"
    );
    Ok(
        json!({"job_id":id,"plan_id":plan["id"],"plan_hash":plan["hash"],
        "accept_receipt":accepted,"state_before_cancel":before["state"],
        "cancel_receipt":stopped,"state_after_cancel":terminal["state"],
        "exact_reviewed_encoder_was_held":true,
        "artifact_denial":unavailable["error"]["code"],"output_absent":true,
        "fixture":file_identity(source)?,
        "reviewed_helpers":{"ffmpeg":plan["ffmpeg"],"ffprobe":plan["ffprobe"]}}),
    )
}

// A zero-data response body ending in IO failure. The real accepted bytes stay
// in the isolated relay result, with no fabricated domain response.
struct LostBody(bool);
impl http_body::Body for LostBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<std::io::Result<http_body::Frame<Bytes>>>> {
        if std::mem::replace(&mut self.0, true) {
            Poll::Ready(None)
        } else {
            Poll::Ready(Some(Err(std::io::Error::other(
                "Accepted reply interrupted by the fixture",
            ))))
        }
    }
}

struct Accepted {
    document: Value,
    bytes: usize,
    sha256: String,
}
#[derive(Default)]
struct RelayState {
    forwarded: bool,
    accepted: Option<Accepted>,
}
struct Relay {
    expected: Vec<u8>,
    bearer: String,
    http: reqwest::Client,
    state: Mutex<RelayState>,
}

async fn one_submit(State(relay): State<Arc<Relay>>, request: Incoming) -> Response {
    let (parts, body) = request.into_parts();
    if parts.uri.query().is_some()
        || parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            != Some(relay.bearer.as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(bytes) = axum::body::to_bytes(body, commands::MAX_COMMAND_BYTES).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    if bytes.as_ref() != relay.expected.as_slice() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut state = relay.state.lock().await;
    if std::mem::replace(&mut state.forwarded, true) {
        return StatusCode::CONFLICT.into_response();
    }
    let Ok(mut upstream) = relay
        .http
        .post(COMMAND_URL)
        .bearer_auth(&relay.bearer)
        .header(header::CONTENT_TYPE, "application/json")
        .body(bytes)
        .send()
        .await
    else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    if !upstream.status().is_success() {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let mut raw = Vec::new();
    loop {
        match upstream.chunk().await {
            Ok(Some(chunk))
                if raw.len().saturating_add(chunk.len()) <= commands::MAX_RESULT_BYTES =>
            {
                raw.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            _ => return StatusCode::BAD_GATEWAY.into_response(),
        }
    }
    let Ok(document) = commands::decode_json(&raw) else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    if document["ok"] != true
        || document["request_id"] != LOST_SUBMIT
        || string(&document, "receipt_id").is_err()
        || string(&document["result"], "job_id").is_err()
    {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    state.accepted = Some(Accepted {
        document,
        bytes: raw.len(),
        sha256: digest(&raw),
    });
    Response::new(Body::new(LostBody(false)))
}

async fn drop_accepted_response(bearer: &str, bytes: &[u8]) -> Result<Accepted> {
    let local = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(14))
        .build()?;
    let relay = Arc::new(Relay {
        expected: bytes.to_vec(),
        bearer: bearer.to_owned(),
        http: local.clone(),
        state: Mutex::new(RelayState::default()),
    });
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let endpoint = format!(
        "http://127.0.0.1:{}/api/v1/commands",
        listener.local_addr()?.port()
    );
    let router = Router::new()
        .route("/api/v1/commands", axum::routing::post(one_submit))
        .with_state(relay.clone());
    let abort = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        axum::serve(listener, router).await
    }));
    let attempted = local
        .post(endpoint)
        .bearer_auth(bearer)
        .header(header::CONTENT_TYPE, "application/json")
        .body(bytes.to_vec())
        .send()
        .await;
    let error = match attempted {
        Ok(response) => response.bytes().await.err(),
        Err(error) => Some(error),
    };
    ensure!(
        error.is_some_and(|error| !error.is_timeout()
            && (error.is_request() || error.is_body() || error.is_decode())),
        "The receiving client must observe actual transport/body loss and no accepted bytes"
    );
    drop(abort);
    let accepted = relay
        .state
        .lock()
        .await
        .accepted
        .take()
        .context("There was no genuine committed owner reply to lose")?;
    Ok(accepted)
}

async fn jobs(peer: &Peer) -> Result<BTreeSet<String>> {
    let result = result(peer, "jobs.list", json!({"limit":16})).await?;
    ensure!(
        result["next_cursor"].is_null(),
        "The bounded fixture jobs must fit on one page"
    );
    let rows = result["items"]
        .as_array()
        .context("Scoped jobs array missing")?;
    let ids: BTreeSet<String> = rows
        .iter()
        .map(|row| string(row, "id").map(str::to_owned))
        .collect::<Result<_>>()?;
    ensure!(
        ids.len() == rows.len() && result["total_count"] == ids.len(),
        "The canonical scoped job set is incomplete"
    );
    Ok(ids)
}

async fn replay_lost(
    app: &LocalApp<'_>,
    peer: &Peer,
    scope: &str,
    bearer: &str,
    private: &Path,
    source: &Path,
    output: &Path,
) -> Result<Value> {
    let old = jobs(peer).await?;
    let plan = review(
        app,
        peer,
        scope,
        source,
        output,
        "continuity-register-replay",
        "balanced",
    )
    .await?;
    let request = durable(
        "jobs.submit",
        json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        scope,
        LOST_SUBMIT,
    );
    // Match NativeClient::request's JSON value conversion before serialization.
    let bytes = serde_json::to_vec(&serde_json::to_value(&request)?)?;
    let accepted = drop_accepted_response(bearer, &bytes).await?;
    let replayed = via_cli(app, &private.join("original-request.json"), &bytes).await?;
    ensure!(
        replayed["request_id"] == LOST_SUBMIT
            && replayed["receipt_id"] == accepted.document["receipt_id"]
            && replayed["result"] == accepted.document["result"],
        "The packaged CLI replay changed the accepted owner receipt or job"
    );
    let id = string(&replayed["result"], "job_id")?;
    let terminal = observe_job(peer, id, &plan, "succeeded").await?;
    let cli = app.typed(&["jobs", "inspect", id], true).await?;
    let mut expected = old;
    ensure!(
        expected.insert(id.to_owned()) && jobs(peer).await? == expected,
        "A durable replay must leave exactly one new job"
    );
    let artifact_id = format!("job-{id}");
    let manifest = result(
        peer,
        "artifacts.manifest",
        json!({"artifact_id":artifact_id}),
    )
    .await?;
    let sha = string(&manifest, "sha256")?;
    let length: u32 = string(&manifest, "encoded_byte_count")?.parse()?;
    ensure!(
        manifest["job_id"] == id
            && manifest["plan_id"] == plan["id"]
            && manifest["availability"] == "retained_published_object"
            && (1..=super::MAX_OUTPUT).contains(&length)
            && terminal["artifact"]["sha256"] == sha
            && cli["id"] == id
            && cli["state"] == terminal["state"]
            && cli["plan"]["hash"] == plan["hash"]
            && cli["artifact"]["sha256"] == sha,
        "The replayed job or retained artifact identity diverged across HTTP and CLI"
    );
    let observed = result(
        peer,
        "artifacts.read_chunk",
        json!({"artifact_id":artifact_id,"expected_sha256":sha,"offset":"0","length":length}),
    )
    .await?;
    let decoded = STANDARD.decode(string(&observed, "data_base64")?)?;
    ensure!(
        observed["artifact_id"] == artifact_id
            && observed["eof"] == true
            && observed["offset"] == "0"
            && observed["actual_length"] == length
            && decoded.len() == length as usize
            && digest(&decoded) == sha,
        "HTTP did not independently read the exact replayed job's artifact"
    );
    let saved = output.with_file_name("replayed-cli-verified.mp4");
    app.typed(
        &[
            "artifacts",
            "save",
            "--artifact-id",
            &artifact_id,
            "--expected-sha256",
            sha,
            "--out",
            text(&saved)?,
        ],
        true,
    )
    .await?;
    let identity = json!({"bytes":length,"sha256":sha});
    ensure!(
        file_identity(output)? == identity && file_identity(&saved)? == identity,
        "The actual HTTP chunk and typed CLI save do not match the sole publication"
    );
    Ok(
        json!({"job_id":id,"plan_id":plan["id"],"plan_hash":plan["hash"],
        "receipt_id":replayed["receipt_id"],"request_sha256":digest(&bytes),
        "withheld":{"count":1,"owner_response_bytes":accepted.bytes,"owner_response_sha256":accepted.sha256},
        "state":terminal["state"],"scoped_job_count":expected.len(),"artifact":identity,
        "reviewed_helpers":{"ffmpeg":plan["ffmpeg"],"ffprobe":plan["ffprobe"]}}),
    )
}

async fn work_fixture(app: &LocalApp<'_>, output: &Path) -> Result<Value> {
    let ffmpeg = env_path("NW_PACKAGED_HTTP_FIXTURE_FFMPEG")?;
    let identity = file_identity(&ffmpeg)?;
    let status = timeout(
        Duration::from_secs(32),
        app.command(&ffmpeg)
            .args([
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1280x720:rate=30",
                "-frames:v",
                "240",
                "-threads",
                "2",
                "-c:v",
                "mpeg4",
                "-q:v",
                "3",
                "-an",
            ])
            .arg(output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status(),
    )
    .await??;
    ensure!(
        status.success() && (1..=VOLUME_LIMIT).contains(&std::fs::metadata(output)?.len()),
        "The bounded active-job fixture generation failed"
    );
    Ok(identity)
}

pub(super) async fn run(
    app: &LocalApp<'_>,
    private: &Path,
    sample: &Path,
    output: &Path,
    deadline: Instant,
) -> Result<Value> {
    ensure!(
        file_identity(sample)?["sha256"] == FIXTURE_SHA256,
        "The durable replay requires the actual packaged sample"
    );
    let source = sample.with_file_name("active-cancel-fixture.mkv");
    let generated_with = timeout_at(deadline, work_fixture(app, &source))
        .await
        .context("The HTTP continuity fixture exceeded its observation deadline")??;
    let http = ScopedHttp::start(app, private, deadline).await?;
    let result = timeout_at(deadline, async {
        let peer = http.connect().await?;
        let sdk_scope = result(&peer, "access.replay_scope.create", json!({})).await?;
        let cli_scope = app
            .typed(&["access", "replay-scope", "create", "--json"], true)
            .await?;
        let actor = scope_actor(&sdk_scope)?;
        ensure!(
            actor == scope_actor(&cli_scope)? && jobs(&peer).await?.is_empty(),
            "The actual SDK and packaged CLI must share one fresh scoped principal and owner root"
        );
        let scope = string(&sdk_scope, "replay_scope")?;
        let cancellation = cancel_running(
            app,
            &peer,
            scope,
            private,
            &source,
            &output.join("must-not-publish.mp4"),
        )
        .await?;
        let replayed = replay_lost(
            app,
            &peer,
            scope,
            http.token(),
            private,
            sample,
            &output.join("one-replayed-output.mp4"),
        )
        .await?;
        ensure!(
            cancellation["reviewed_helpers"] == replayed["reviewed_helpers"]
                && cancellation["reviewed_helpers"].is_object(),
            "The active and replayed plans did not identify the same embedded package components"
        );
        ScopedHttp::close(peer).await?;
        Ok::<_, anyhow::Error>(json!({"actor":actor,"fixture_component":generated_with,
            "active_cancellation":cancellation,"lost_ack_replay":replayed}))
    })
    .await
    .context("The packaged HTTP continuity journey exceeded its observation deadline")
    .and_then(std::convert::identity);
    let cleanup = http.stop(app).await;
    let observation = result?;
    cleanup?;
    Ok(observation)
}
