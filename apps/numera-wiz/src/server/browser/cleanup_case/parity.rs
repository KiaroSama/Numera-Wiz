//! Join visible Chrome cleanup, a separate typed CLI session, and the saved copy.
use super::super::{
    discovery::{copied_text, paired_authority},
    media_fixture, project_journey,
    test_harness::{Fixture, ObservedReport, browser_click, driver},
};
use base64::Engine as _;
use clap::Parser;
use nw_domain::{
    access::{AccessProfile, ExecutionAuthorization},
    artifacts::ArtifactManifest,
    commands::{CleanInput, Request, Response, SubmitInput},
    plans::SourcePurpose,
    records::{Asset, Job, JobState, Plan},
    views::{JobSummary, PlanReview, SnapshotPage},
};
use serde_json::{Value, json};
use std::{
    io::Write as _,
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const REVIEW: &str = "streams.clean";
const SUBMIT: &str = "jobs.submit";
const INVOCATION: &str = "Invocation and identity";

pub(super) struct Case<'a> {
    fixture: &'a Fixture,
    driver: &'a reqwest::Client,
    base: &'a str,
    route: &'a str,
    evidence: &'a Path,
    profile: AccessProfile,
    authority: Value,
}

pub(super) struct Reviewed<'a> {
    case: Case<'a>,
    chrome_request: String,
    cli_request: String,
    chrome_plan: Plan,
    cli_plan_id: String,
    input_sha256: String,
}

pub(super) struct Submitted<'a> {
    review: Reviewed<'a>,
    request: String,
    receipt: String,
    canonical: Request,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct JobAcceptance {
    job_id: String,
    state: JobState,
}

impl<'a> Case<'a> {
    pub(super) async fn begin(
        fixture: &'a Fixture,
        driver: &'a reqwest::Client,
        base: &'a str,
        route: &'a str,
        evidence: &'a Path,
    ) -> Self {
        let profile = profile(fixture);
        assert!(profile.enabled && profile.owned_object_access);
        assert!(profile.allows_command(REVIEW) && profile.allows_command(SUBMIT));
        let authority = paired_authority(fixture, &profile).await;
        {
            let mut reports = fixture.observed_reports.lock().await;
            assert!(!reports.cleanup && !reports.projects);
            assert!(reports.iter().all(|report| report.cleanup_params.is_none()));
            reports.cleanup = true;
        }
        Self {
            fixture,
            driver,
            base,
            route,
            evidence,
            profile,
            authority,
        }
    }

    pub(super) async fn compare(self, asset: &Asset) -> Reviewed<'a> {
        let mut observation = self.command(REVIEW).await;
        assert!(observation.response["receipt_id"].is_null());
        let chrome: PlanReview =
            serde_json::from_value(observation.response["result"].take()).unwrap();
        let input: CleanInput =
            serde_json::from_value(observation.cleanup_params.take().unwrap()).unwrap();
        assert_eq!(input.asset_id, asset.id);
        assert_eq!(asset.creator, self.profile.principal);
        assert!(
            self.profile
                .read_roots
                .iter()
                .any(|root| { Path::new(&asset.identity.path).starts_with(root) })
        );
        let output = Path::new(&input.output);
        assert!(
            self.profile
                .write_roots
                .iter()
                .any(|root| output.starts_with(root))
        );
        assert!(!output.exists() && input.overwrite.is_no_replace());
        assert_eq!(chrome.source.id, asset.id);
        assert_eq!(chrome.source_sha256, asset.identity.sha256);
        assert_eq!(chrome.policy_revision, self.profile.revision);

        let open = self.painted("cleanup-parity-invocation", INVOCATION).await;
        browser_click(self.driver, self.base, self.route, open.0, open.1).await;
        let pointer = self.painted("cleanup-parity-plan-id", "Copy plan ID").await;
        let copied = copied_text(self.driver, self.base, self.route, pointer).await;
        assert_eq!(uuid::Uuid::parse_str(&copied).unwrap().to_string(), copied);
        assert_eq!(chrome.id, copied);

        let fixture_intent = serde_json::to_vec(&media_fixture::rules()).unwrap();
        let mut intent = tempfile::NamedTempFile::new_in(self.fixture.root.path()).unwrap();
        intent.write_all(&fixture_intent).unwrap();
        let args = crate::Args::try_parse_from([
            "numera-wiz",
            "--access-profile",
            self.profile.id.as_str(),
            "streams",
            "clean",
            "--asset",
            &asset.id,
            "--out",
            &input.output,
            "--intent-file",
            intent.path().to_str().unwrap(),
        ])
        .unwrap();
        assert_eq!(
            args.access_profile.as_deref(),
            Some(self.profile.id.as_str())
        );
        let Some(crate::Mode::Streams { command }) = args.command else {
            panic!("Expected the normal streams clean CLI command");
        };
        let request = crate::human::prepare(crate::human::Command::Streams(command)).unwrap();
        assert_eq!(request.command.id, REVIEW);
        assert_ne!(request.request_id, observation.request_id);
        let cli_input: CleanInput = serde_json::from_value(request.params.clone()).unwrap();
        let normalized = serde_json::to_vec(&input).unwrap();
        assert!(
            normalized == serde_json::to_vec(&cli_input).unwrap(),
            "Both clients must submit the same selected source, output, intent and defaults"
        );
        let input_sha256 = nw_domain::projects::hash(&normalized);
        let response = self.cli(&request, args.access_profile).await;
        let cli: PlanReview = serde_json::from_value(response.result.unwrap()).unwrap();
        assert_ne!(chrome.id, cli.id);
        assert!(
            comparable(&chrome) == comparable(&cli),
            "Accepted reviews differ"
        );

        let chrome_plan = self.retained_plan(&chrome);
        let cli_plan = self.retained_plan(&cli);
        assert_eq!(chrome_plan.source.identity, asset.identity);
        assert_eq!(chrome_plan.output, input.output);
        assert!(
            comparable(&chrome_plan) == comparable(&cli_plan),
            "Retained plan decisions, rights, or creation audits differ"
        );
        assert!(!output.exists());
        assert!(
            self.fixture
                .owner
                .service
                .store
                .list::<Job>("job/", 1)
                .unwrap()
                .is_empty()
        );
        self.assert_authority().await;
        let close = self
            .painted("cleanup-parity-close-identity", INVOCATION)
            .await;
        browser_click(self.driver, self.base, self.route, close.0, close.1).await;
        Reviewed {
            case: self,
            chrome_request: observation.request_id,
            cli_request: response.request_id,
            chrome_plan,
            cli_plan_id: cli.id,
            input_sha256,
        }
    }

    async fn cli(&self, request: &Request, profile: Option<String>) -> Response {
        // Use the normal CLI client with an independently minted private credential.
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let owner = self.fixture.owner.clone();
        let mut record = owner.record.clone();
        record.port = port;
        let routes = crate::server::router(owner.clone(), port, owner.stop.child_token(), None);
        let _server = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            axum::serve(listener, routes).await.unwrap();
        }));
        let client = crate::client::NativeClient::for_test_owner(record, profile, true).unwrap();
        let outcome = client.request(request).await;
        let closed = client.finish().await;
        assert_eq!(closed.code, "complete");
        assert_eq!(closed.released, 1);
        assert_eq!(closed.remaining, Some(0));
        let response = outcome.unwrap();
        assert!(response.ok && response.receipt_id.is_none() && response.error.is_none());
        assert_eq!(response.request_id, request.request_id);
        response
    }

    fn retained_plan(&self, review: &PlanReview) -> Plan {
        let plan: Plan = self
            .fixture
            .owner
            .service
            .store
            .get(&format!("plan/{}", review.id))
            .unwrap()
            .unwrap();
        assert_eq!(plan.id, review.id);
        assert_eq!(plan.hash, review.hash);
        assert_eq!(plan.creator, self.profile.principal);
        let audit = plan.creation_audit.as_ref().unwrap();
        assert_eq!(audit.principal, self.profile.principal);
        assert_eq!(audit.policy_revision, self.profile.revision);
        let rights = plan.required_rights.as_ref().unwrap();
        assert_eq!(rights.data_root, self.fixture.owner.record.root_id);
        assert_eq!(rights.source_read.identity, plan.source.identity);
        assert!(matches!(&rights.source_read.purpose,
            SourcePurpose::CreatorBoundManaged { principal } if principal == &self.profile.principal));
        assert_eq!(rights.output_create.path, plan.output);
        assert!(rights.output_create.collision_policy.is_no_replace());
        plan
    }

    async fn assert_authority(&self) {
        let current = profile(self.fixture);
        assert!(
            serde_json::to_value(&current).unwrap() == serde_json::to_value(&self.profile).unwrap()
        );
        assert_eq!(
            paired_authority(self.fixture, &current).await,
            self.authority
        );
    }

    async fn command(&self, expected: &str) -> ObservedReport {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            {
                let mut observed = self.fixture.observed_reports.lock().await;
                let position = observed.iter().position(|report| {
                    report.command_id == expected && report.cleanup_params.is_some()
                });
                if let Some(position) = position {
                    let response = observed.remove(position).unwrap();
                    assert!(response.succeeded(), "Chrome {expected} command failed");
                    assert!(response.project_id.is_none() && response.expected_revision.is_none());
                    assert_eq!(response.response["request_id"], response.request_id);
                    return response;
                }
            }
            assert!(
                Instant::now() < deadline,
                "Chrome {expected} response was not observed"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn painted(&self, stage: &str, text: &str) -> (u32, u32) {
        self.painted_panel(stage, text, [1115, 44, 1440, 803])
            .await
            .0
    }

    async fn painted_panel(
        &self,
        stage: &str,
        text: &str,
        bounds: [u32; 4],
    ) -> ((u32, u32), Vec<u8>) {
        let path = self.evidence.join(format!("{stage}.png"));
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let frame = driver(
                self.driver,
                self.base,
                reqwest::Method::GET,
                &format!("{}/screenshot", self.route),
                Value::Null,
            )
            .await;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(frame.as_str().unwrap())
                .unwrap();
            assert!(!bytes.is_empty() && bytes.len() <= 2 * 1024 * 1024);
            std::fs::write(&path, &bytes).unwrap();
            if let Some(point) = project_journey::painted_panel_control(&path, text, bounds).await {
                return (point, bytes);
            }
            assert!(
                Instant::now() < deadline,
                "Chrome cleanup control missing: {text}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl<'a> Reviewed<'a> {
    pub(super) async fn submitted(self, job: &Job) -> Submitted<'a> {
        let mut observation = self.case.command(SUBMIT).await;
        assert_ne!(self.cli_request, observation.request_id);
        assert_ne!(self.chrome_request, observation.request_id);
        let submit: SubmitInput =
            serde_json::from_value(observation.cleanup_params.take().unwrap()).unwrap();
        assert_eq!(submit.plan_id, self.chrome_plan.id);
        assert_eq!(submit.plan_hash, self.chrome_plan.hash);
        let canonical = observation.cleanup_submission.take().unwrap();
        assert_eq!(canonical.command.id, SUBMIT);
        assert_eq!(canonical.request_id, observation.request_id);
        assert!(canonical.replay_scope.is_some() && canonical.idempotency_key.is_some());
        assert_eq!(
            canonical.params,
            json!({"plan_id":submit.plan_id,"plan_hash":submit.plan_hash}),
        );
        let accepted: JobAcceptance =
            serde_json::from_value(observation.response["result"].take()).unwrap();
        assert_eq!(accepted.job_id, job.id);
        assert_eq!(accepted.state, JobState::Queued);
        let authorization: ExecutionAuthorization = self
            .case
            .fixture
            .owner
            .service
            .store
            .get(&format!("job-auth/{}", job.id))
            .unwrap()
            .unwrap();
        assert_eq!(authorization.principal, self.case.profile.principal);
        assert_eq!(
            authorization.profile.as_deref(),
            Some(self.case.profile.id.as_str())
        );
        assert_eq!(authorization.revision, self.case.profile.revision);
        assert_eq!(job.creator, self.case.profile.principal);
        assert_eq!(job.plan.id, self.chrome_plan.id);
        assert_eq!(job.plan.hash, self.chrome_plan.hash);
        assert_eq!(job.plan.output, self.chrome_plan.output);
        let receipt = observation.response["receipt_id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            uuid::Uuid::parse_str(&receipt).unwrap().to_string(),
            receipt
        );
        {
            let mut observed = self.case.fixture.observed_reports.lock().await;
            assert!(
                observed
                    .iter()
                    .all(|report| report.cleanup_params.is_none())
            );
            observed.cleanup = false;
        }
        self.case.assert_authority().await;
        Submitted {
            review: self,
            request: observation.request_id,
            receipt,
            canonical,
        }
    }
}

impl Submitted<'_> {
    pub(super) fn emit(&self, job: &Job, saved_path: &Path) {
        let saved = nw_platform::files::identity(saved_path, &CancellationToken::new()).unwrap();
        let published = job.artifact.as_ref().unwrap();
        assert_eq!(saved.bytes, published.bytes);
        assert_eq!(saved.sha256, published.sha256);
        assert_eq!(saved.sha256, self.review.chrome_plan.source.identity.sha256);
        let mut wasm = crate::web_assets::ASSETS
            .iter()
            .filter(|asset| asset.mime == "application/wasm");
        let namespace = wasm.next().expect("Same-run embedded WASM");
        assert!(wasm.next().is_none());
        let outcome = json!({
            "schema_version":1,
            "scope":"linux_x64_paired_chrome_cli_cleanup_review",
            "cli_execution":"in-process normal argument parser and lowering, separately scoped private client",
            "web_source":crate::web_assets::UI_SOURCE,
            "wasm_sha256":nw_domain::projects::hash(namespace.bytes),
            "authorization":self.review.case.authority,
            "browser_review_request":self.review.chrome_request,
            "cli_review_request":self.review.cli_request,
            "browser_plan_id":self.review.chrome_plan.id,
            "cli_plan_id":self.review.cli_plan_id,
            "plan_sha256":self.review.chrome_plan.hash,
            "normalized_input_sha256":self.review.input_sha256,
            "chrome_submit_request":self.request,
            "chrome_submit_receipt":self.receipt,
            "job_id":job.id,
            "saved":{"sha256":saved.sha256,"bytes":saved.bytes},
            "saved_source_bytes_equal":true,
            "release_qualified":false
        });
        let mut encoded = serde_json::to_vec_pretty(&outcome).unwrap();
        encoded.push(b'\n');
        assert!(encoded.len() <= 8 * 1024);
        retain(
            self.review.case.evidence,
            "chrome-cli-cleanup-parity.v1.json",
            &encoded,
        );
    }

    pub(super) async fn reconnect_completed(&self, job: &Job, saved_path: &Path) {
        let case = &self.review.case;
        let fixture = case.fixture;
        let store = &fixture.owner.service.store;
        let route = case.route;
        let driver_client = case.driver;
        let endpoint = format!("{}/", fixture.endpoint);
        let before = nw_platform::files::identity(saved_path, &CancellationToken::new()).unwrap();
        let retained = job.artifact.as_ref().unwrap();
        assert_eq!(job.state, JobState::Succeeded);
        assert_eq!(before.sha256, retained.sha256);
        assert_eq!(before.bytes, retained.bytes);
        assert_eq!(store.list::<Job>("job/", 2).unwrap().len(), 1);
        self.read_same_receipt(job);
        case.assert_authority().await;

        {
            let mut reports = fixture.observed_reports.lock().await;
            assert!(!reports.cleanup && !reports.cleanup_reconnect && !reports.projects);
            reports.cleanup_reconnect = true;
            reports.cleanup_reconnect_mutation = false;
        }
        driver(
            driver_client,
            case.base,
            reqwest::Method::POST,
            &format!("{route}/url"),
            json!({"url":"about:blank"}),
        )
        .await;
        let retired = Instant::now() + Duration::from_secs(10);
        while !fixture.owner.leases.lock().await.is_empty() {
            assert!(
                Instant::now() < retired,
                "Cleanup tab did not release its original lease"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let closed_job: Job = store
            .get(&format!("job/{}", job.id))
            .unwrap()
            .expect("Cleanup was lost before the browser reopened");
        assert_eq!(closed_job.state, job.state);
        fixture
            .observed_reports
            .lock()
            .await
            .retain(|row| row.command_id != "jobs.list");

        driver(
            driver_client,
            case.base,
            reqwest::Method::POST,
            &format!("{route}/url"),
            json!({"url":endpoint}),
        )
        .await;
        let (read_request, page) = reacquired_jobs(case).await;
        let [row] = page.items.as_slice() else {
            panic!("Reopened Chrome must see the one original completed cleanup");
        };
        assert_eq!(page.schema_version, 1);
        assert_eq!(page.projection, "jobs.summary.v1");
        assert_eq!(page.total_count, 1);
        assert!(page.next_cursor.is_none());
        assert_ne!(read_request, self.request);
        assert_eq!(row.id, job.id);
        assert_eq!(row.state, job.state);
        assert_eq!(row.output_name, JobSummary::from(job).output_name);
        let current = profile(fixture);
        assert_eq!(
            serde_json::to_value(&current).unwrap(),
            serde_json::to_value(&case.profile).unwrap()
        );
        let mut authority = paired_authority(fixture, &current).await;
        let mut original = case.authority.clone();
        assert_ne!(
            authority
                .as_object_mut()
                .unwrap()
                .remove("public_lease_id")
                .unwrap(),
            original
                .as_object_mut()
                .unwrap()
                .remove("public_lease_id")
                .unwrap(),
            "A fresh page must use a new lease under the same original pairing",
        );
        assert_eq!(authority, original);

        let url = driver(
            driver_client,
            case.base,
            reqwest::Method::GET,
            &format!("{route}/url"),
            Value::Null,
        )
        .await;
        assert_eq!(url.as_str(), Some(endpoint.as_str()));
        let ((x, y), _) = case
            .painted_panel(
                "browser-cleanup-reconnected-job",
                "Output details",
                [0, 690, 950, 861],
            )
            .await;
        browser_click(driver_client, case.base, route, x, y).await;
        let (manifest_request, manifest) = reacquired_manifest(case).await;
        assert_ne!(manifest_request, read_request);
        assert_eq!(manifest.job_id, job.id);
        assert_eq!(manifest.plan_id, job.plan.id);
        assert_eq!(manifest.artifact_id, row.artifact_id);
        assert_eq!(manifest.artifact_id, format!("job-{}", job.id));
        assert_eq!(manifest.sha256, retained.sha256);
        assert_eq!(manifest.encoded_byte_count, retained.bytes);
        let (_, png) = case
            .painted_panel(
                "browser-cleanup-reconnected",
                "Verified bytes",
                [0, 250, 450, 445],
            )
            .await;

        {
            let mut reports = fixture.observed_reports.lock().await;
            assert!(
                !reports.cleanup_reconnect_mutation,
                "Reconnect submitted or cancelled a cleanup"
            );
            reports.cleanup_reconnect = false;
            reports.retain(|row| {
                !matches!(row.command_id.as_str(), "jobs.list" | "artifacts.manifest")
            });
        }
        let jobs = store.list::<Job>("job/", 2).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(
            serde_json::to_value(&jobs[0]).unwrap(),
            serde_json::to_value(job).unwrap()
        );
        self.read_same_receipt(job);
        let after = nw_platform::files::identity(saved_path, &CancellationToken::new()).unwrap();
        assert_eq!(after, before);

        let report = json!({
            "schema_version":1,"scope":"linux_x64_chrome_completed_cleanup_reconnect",
            "web_source":crate::web_assets::UI_SOURCE,"release_qualified":false,
            "session":"same_tab_and_origin_without_repairing",
            "original_lease_released":true,"fresh_lease_same_authority":true,"authorization":authority,
            "jobs_list_request":read_request,"submit_request":self.request,"submit_receipt":self.receipt,
            "painted_output_details":{"request":manifest_request,"artifact_id":manifest.artifact_id,
                "sha256":manifest.sha256,"bytes":manifest.encoded_byte_count},
            "job":{"id":row.id,"plan_sha256":job.plan.hash,"state":row.state,"output_name":row.output_name},
            "saved":{"bytes":after.bytes,"sha256":after.sha256},
            "painted_frame":{"sha256":nw_domain::projects::hash(&png),"bytes":png.len()},
        });
        let mut body = serde_json::to_vec_pretty(&report).unwrap();
        body.push(b'\n');
        assert!(body.len() <= 8 * 1024);
        retain(case.evidence, "browser-cleanup-reconnect.v1.json", &body);
    }

    fn read_same_receipt(&self, job: &Job) {
        let case = &self.review.case;
        let outcome = case
            .fixture
            .owner
            .service
            .store
            .replay(
                &case.profile.principal,
                &self.canonical,
                nw_platform::epoch_seconds(),
            )
            .unwrap()
            .expect("Original Chrome cleanup receipt is still durable");
        assert!(outcome.ok && outcome.error.is_none());
        assert_eq!(outcome.request_id, self.request);
        assert_eq!(outcome.receipt_id.as_deref(), Some(self.receipt.as_str()));
        let accepted: JobAcceptance = serde_json::from_value(outcome.result.unwrap()).unwrap();
        assert_eq!(accepted.job_id, job.id);
        assert_eq!(accepted.state, JobState::Queued);
    }
}

async fn reacquired_jobs(case: &Case<'_>) -> (String, SnapshotPage<JobSummary>) {
    let route = case.route;
    let element = driver(
        case.driver,
        case.base,
        reqwest::Method::POST,
        &format!("{route}/element"),
        json!({"using":"css selector","value":"#boot-status"}),
    )
    .await;
    let element = element["element-6066-11e4-a52e-4f735466cecf"]
        .as_str()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let hidden = driver(
            case.driver,
            case.base,
            reqwest::Method::GET,
            &format!("{route}/element/{element}/property/hidden"),
            Value::Null,
        )
        .await;
        if hidden == true {
            let mut reports = case.fixture.observed_reports.lock().await;
            if let Some(position) = reports.iter().position(|row| row.command_id == "jobs.list") {
                let report = reports.remove(position).unwrap();
                assert!(report.succeeded(), "Reopened Chrome jobs.list failed");
                assert_eq!(report.response["request_id"], report.request_id);
                assert!(report.response["receipt_id"].is_null());
                let page = serde_json::from_value(report.response["result"].clone()).unwrap();
                return (report.request_id, page);
            }
        }
        assert!(
            Instant::now() < deadline,
            "Reopened Chrome did not read its original jobs"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn reacquired_manifest(case: &Case<'_>) -> (String, ArtifactManifest) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        {
            let mut reports = case.fixture.observed_reports.lock().await;
            if let Some(position) = reports
                .iter()
                .position(|row| row.command_id == "artifacts.manifest")
            {
                let report = reports.remove(position).unwrap();
                assert!(report.succeeded(), "Reopened Chrome Output details failed");
                assert_eq!(report.response["request_id"], report.request_id);
                assert!(report.response["receipt_id"].is_null());
                let manifest = serde_json::from_value(report.response["result"].clone()).unwrap();
                return (report.request_id, manifest);
            }
        }
        assert!(
            Instant::now() < deadline,
            "Reopened Chrome did not request its output manifest"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn retain(evidence: &Path, name: &str, bytes: &[u8]) {
    let mut file = tempfile::NamedTempFile::new_in(evidence).unwrap();
    file.write_all(bytes).unwrap();
    file.as_file().sync_all().unwrap();
    file.persist_noclobber(evidence.join(name)).unwrap();
}

fn profile(fixture: &Fixture) -> AccessProfile {
    fixture
        .owner
        .service
        .store
        .get("profile/browser")
        .unwrap()
        .unwrap()
}

fn comparable(value: &impl serde::Serialize) -> Value {
    let mut value = serde_json::to_value(value).unwrap();
    let fields = value.as_object_mut().unwrap();
    for field in ["id", "created_at", "expires_at"] {
        fields.remove(field);
    }
    value
}
