//! Exercise actual protocol cancellation while one real cleanup waits in the owner queue.
use super::super::{cleanup_parity, media_fixture};
use crate::{
    client::{NativeClient, OwnerRecord, registry_fingerprint},
    mcp::{AcceptedReplyProbe, Bridge},
    server::{Owner, router},
};
use nw_domain::{
    access::{AccessProfile, ExecutionAuthorization},
    commands::{Request, Response},
    records::{Job, JobState},
    views::{JobView, PlanReview},
};
use nw_service::Service;
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequest, CallToolRequestParams, ClientRequest},
    service::{PeerRequestOptions, RunningService},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{ErrorKind, Write as _},
    path::Path,
    sync::{Arc, Mutex as SyncMutex, atomic::AtomicUsize},
    time::{Duration, Instant},
};
use tokio::{
    net::TcpListener,
    sync::{Mutex, Semaphore, oneshot},
    task::JoinHandle,
    time::timeout,
};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};

const WAIT: Duration = Duration::from_secs(10);
const PROFILE: &str = "browser";

struct ParkedDispatcher {
    resume: oneshot::Sender<()>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl ParkedDispatcher {
    async fn start(root: &Path, media: &media_fixture::Media) -> (Arc<Service>, Self) {
        let root = root.to_owned();
        let tools = (media.bin.join("ffmpeg"), media.bin.join("ffprobe"));
        let (ready, owner) = oneshot::channel();
        let (resume, unpark) = oneshot::channel();
        let (stop, closed) = oneshot::channel();
        let task = tokio::task::spawn_blocking(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let service = runtime.block_on(Service::open(root, Some(tools))).unwrap();
            // The current-thread scheduler suspends its actual owner tasks
            // outside block_on. Private requests run on the fixture runtime.
            if ready.send(service).is_ok() && unpark.blocking_recv().is_ok() {
                runtime.block_on(async {
                    let _ = closed.await;
                });
            }
        });
        let service = timeout(Duration::from_secs(30), owner)
            .await
            .unwrap()
            .unwrap();
        (service, Self { resume, stop, task })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Accepted {
    job_id: String,
    state: JobState,
}

fn durable(name: &str, params: Value, scope: &str) -> Request {
    let mut request = Request::query(name, params);
    request.replay_scope = Some(scope.to_owned());
    request.idempotency_key = Some(uuid::Uuid::new_v4().to_string());
    request
}

fn tool_params(request: &Request) -> CallToolRequestParams {
    let args = rmcp::object!({
        "params":request.params,
        "context":{
            "request_id":request.request_id,
            "replay_scope":request.replay_scope,
            "idempotency_key":request.idempotency_key,
        }
    });
    CallToolRequestParams::new(request.command.id.clone()).with_arguments(args)
}

async fn tool(peer: &RunningService<RoleClient, ()>, request: &Request) -> Response {
    let reply = timeout(WAIT, peer.call_tool(tool_params(request)))
        .await
        .unwrap()
        .unwrap();
    let body = serde_json::to_value(reply).unwrap();
    let response: Response = serde_json::from_value(body["structuredContent"].clone()).unwrap();
    assert_eq!(response.request_id, request.request_id);
    assert!(
        response.ok && response.error.is_none(),
        "Typed MCP command failed"
    );
    response
}

fn queued_job(service: &Service, expected: &str, plan: &PlanReview) -> Job {
    let [job]: [Job; 1] = service
        .store
        .list::<Job>("job/", 2)
        .unwrap()
        .try_into()
        .unwrap_or_else(|_| panic!("The fixture must retain exactly one accepted job"));
    assert_eq!(job.id, expected);
    assert_eq!(job.state, JobState::Queued);
    assert_eq!(job.plan.hash, plan.hash);
    assert_eq!(job.plan.id, plan.id);
    assert!(job.artifact.is_none());
    job
}

fn absent(path: &Path) {
    assert!(matches!(path.symlink_metadata(), Err(error) if error.kind() == ErrorKind::NotFound));
}

pub(super) async fn run(media: &media_fixture::Media, evidence: &Path) {
    assert_eq!(std::env::consts::OS, "linux");
    assert_eq!(std::env::consts::ARCH, "x86_64");
    let source_sha = std::env::var("NW_SOURCE_SHA").unwrap();
    assert_eq!(source_sha, crate::web_assets::UI_SOURCE);
    let producer = std::env::var("GITHUB_JOB").unwrap();
    assert_eq!(producer, "browser");
    let root = tempfile::tempdir().unwrap();
    let (service, parked) = ParkedDispatcher::start(root.path(), media).await;
    let profile: AccessProfile = service.store.get("profile/browser").unwrap().unwrap();
    let data = root.path().canonicalize().unwrap();
    let source = data.join("assets/stdio-cleanup.mkv");
    let output = data.join("exports/stdio-cleanup.mkv");
    assert!(
        profile
            .read_roots
            .iter()
            .any(|path| source.starts_with(path))
    );
    assert!(
        profile
            .write_roots
            .iter()
            .any(|path| output.starts_with(path))
    );
    nw_platform::security::write_private(&source, &std::fs::read(&media.source).unwrap(), false)
        .unwrap();
    absent(&output);

    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let record = OwnerRecord {
        canonical_root: data.to_str().unwrap().into(),
        root_id: service.store.root_id().into(),
        epoch: service.epoch.clone(),
        build: "hosted-stdio-pending-cleanup-fixture".into(),
        registry: registry_fingerprint(),
        port,
        bearer: uuid::Uuid::new_v4().to_string(),
    };
    let native = NativeClient::for_test_owner(record.clone(), Some(PROFILE.into()), false).unwrap();
    let owner = Arc::new(Owner {
        service: service.clone(),
        record,
        leases: Mutex::new(HashMap::new()),
        public: Mutex::new(None),
        public_active: Arc::new(AtomicUsize::new(0)),
        stop: CancellationToken::new(),
        active: Arc::new(AtomicUsize::new(0)),
        idle_since: SyncMutex::new(Instant::now()),
        slots: Arc::new(Semaphore::new(32)),
        pairing: Mutex::new(HashMap::new()),
    });
    let routes = router(owner.clone(), port, owner.stop.child_token(), None);
    let _owner_server = AbortOnDropHandle::new(tokio::spawn(async move {
        axum::serve(listener, routes).await.unwrap();
    }));

    let canonical_id = uuid::Uuid::new_v4().to_string();
    let (probe, accepted, cancelled) = AcceptedReplyProbe::new(canonical_id.clone());
    let (server_stream, client_stream) = tokio::io::duplex(64 * 1024);
    let bridge = Bridge::stdio(native.clone()).with_accepted_reply_probe(probe);
    let sdk_server = AbortOnDropHandle::new(tokio::spawn(async move {
        bridge.serve(server_stream).await.unwrap().waiting().await
    }));
    let peer = timeout(WAIT, ().serve(client_stream))
        .await
        .unwrap()
        .unwrap();
    let scope = tool(
        &peer,
        &Request::query("access.replay_scope.create", json!({})),
    )
    .await
    .result
    .unwrap();
    let scope = scope["replay_scope"].as_str().unwrap();
    let asset = tool(
        &peer,
        &durable("assets.register", json!({"path":source}), scope),
    )
    .await
    .result
    .unwrap();
    let plan: PlanReview = serde_json::from_value(
        tool(
            &peer,
            &Request::query(
                "streams.clean",
                json!({"asset_id":asset["id"],"output":output,"intent":media_fixture::rules()}),
            ),
        )
        .await
        .result
        .unwrap(),
    )
    .unwrap();
    assert_eq!(plan.policy_revision, profile.revision);
    assert_eq!(
        plan.resolution.action,
        nw_domain::mux::CleanAction::CopyUnchanged
    );
    let mut submit = durable(
        "jobs.submit",
        json!({"plan_id":plan.id,"plan_hash":plan.hash}),
        scope,
    );
    submit.request_id = canonical_id;
    let mut request = timeout(
        WAIT,
        peer.peer().send_cancellable_request(
            ClientRequest::CallToolRequest(CallToolRequest::new(tool_params(&submit))),
            PeerRequestOptions::no_options(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let protocol_id = request.id.clone();
    let accepted = timeout(WAIT, accepted).await.unwrap().unwrap();
    assert_eq!(protocol_id, accepted.protocol_id);
    assert_ne!(
        serde_json::to_value(&protocol_id).unwrap(),
        json!(submit.request_id)
    );
    assert!(matches!(
        request.rx.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    assert_eq!(accepted.response.request_id, submit.request_id);
    assert!(accepted.response.ok && accepted.response.error.is_none());
    let receipt = accepted.response.receipt_id.unwrap();
    assert!(uuid::Uuid::parse_str(&receipt).is_ok());
    let initial: Accepted = serde_json::from_value(accepted.response.result.unwrap()).unwrap();
    assert_eq!(initial.state, JobState::Queued);
    queued_job(&service, &initial.job_id, &plan);
    absent(&output);

    timeout(
        WAIT,
        request.cancel(Some("Cancel only the outstanding cleanup RPC".into())),
    )
    .await
    .unwrap()
    .unwrap();
    let stopped_protocol_id = timeout(WAIT, cancelled).await.unwrap().unwrap();
    assert_eq!(stopped_protocol_id, protocol_id);
    let after_cancel = queued_job(&service, &initial.job_id, &plan);
    absent(&output);
    let authorization: ExecutionAuthorization = service
        .store
        .get(&format!("job-auth/{}", after_cancel.id))
        .unwrap()
        .unwrap();
    assert_eq!(authorization.principal, profile.principal);
    assert_eq!(authorization.profile.as_deref(), Some(PROFILE));
    assert_eq!(authorization.revision, profile.revision);
    assert_eq!(after_cancel.creator, profile.principal);

    let mut retry = submit.clone();
    retry.request_id = uuid::Uuid::new_v4().to_string();
    assert_ne!(retry.request_id, submit.request_id);
    let replay = tool(&peer, &retry).await;
    assert_eq!(replay.receipt_id.as_deref(), Some(receipt.as_str()));
    let repeated: Accepted = serde_json::from_value(replay.result.unwrap()).unwrap();
    assert_eq!(repeated.job_id, initial.job_id);
    assert_eq!(repeated.state, JobState::Queued);
    queued_job(&service, &initial.job_id, &plan);

    let ParkedDispatcher { resume, stop, task } = parked;
    resume.send(()).unwrap();
    let (terminal, inspect_request) = timeout(Duration::from_secs(20), async {
        loop {
            let query = Request::query("jobs.inspect", json!({"id":initial.job_id}));
            let response = tool(&peer, &query).await;
            let job: JobView = serde_json::from_value(response.result.unwrap()).unwrap();
            if job.state.terminal() {
                break (job, query.request_id);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(terminal.id, initial.job_id);
    assert_eq!(terminal.plan.id, plan.id);
    assert_eq!(terminal.plan.hash, plan.hash);
    assert_eq!(terminal.state, JobState::Succeeded);
    assert_eq!(terminal.policy_revision, profile.revision);
    assert_eq!(service.store.list::<Job>("job/", 2).unwrap().len(), 1);
    let artifact = terminal.artifact.as_ref().unwrap();
    cleanup_parity::assert_copy(
        media,
        &plan.resolution,
        &plan.source_sha256,
        &output,
        &artifact.sha256,
        &artifact.bytes,
    );

    timeout(WAIT, peer.cancel()).await.unwrap().unwrap();
    timeout(WAIT, sdk_server).await.unwrap().unwrap();
    let released = timeout(WAIT, native.finish()).await.unwrap();
    assert_eq!(released.code, "complete");
    assert_eq!(released.released, 1);
    stop.send(()).unwrap();
    timeout(WAIT, task).await.unwrap().unwrap();

    let trace = json!({
        "schema_version":1,"scope":"linux_x64_stdio_pending_accepted_cleanup",
        "transport":"in_process_official_stdio_framing_with_native_scoped_bridge",
        "source":source_sha,
        "run_id":std::env::var("GITHUB_RUN_ID").unwrap(),
        "run_attempt":std::env::var("GITHUB_RUN_ATTEMPT").unwrap(),
        "producer":producer,
        "operation":"streams.clean","release_qualified":false,
        "authority":{"root_id":owner.record.root_id,"epoch":owner.record.epoch,
                     "registry":owner.record.registry,"principal":profile.principal,
                     "profile":profile.id,"revision":profile.revision},
        "transport_request_id":protocol_id,"cancelled_context_id":stopped_protocol_id,
        "submit_request":submit.request_id,"same_scope_retry_request":retry.request_id,
        "terminal_inspect_request":inspect_request,"receipt":receipt,
        "job":{"id":initial.job_id,"plan_id":plan.id,"plan_sha256":plan.hash,
               "accepted_state":initial.state,"after_notification_state":after_cancel.state,
               "after_resume_state":terminal.state},
        "verified_copy":{"sha256":artifact.sha256,"bytes":artifact.bytes},
    });
    let mut bytes = serde_json::to_vec_pretty(&trace).unwrap();
    bytes.push(b'\n');
    assert!(bytes.len() <= 8 * 1024);
    let mut file = tempfile::NamedTempFile::new_in(evidence).unwrap();
    file.write_all(&bytes).unwrap();
    file.as_file().sync_all().unwrap();
    file.persist_noclobber(evidence.join("stdio-pending-cleanup-cancel.v1.json"))
        .unwrap();
}
