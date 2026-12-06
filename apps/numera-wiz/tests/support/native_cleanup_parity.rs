//! Join the actual native reviewed cleanup and portable CLI before Run.
use super::{click, discovery::NativeOwner, input, query, query_params, screenshot, ui_event};
use crate::{cleanup_parity, fixture, project_workbench::painted_gaps::picture_control};
use nw_domain::{
    commands::{MAX_RESULT_BYTES, decode_json},
    views::{ArtifactView, JobView, PlanReview},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const COMMAND: &str = "streams.clean";
const INVOCATION: &str = "Invocation and identity";
const REVIEW_PANE: [u32; 4] = [1115, 44, 1440, 803];
const OUTPUT_LABEL: [u32; 4] = [263, 610, 313, 711];

pub(crate) struct Review<'a> {
    window: &'a str,
    root: &'a Path,
    evidence: &'a Path,
    owner: NativeOwner,
    portable: bool,
    cli_request: String,
    cli_plan: PlanReview,
    intent_sha256: String,
    output: PathBuf,
}

pub(crate) struct Confirmed<'a> {
    review: Review<'a>,
    gui_plan_id: String,
    gui_request: String,
    submit_after: usize,
}

pub(crate) async fn review<'a>(
    window: &'a str,
    root: &'a Path,
    evidence: &'a Path,
    executable: (&Path, Option<&Path>),
    media: &fixture::Media,
    asset: &Value,
) -> Review<'a> {
    let owner = NativeOwner::read(root);
    let (executable, components) = executable;
    let program = nw_platform::files::identity(executable, &CancellationToken::new()).unwrap();
    assert_eq!(owner.build, program.sha256);
    assert_eq!(owner.registry, nw_domain::commands::registry_fingerprint());
    let output = media
        .directory
        .path()
        .canonicalize()
        .unwrap()
        .join("native-cli-cleanup.mkv");
    assert!(!output.exists());
    let (label_x, label_y) = painted(
        window,
        evidence,
        "native-parity-output-label",
        "Output",
        OUTPUT_LABEL,
    )
    .await;
    click_at(window, (label_x + 76, label_y)).await;
    input(&["key", "--clearmodifiers", "ctrl+a"]).await;
    input(&[
        "type",
        "--clearmodifiers",
        "--delay",
        "1",
        output.to_str().unwrap(),
    ])
    .await;
    screenshot(window, &evidence.join("native-parity-output-typed.png")).await;

    let canonical = serde_json::to_vec(&fixture::rules()).unwrap();
    let mut intent = tempfile::NamedTempFile::new_in(media.directory.path()).unwrap();
    intent.write_all(&canonical).unwrap();
    let before = cursor(root);
    let mut cli = tokio::process::Command::new(executable);
    cli.arg("--data-dir").arg(root);
    if let Some(components) = components {
        cli.arg("--components-dir").arg(components);
    }
    let response = tokio::time::timeout(
        Duration::from_secs(20),
        cli.args([
            "streams",
            "clean",
            "--asset",
            asset["id"].as_str().unwrap(),
            "--out",
            output.to_str().unwrap(),
            "--intent-file",
            intent.path().to_str().unwrap(),
        ])
        .current_dir(root)
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output(),
    )
    .await
    .expect("Native parity CLI review deadline")
    .expect("Matching executable CLI");
    assert!(response.status.success());
    assert!(response.stdout.len() <= MAX_RESULT_BYTES);
    let response = decode_json(&response.stdout).unwrap();
    assert_eq!(response["ok"], true);
    assert!(response["receipt_id"].is_null());
    let cli_request = response["request_id"].as_str().unwrap().to_owned();
    let event = ui_event(root, "command.completed", Some(COMMAND), before).await;
    owner.assert_event(&event);
    assert_eq!(event["fields"]["request_id"], cli_request);
    let plan: PlanReview = serde_json::from_value(response["result"].clone()).unwrap();
    assert_eq!(plan.source.id, asset["id"].as_str().unwrap());
    assert_eq!(
        plan.source_sha256,
        asset["identity"]["sha256"].as_str().unwrap()
    );
    assert_eq!(
        plan.source_path.as_deref(),
        media.source.canonicalize().unwrap().to_str()
    );
    assert_eq!(plan.output_path.as_deref(), output.to_str());
    assert!(!plan.rights_redacted);
    assert_eq!(
        plan.required_rights.as_ref().unwrap().data_root,
        owner.root_id
    );
    assert_eq!(plan.policy_revision, 0);
    assert!(!output.exists());
    Review {
        window,
        root,
        evidence,
        owner,
        portable: components.is_none(),
        cli_request,
        cli_plan: plan,
        intent_sha256: digest(&canonical),
        output,
    }
}

impl<'a> Review<'a> {
    pub(crate) async fn confirm(self, event: &Value) -> Confirmed<'a> {
        self.owner.assert_event(event);
        let gui_request = event["fields"]["request_id"].as_str().unwrap().to_owned();
        assert_ne!(gui_request, self.cli_request);
        assert!(self.owner == NativeOwner::read(self.root));
        let expand = painted(
            self.window,
            self.evidence,
            "native-parity-invocation",
            INVOCATION,
            REVIEW_PANE,
        )
        .await;
        click_at(self.window, expand).await;
        let copy = painted(
            self.window,
            self.evidence,
            "native-parity-copy-id",
            "Copy plan ID",
            REVIEW_PANE,
        )
        .await;
        let mut clipboard = arboard::Clipboard::new().expect("Owned X11 clipboard");
        let sentinel = "Numera Wiz cleanup plan before copy";
        clipboard.set_text(sentinel).unwrap();
        click_at(self.window, copy).await;
        let started = Instant::now();
        let gui_plan_id = loop {
            if let Ok(text) = clipboard.get_text()
                && text != sentinel
            {
                assert_eq!(text.len(), 36);
                assert_eq!(uuid::Uuid::parse_str(&text).unwrap().to_string(), text);
                break text;
            }
            assert!(
                started.elapsed() < Duration::from_secs(8),
                "The real native review did not copy its plan identity"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let native: PlanReview = serde_json::from_value(
            query_params(self.root, "plans.inspect", json!({"id":gui_plan_id}))
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(native.id, gui_plan_id);
        assert_ne!(native.id, self.cli_plan.id);
        assert!(
            semantic_review(&native) == semantic_review(&self.cli_plan),
            "Native and CLI must review the same typed source, destination and cleanup policy"
        );
        assert!(!self.output.exists());
        assert!(self.owner == NativeOwner::read(self.root));
        assert_eq!(
            query(self.root, "jobs.list").await.unwrap()["items"],
            json!([])
        );
        let collapse = painted(
            self.window,
            self.evidence,
            "native-parity-reviewed-plan",
            INVOCATION,
            REVIEW_PANE,
        )
        .await;
        click_at(self.window, collapse).await;
        let submit_after = cursor(self.root);
        Confirmed {
            review: self,
            gui_plan_id,
            gui_request,
            submit_after,
        }
    }
}

impl Confirmed<'_> {
    pub(crate) fn verify_job(
        &self,
        media: &fixture::Media,
        job: &JobView,
        artifact: &ArtifactView,
    ) {
        assert_eq!(job.plan.id, self.gui_plan_id);
        assert_eq!(job.plan.hash, self.review.cli_plan.hash);
        assert_eq!(job.plan.source.id, self.review.cli_plan.source.id);
        assert_eq!(artifact.path.as_deref(), self.review.output.to_str());
        cleanup_parity::assert_copy(
            media,
            &job.plan.resolution,
            &job.plan.source_sha256,
            &self.review.output,
            &artifact.sha256,
            &artifact.bytes,
        );
    }

    pub(crate) async fn retain(self, job: &JobView, saved: &Path) {
        let Review {
            root,
            owner,
            evidence,
            cli_plan,
            portable,
            cli_request,
            intent_sha256,
            ..
        } = self.review;
        let accepted = ui_event(
            root,
            "command.completed",
            Some("jobs.submit"),
            self.submit_after,
        )
        .await;
        owner.assert_event(&accepted);
        assert!(owner == NativeOwner::read(root));
        let receipt = accepted["fields"]["receipt_id"].as_str().unwrap();
        assert!(uuid::Uuid::parse_str(receipt).is_ok());
        let saved = nw_platform::files::identity(saved, &CancellationToken::new()).unwrap();
        let artifact = job.artifact.as_ref().unwrap();
        assert_eq!(saved.sha256, artifact.sha256);
        assert_eq!(saved.bytes, artifact.bytes);
        let rights = serde_json::to_vec(&cli_plan.required_rights).unwrap();
        let reviewed = json!({
            "schema_version":1,"scope":"linux_x64_native_cli_retain_all_cleanup_review",
            "source":std::env::var("NW_SOURCE_SHA").unwrap(),
            "run_id":std::env::var("GITHUB_RUN_ID").unwrap(),
            "run_attempt":std::env::var("GITHUB_RUN_ATTEMPT").unwrap(),
            "portable_executable":portable,
            "owner":{"root_id":owner.root_id,"epoch":owner.epoch,"registry":owner.registry,
                     "principal":owner.principal(),"executable_sha256":owner.build},
            "native_plan_id":self.gui_plan_id,"cli_plan_id":cli_plan.id,"semantic_plan_sha256":cli_plan.hash,
            "selected_source_sha256":cli_plan.source_sha256,"cleanup_fixture_intent_sha256":intent_sha256,
            "output_name":cli_plan.output_name,"planned_absent_output_shared":true,
            "execution_limits":cli_plan.execution_limits,"reviewed_rights_sha256":digest(&rights),
            "request_ids":{"native_review":self.gui_request,"cli_review":cli_request,
                           "native_submit":accepted["fields"]["request_id"]},
            "native_job":{"id":job.id,"receipt_id":receipt,"state":job.state},
            "native_picker_saved":{"sha256":saved.sha256,"bytes":saved.bytes},
            "release_qualified":false
        });
        let mut bytes = serde_json::to_vec_pretty(&reviewed).unwrap();
        bytes.push(b'\n');
        assert!(bytes.len() <= 8 * 1024);
        let mut pending = tempfile::NamedTempFile::new_in(evidence).unwrap();
        pending.write_all(&bytes).unwrap();
        pending.as_file().sync_all().unwrap();
        pending
            .persist_noclobber(evidence.join("native-cleanup-cli-parity.v1.json"))
            .unwrap();
    }
}

fn semantic_review(plan: &PlanReview) -> Value {
    let mut value = serde_json::to_value(plan).unwrap();
    let fields = value.as_object_mut().unwrap();
    for incidental in ["id", "created_at", "expires_at"] {
        fields.remove(incidental);
    }
    value
}

fn cursor(root: &Path) -> usize {
    fs::read_to_string(root.join("logs/owner.jsonl"))
        .unwrap()
        .lines()
        .count()
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

async fn click_at(window: &str, point: (u32, u32)) {
    click(window, &point.0.to_string(), &point.1.to_string()).await;
}

async fn painted(
    window: &str,
    evidence: &Path,
    stage: &str,
    label: &str,
    bounds: [u32; 4],
) -> (u32, u32) {
    let path = evidence.join(format!("{stage}.png"));
    let started = Instant::now();
    loop {
        screenshot(window, &path).await;
        if let Some(pointer) = picture_control(&path, &[label], bounds).await {
            return pointer;
        }
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "Native cleanup control missing: {label}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
