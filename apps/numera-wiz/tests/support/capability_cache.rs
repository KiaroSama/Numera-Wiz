//! Candidate-bound observations of the owner capability cache and software encode reviews.
use super::Cli;
use nw_domain::commands::Request;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[path = "../../../../test-support/hosted_fixture_receipt.rs"]
mod hosted_fixture_receipt;

const LOG_LIMIT: u64 = 2 * 1024 * 1024;
const CPU_PLAN_REQUEST: &str = "hosted-f14-explicit-cpu-review";
const AUTO_PLAN_REQUEST: &str = "hosted-default-auto-review";
const SENTINELS: [&[u8]; 2] = [b"unrelated owner setting\n", b"unrelated external cache\n"];

#[derive(serde::Deserialize)]
struct CacheOwnerRecord {
    epoch: String,
    port: u16,
    bearer: String,
}

pub(super) struct OwnerCacheLease {
    owner: CacheOwnerRecord,
    id: String,
    client: reqwest::Client,
}

impl OwnerCacheLease {
    pub(super) async fn acquire(cli: &Cli) -> Self {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(4))
            .build()
            .unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        for _ in 0..3 {
            // Inspect attaches the CLI to a live owner without populating the cache.
            cli.query("capabilities.inspect", json!({"scope":"components"}))
                .await;
            let lease = Self {
                owner: read_owner(cli),
                id: id.clone(),
                client: client.clone(),
            };
            // A short CLI request can finish just as the idle owner drains.
            if lease.change(false).await {
                return lease;
            }
        }
        panic!("Could not retain the private owner for capability cache observations");
    }

    pub(super) async fn release(self, cli: &Cli) {
        assert_eq!(
            read_owner(cli).epoch,
            self.owner.epoch,
            "Capability cache comparisons require one retained owner epoch",
        );
        assert!(self.change(true).await, "Private owner lease was lost");
    }

    async fn change(&self, release: bool) -> bool {
        let Ok(reply) = self
            .client
            .post(format!(
                "http://127.0.0.1:{}/internal/lease",
                self.owner.port
            ))
            .bearer_auth(&self.owner.bearer)
            .json(&json!({"id":self.id,"release":release}))
            .send()
            .await
        else {
            return false;
        };
        let status = reply.status();
        let accepted: Value = reply.json().await.unwrap();
        if status == reqwest::StatusCode::SERVICE_UNAVAILABLE
            && accepted["error"]["code"] == "OWNER_STOPPING"
        {
            return false;
        }
        assert!(
            status.is_success(),
            "Private owner lease failed with {status}"
        );
        assert_eq!(accepted["ok"], true, "Private owner lease not acknowledged");
        true
    }
}

fn read_owner(cli: &Cli) -> CacheOwnerRecord {
    let record = nw_platform::security::read_private(&cli.data.join("runtime/owner.json"), 4096)
        .expect("Read the protected capability fixture owner record");
    serde_json::from_slice(&record).expect("Decode the protected capability fixture owner record")
}

pub(super) struct LogBoundary {
    prefix: Vec<u8>,
    loss_counters: [String; 3],
}

pub(super) struct Reviewed {
    plan: Value,
    unrelated: [PathBuf; 2],
    software_probe_stages: usize,
    rejected_namespace_code: String,
    observed_process_preparations: usize,
}

fn log(cli: &Cli) -> Vec<u8> {
    let path = cli.data.join("logs/owner.jsonl");
    let bytes = nw_platform::security::read_private(&path, LOG_LIMIT).unwrap();
    assert!(bytes.len() <= LOG_LIMIT as usize);
    // A concurrent final write may not yet have reached its record delimiter.
    let complete = bytes.iter().rposition(|byte| *byte == b'\n').unwrap() + 1;
    bytes[..complete].to_vec()
}

async fn loss_counters(cli: &Cli) -> [String; 3] {
    let status = cli.query("logs.status", json!({})).await;
    assert_eq!(status["configured"], true);
    assert_eq!(status["writer_healthy"], true);
    ["dropped_records", "omitted_records", "write_failures"]
        .map(|name| status[name].as_str().unwrap().to_owned())
}

fn completion(fields: &Value, request_id: &str) -> bool {
    fields["message"] == "command.completed"
        && fields["command"] == "media.encode"
        && fields["request_id"] == request_id
        && fields["ok"] == true
}

fn codec(args: &[String], name: &str) -> bool {
    args.windows(2).any(|pair| pair == ["-c:v", name])
}

fn gpu_preparation(fields: &Value, args: &[String]) -> bool {
    fields["program"].as_str().is_some_and(|program| {
        Path::new(program)
            .file_stem()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("nvidia-smi"))
    }) || args
        .windows(2)
        .any(|pair| pair[0] == "-hwaccel" && pair[1] != "none")
        || args.iter().any(|arg| {
            arg.contains("_nvenc")
                || arg.contains("_cuvid")
                || arg.contains("hwupload")
                || matches!(arg.as_str(), "-init_hw_device" | "-filter_hw_device")
        })
}

fn observed_stage(fields: &Value) -> Option<Vec<String>> {
    assert_ne!(
        fields["message"], "stage.prepared.private",
        "Unexpected private preparation in the CPU-only capability window"
    );
    if fields["message"] != "stage.prepared" {
        return None;
    }
    let args: Vec<String> = serde_json::from_str(fields["argv"].as_str().unwrap()).unwrap();
    assert!(!gpu_preparation(fields, &args));
    Some(args)
}

fn digest(path: &Path) -> String {
    nw_platform::files::identity(path, &CancellationToken::new())
        .unwrap()
        .sha256
}

impl LogBoundary {
    pub(super) async fn begin(cli: &Cli) -> Self {
        Self {
            loss_counters: loss_counters(cli).await,
            prefix: log(cli),
        }
    }

    pub(super) async fn review_cpu_plan(
        self,
        cli: &Cli,
        asset: &str,
        directory: &Path,
        capability: &Value,
    ) -> Reviewed {
        let unrelated = [
            cli.data.join("independent-owner-setting.json"),
            directory.join("independent-capability-cache.json"),
        ];
        for (path, bytes) in unrelated.iter().zip(SENTINELS) {
            assert!(!path.exists());
            fs::write(path, bytes).unwrap();
        }
        let output = directory.join("forced-cpu-review.mp4");
        let mut request = Request::query(
            "media.encode",
            json!({
                "asset_id":asset, "output":output,
                "settings":{
                    "video_stream":0, "codec":"mpeg4", "container":"mp4", "quantizer":4,
                    "preset":"balanced", "audio":{"kind":"drop"}, "compute":{"mode":"cpu_only"}
                }
            }),
        );
        request.request_id = CPU_PLAN_REQUEST.into();
        let response = cli.raw(&request).await;
        assert_eq!(response["ok"], true, "{response}");
        assert!(response["receipt_id"].is_null());
        let plan = response["result"].clone();
        assert_eq!(plan["avc_export"]["compute"]["mode"], "cpu_only");
        assert!(plan["nvidia_binding"].is_null());
        assert_eq!(plan["ffmpeg"]["sha256"], capability["ffmpeg"]["sha256"]);
        assert_eq!(plan["ffprobe"]["sha256"], capability["ffprobe"]["sha256"]);
        let argv: Vec<String> = serde_json::from_value(plan["argv_template"].clone()).unwrap();
        assert!(codec(&argv, "mpeg4") && !gpu_preparation(&Value::Null, &argv));
        assert!(!output.exists());

        let (software_probe_stages, observed_process_preparations) =
            self.observe_review(cli, CPU_PLAN_REQUEST).await;
        assert_eq!(software_probe_stages, 2);
        assert!(observed_process_preparations >= software_probe_stages);

        let auto_boundary = Self::begin(cli).await;
        let auto_output = directory.join("default-auto-review.mp4");
        let mut request = Request::query(
            "media.encode",
            json!({
                "asset_id":asset, "output":auto_output,
                "settings":{
                    "video_stream":0, "codec":"mpeg4", "container":"mp4", "quantizer":4,
                    "preset":"balanced", "audio":{"kind":"drop"}
                }
            }),
        );
        request.request_id = AUTO_PLAN_REQUEST.into();
        let response = cli.raw(&request).await;
        assert_eq!(response["ok"], true, "{response}");
        assert!(response["receipt_id"].is_null());
        let auto_plan = &response["result"];
        assert!(auto_plan["avc_export"].get("compute").is_none());
        assert!(auto_plan["nvidia_binding"].is_null());
        for key in ["source_sha256", "ffmpeg", "ffprobe"] {
            assert_eq!(auto_plan[key], plan[key]);
        }
        assert_eq!(
            auto_plan["resolution"]["reasons"],
            json!([
                "Encode an original SDR picture using mpeg4 and the reviewed CPU preset. No equivalent GPU export route has been qualified for these settings."
            ])
        );
        let argv: Vec<String> = serde_json::from_value(auto_plan["argv_template"].clone()).unwrap();
        assert!(codec(&argv, "mpeg4") && !gpu_preparation(&Value::Null, &argv));
        assert!(!auto_output.exists());
        auto_boundary.observe_review(cli, AUTO_PLAN_REQUEST).await;

        let wrong_namespace = cli
            .raw(&Request::query(
                "capabilities.clear",
                json!({"namespace":"unrelated","fingerprint":capability["fingerprint"]}),
            ))
            .await;
        assert_eq!(wrong_namespace["error"]["code"], "VALIDATION_ERROR");
        let rejected_namespace_code = wrong_namespace["error"]["code"]
            .as_str()
            .unwrap()
            .to_owned();
        // The caller has not submitted its explicit device query. Check the
        // whole window, including the default and namespace refusal checkpoints.
        let bytes = log(cli);
        let window = bytes.strip_prefix(self.prefix.as_slice()).unwrap();
        for line in window
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            let row: Value = serde_json::from_slice(line).unwrap();
            let _ = observed_stage(&row["fields"]);
        }
        assert_eq!(loss_counters(cli).await, self.loss_counters);
        Reviewed {
            plan,
            unrelated,
            software_probe_stages,
            observed_process_preparations,
            rejected_namespace_code,
        }
    }

    async fn observe_review(&self, cli: &Cli, request_id: &str) -> (usize, usize) {
        // The completion marker follows this request's child preparations in
        // the owner log. Reject evidence on queue loss or log replacement.
        let observed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let bytes = log(cli);
                let window = bytes.strip_prefix(self.prefix.as_slice()).unwrap();
                let mut prepared = 0;
                let mut software = 0;
                for line in window
                    .split(|byte| *byte == b'\n')
                    .filter(|line| !line.is_empty())
                {
                    let row: Value = serde_json::from_slice(line).unwrap();
                    let fields = &row["fields"];
                    if completion(fields, request_id) {
                        return (software, prepared);
                    }
                    if let Some(args) = observed_stage(fields) {
                        prepared += 1;
                        software += usize::from(codec(&args, "ffv1"));
                    }
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("Observe the encode review completion in the protected owner log");
        assert_eq!(loss_counters(cli).await, self.loss_counters);
        observed
    }
}

impl Reviewed {
    pub(super) async fn retain(
        self,
        cli: &Cli,
        capability: &Value,
        devices: &Value,
        wrong_fingerprint: &Value,
        exact_fingerprint: &Value,
        after_clear: &Value,
    ) {
        let inspected = cli
            .query("plans.inspect", json!({"id":self.plan["id"]}))
            .await;
        assert_eq!(inspected, self.plan);
        let unrelated_sha256 = self
            .unrelated
            .iter()
            .zip(SENTINELS)
            .map(|(path, original)| {
                assert_eq!(fs::read(path).unwrap(), original);
                digest(path)
            })
            .collect::<Vec<_>>();
        let ffmpeg = cli.components.join("ffmpeg");
        let ffprobe = cli.components.join("ffprobe");
        assert_eq!(capability["ffmpeg"]["sha256"], digest(&ffmpeg));
        assert_eq!(capability["ffprobe"]["sha256"], digest(&ffprobe));
        assert_eq!(wrong_fingerprint["cleared"], false);
        assert_eq!(exact_fingerprint["cleared"], true);
        assert!(after_clear["advertised"].is_null());
        assert_eq!(after_clear["cpu_round_trip"], "unknown");
        assert_eq!(after_clear["hardware"], "unknown");
        assert!(after_clear["nvenc"].is_null());
        assert_eq!(devices["hardware"], "unavailable");
        hosted_fixture_receipt::emit(
            "owner-capability-cache",
            &ffmpeg,
            &ffprobe,
            json!([
                {
                    "source_case":"F14-C",
                    "scope":"linux_owner_component_namespace",
                    "component_fingerprint":capability["fingerprint"],
                    "namespace":"components",
                    "wrong_namespace_error":self.rejected_namespace_code,
                    "wrong_fingerprint_cleared":wrong_fingerprint["cleared"],
                    "exact_fingerprint_cleared":exact_fingerprint["cleared"],
                    "after_clear_cpu_round_trip":after_clear["cpu_round_trip"],
                    "unchanged_unrelated_file_sha256":unrelated_sha256,
                    "retained_plan_sha256":inspected["hash"],
                    "retained_source_sha256":inspected["source_sha256"]
                },
                {
                    "source_case":"F14-D",
                    "scope":"linux_fixture_forced_component_refresh_and_mpeg4_review",
                    "application_sha256":digest(Path::new(env!("CARGO_BIN_EXE_numera-wiz"))),
                    "fixture_sha256":self.plan["source_sha256"],
                    "plan_sha256":self.plan["hash"],
                    "compute":self.plan["avc_export"]["compute"]["mode"],
                    "reviewed_encoder":"mpeg4",
                    "forced_software_round_trip":capability["cpu_round_trip"],
                    "software_round_trip_preparations":self.software_probe_stages,
                    "process_preparations_observed":self.observed_process_preparations,
                    "observed_gpu_preparations_before_explicit_request":0,
                    "explicit_devices_request_hardware":devices["hardware"]
                }
            ]),
        );
    }
}
