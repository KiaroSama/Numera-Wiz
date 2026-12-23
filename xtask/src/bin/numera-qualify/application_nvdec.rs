//! Observe the packaged first-frame NVIDIA route through its normal CLI.
use crate::{
    application_lifecycle::owner::Owner,
    application_nvenc::Route,
    compute::{owner_outcome, string, text},
    owner_case_inputs::packaged_nvdec_binding,
    preflight_contract::{
        PACKAGED_NVDEC_CASES, PACKAGED_NVDEC_CLOCK as CLOCK, PACKAGED_NVDEC_SCOPE as SCOPE,
        PackagedNvdecCase,
    },
    windows::{hash_bytes, hash_file, read_document, run, write_report},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{
    avc_export::NvidiaBinding,
    commands::{Request, Response},
    preview::{self, Frame, nvdec},
    projects::validate_id,
};
use nw_platform::security::{private_directory, write_private};
use serde_json::{Value, json};
use std::{fs, path::Path};

const PROFILE: &str = "decode-restricted";

struct PreviewCase {
    case: &'static PackagedNvdecCase,
    root: &'static str,
    cli_flags: &'static [&'static str],
}

const H264: PreviewCase = PreviewCase {
    case: &PACKAGED_NVDEC_CASES[0],
    root: "nvdec-application",
    cli_flags: &[],
};

const HEVC: PreviewCase = PreviewCase {
    case: &PACKAGED_NVDEC_CASES[1],
    root: "nvdec-hevc-application",
    cli_flags: &["--gpu-profile", "hevc-main"],
};

const AV1: PreviewCase = PreviewCase {
    case: &PACKAGED_NVDEC_CASES[2],
    root: "nvdec-av1-application",
    cli_flags: &["--gpu-profile", "av1-main"],
};

const HEVC_MAIN10: PreviewCase = PreviewCase {
    case: &PACKAGED_NVDEC_CASES[3],
    root: "nvdec-hevc-main10-application",
    cli_flags: &["--gpu-profile", "hevc-main10"],
};

const AV1_MAIN10: PreviewCase = PreviewCase {
    case: &PACKAGED_NVDEC_CASES[4],
    root: "nvdec-av1-main10-application",
    cli_flags: &["--gpu-profile", "av1-main10"],
};

struct Observation<'a> {
    expected: &'a PreviewCase,
    app: &'a Path,
    application_sha256: [u8; 32],
    output: &'a Path,
    fixture: &'a Path,
    fixture_record: &'a Value,
    component_case: &'a Value,
    ffprobe: &'a Path,
    ffmpeg_sha256: &'a str,
    ffprobe_sha256: &'a str,
    device: &'a NvidiaBinding,
}

pub(super) async fn record(
    route: &Route<'_>,
    fixture_record: &Value,
    cases: &[Value],
    manifest: &Value,
    mut custody: Value,
    inputs: &Value,
    inputs_sha256: &str,
) -> Result<()> {
    for (field, suffix) in [
        ("package_sha256", "-windows-x64.zip"),
        (
            "package_verification_sha256",
            "-windows-x64-verification.json",
        ),
    ] {
        let assets = manifest["assets"]
            .as_array()
            .context("Missing candidate assets")?;
        let mut packages = assets.iter().filter(|item| {
            item["name"]
                .as_str()
                .is_some_and(|name| name.ends_with(suffix))
        });
        let digest = string(
            packages.next().context("Missing Windows asset identity")?,
            "sha256",
        )?;
        ensure!(
            packages.next().is_none() && nvdec::valid_sha256(digest),
            "Invalid Windows asset identity"
        );
        custody[field] = json!(digest);
    }
    custody["source_sha"] = manifest["source_sha"].clone();
    custody["application_sha256"] = json!(hex::encode(route.application_sha256));
    custody["profile_sha256"] = manifest["owner_target"]["profile_sha256"].clone();
    record_case(
        route,
        &H264,
        route.fixture,
        fixture_record,
        cases,
        custody.clone(),
        packaged_nvdec_binding(inputs, inputs_sha256, H264.case, fixture_record)?,
    )
    .await?;

    let directory = route
        .fixture
        .parent()
        .context("Missing authenticated fixture directory")?;
    let bytes = read_document(&directory.join("decode-fixtures.json"))?;
    ensure!(
        bytes.len() <= 128 * 1024 && custody["fixtures_sha256"] == hash_bytes(&bytes),
        "The prepared decode corpus does not match the protected manifest"
    );
    let corpus = nw_domain::commands::decode_json(&bytes)?;
    ensure!(
        corpus["schema_version"] == 1 && corpus["candidate_sha256"] == custody["candidate_sha256"],
        "The prepared decode corpus belongs to a different candidate"
    );
    let fixtures = corpus["fixtures"]
        .as_array()
        .context("Missing fixture corpus")?;
    for expected in [&HEVC, &AV1, &HEVC_MAIN10, &AV1_MAIN10] {
        let record = only_case(fixtures, expected.case.fixture_id)?;
        let fixture = directory.join(format!("{}.mkv", expected.case.fixture_id));
        record_case(
            route,
            expected,
            &fixture,
            record,
            cases,
            custody.clone(),
            packaged_nvdec_binding(inputs, inputs_sha256, expected.case, record)?,
        )
        .await?;
    }
    Ok(())
}

fn only_case<'a>(rows: &'a [Value], id: &str) -> Result<&'a Value> {
    let mut found = rows.iter().filter(|value| value["id"] == id);
    let row = found
        .next()
        .with_context(|| format!("Missing prepared NVDEC case {id}"))?;
    ensure!(found.next().is_none(), "Ambiguous prepared NVDEC case {id}");
    Ok(row)
}

async fn record_case(
    route: &Route<'_>,
    expected: &PreviewCase,
    fixture: &Path,
    fixture_record: &Value,
    cases: &[Value],
    custody: Value,
    product_case: Option<Value>,
) -> Result<()> {
    Observation {
        expected,
        app: route.app,
        application_sha256: route.application_sha256,
        output: route.output,
        fixture,
        fixture_record,
        component_case: only_case(cases, expected.case.fixture_id)?,
        ffprobe: &route.bin.join("ffprobe.exe"),
        ffmpeg_sha256: route.ffmpeg_sha256,
        ffprobe_sha256: route.ffprobe_sha256,
        device: &route.device,
    }
    .record(custody, product_case)
    .await
}

impl Observation<'_> {
    async fn record(&self, custody: Value, product_case: Option<Value>) -> Result<()> {
        let (observed, product_case) = match self.exercise().await {
            Ok(observed) => (observed, product_case),
            Err(_) => (
                json!({"status":"supported_but_failed",
                    "reason":"Packaged preview, refusal, clock or native owner settlement did not match"}),
                None,
            ),
        };
        let mut record = json!({
            "schema_version":1, "scope":SCOPE, "case_id":self.expected.case.case_id,
            "identities":custody,
            "fixture_id":self.fixture_record["id"],
            "fixture_sha256":self.fixture_record["encoded"]["sha256"],
            "component_decode_case_id":self.component_case["id"],
            "component_decode_case_sha256":hash_bytes(&serde_json::to_vec(self.component_case)?),
            "ffmpeg_sha256":self.ffmpeg_sha256, "ffprobe_sha256":self.ffprobe_sha256,
            "recorded_epoch_seconds":nw_platform::epoch_seconds(), "observation":observed,
            "qualifies_release":false,
        });
        if let Some(product_case) = product_case {
            record["product_case"] = product_case;
        }
        ensure!(
            serde_json::to_vec_pretty(&record)?.len() < 16 * 1024,
            "Packaged decode report exceeds its output budget"
        );
        write_report(&self.output.join(self.expected.case.report), &record)
    }

    async fn exercise(&self) -> Result<Value> {
        self.check_fixture()?;
        let clock = self.source_clock().await?;
        let root = self.output.join(self.expected.root);
        ensure!(
            !root.try_exists()?,
            "An NVDEC observation root already exists"
        );
        let root = private_directory(&root)?;
        let state = root.join("state");
        let (observed, _) = owner_outcome(
            self.app,
            self.application_sha256,
            &state,
            self.run_cases(&root, &state, clock),
        )
        .await?;
        let observed = observed.and_then(|value| {
            self.check_fixture()?;
            Ok(value)
        });
        let removed = fs::remove_dir_all(&root);
        let value = observed?;
        removed?;
        Ok(value)
    }

    fn check_fixture(&self) -> Result<()> {
        let (bytes, digest) = hash_file(self.fixture)?;
        ensure!(
            self.fixture_record["id"] == self.expected.case.fixture_id
                && self.fixture_record["encoded"]["bytes"] == bytes
                && self.fixture_record["encoded"]["sha256"] == digest
                && self.component_case["id"] == self.expected.case.fixture_id
                && self.component_case["fixture_sha256"] == digest
                && hash_file(self.ffprobe)?.1 == self.ffprobe_sha256,
            "Packaged decode fixture or component no longer matches the preflight"
        );
        Ok(())
    }

    async fn source_clock(&self) -> Result<Value> {
        let args = [
            "-v",
            "error",
            "-threads",
            "1",
            "-select_streams",
            "v:0",
            "-show_streams",
            "-show_frames",
            "-show_entries",
            "stream=index,time_base:frame=stream_index,best_effort_timestamp",
            "-of",
            "json",
            "-protocol_whitelist",
            "file",
            "-f",
            "matroska",
            "-i",
            text(self.fixture)?,
        ]
        .map(String::from);
        let source: Value = serde_json::from_slice(&run(self.ffprobe, &args, 15, 8 * 1024).await?)?;
        let [stream] = source["streams"]
            .as_array()
            .context("Missing source clock stream")?
            .as_slice()
        else {
            anyhow::bail!("Unexpected source clock stream count");
        };
        let frames = source["frames"]
            .as_array()
            .context("Missing decoded source timestamps")?;
        ensure!(
            stream["index"] == 0
                && stream["time_base"] == "1/1000"
                && frames.len() == CLOCK.len()
                && frames.iter().zip(CLOCK).all(|(frame, pts)| {
                    frame["stream_index"] == 0
                        && frame["best_effort_timestamp"].as_i64() == Some(pts)
                }),
            "The exact six-frame Matroska source clock changed"
        );
        Ok(
            json!({"stream_index":0,"frame_index":0,"time_base":"1/1000",
            "decoded_timestamps":CLOCK,"selected_timestamp":CLOCK[0]}),
        )
    }

    async fn register(&self, owner: &Owner<'_>, root: &Path, prefix: &[&str]) -> Result<String> {
        let scope = owner
            .required(&[prefix, &["access", "replay-scope", "create", "--json"]].concat())
            .await?;
        let mut request = Request::query("assets.register", json!({"path":text(self.fixture)?}));
        request.replay_scope = Some(string(&scope, "replay_scope")?.to_owned());
        request.idempotency_key = Some("nvdec-qualification-source".into());
        let file = root.join("register.json");
        write_private(&file, &serde_json::to_vec(&request)?, false)?;
        let result = successful(
            owner,
            &[prefix, &["request", "--file", text(&file)?]].concat(),
            35,
        )
        .await;
        fs::remove_file(file)?;
        let registered = result?;
        ensure!(
            registered.receipt_id.is_some(),
            "Source registration omitted its durable receipt"
        );
        let registered = registered
            .result
            .context("Missing packaged source registration")?;
        let asset = string(&registered, "id")?;
        validate_id(asset)?;
        let stream = &registered["probe"]["streams"][0];
        ensure!(
            registered["identity"]["sha256"] == self.fixture_record["encoded"]["sha256"]
                && stream["index"] == 0
                && stream["kind"] == "video"
                && stream["codec"] == self.expected.case.profile.decoder()
                && registered["probe"]["streams"]
                    .as_array()
                    .is_some_and(|streams| streams.len() == 1),
            "Packaged source registration did not return the exact designated video stream"
        );
        Ok(asset.to_owned())
    }

    fn frame(&self, result: &Value, asset: &str) -> Result<(Frame, Vec<u8>)> {
        let frame: Frame = serde_json::from_value(result.clone())?;
        ensure!(
            frame.asset_id == asset
                && self.fixture_record["encoded"]["sha256"] == frame.source_sha256
                && frame.stream_index == 0
                && frame.frame == 0
                && frame.width == preview::WIDTH
                && frame.height == preview::HEIGHT
                && frame.rgba_base64.len() == 76_800,
            "Packaged preview source, frame or geometry changed"
        );
        let rgba = STANDARD.decode(&frame.rgba_base64)?;
        ensure!(
            rgba.len() == preview::RGBA_BYTES && STANDARD.encode(&rgba) == frame.rgba_base64,
            "Packaged preview did not return one complete canonical RGBA frame"
        );
        Ok((frame, rgba))
    }

    async fn run_cases(&self, root: &Path, state: &Path, source_clock: Value) -> Result<Value> {
        let app_sha256 = hex::encode(self.application_sha256);
        let owner = Owner::open(self.app, &app_sha256, state)?;
        let asset = self.register(&owner, root, &[]).await?;
        let cpu_args = preview_args(&asset, "0");
        let cpu = read(&owner, &cpu_args, 25).await?;
        let (legacy, rgba) = self.frame(&cpu, &asset)?;
        let rgba_sha256 = hash_bytes(&rgba);
        ensure!(
            legacy.native_nvdec.is_none() && cpu == serde_json::to_value(&legacy)?,
            "Legacy CPU preview changed its wire shape"
        );
        let component_passed = self.component_case["status"] == "supported_and_passed";
        if component_passed {
            ensure!(
                self.component_case["codec"] == self.expected.case.profile.decoder()
                    && self.component_case["bit_depth"]
                        == self.expected.case.profile.decoded_surface().bit_depth()
                    && self.component_case["cpu_reference_sha256"]
                        == self.fixture_record["cpu_reference_sha256"]
                    && self.component_case["cuda_frame_sha256"]
                        == self.fixture_record["cpu_reference_sha256"]
                    && self.component_case["decoded_bytes"] == self.fixture_record["decoded_bytes"]
                    && self.component_case["software_surface_rejected"] == true
                    && self.component_case["native_preview_rgba_sha256"] == rgba_sha256,
                "Independent packaged component comparison did not match the application baseline"
            );
        }
        self.check_restrictions(&owner, root, &asset, &rgba).await?;
        let mut observation = self
            .required_preview(&owner, &asset, &cpu, &rgba, component_passed)
            .await?;
        let repeated = read(&owner, &cpu_args, 25).await?;
        ensure!(
            cpu == repeated,
            "CPU preview changed after required-device requests"
        );
        let jobs = owner.required(&["jobs", "list", "--limit", "1"]).await?;
        ensure!(
            jobs["items"].as_array().is_some_and(Vec::is_empty) && jobs["next_cursor"].is_null(),
            "Synchronous preview left a durable job"
        );
        observation["cpu"] =
            json!({"bytes":rgba.len(),"rgba_sha256":rgba_sha256,"legacy_wire":true});
        observation["source_clock"] = source_clock;
        observation["same_packaged_owner_session"] = json!(true);
        observation["component_decode_passed"] = json!(component_passed);
        observation["scoped_required_error_code"] = json!("PERMISSION_DENIED");
        observation["nonfirst_required_error_code"] = json!("INVALID_RANGE");
        Ok(observation)
    }

    async fn check_restrictions(
        &self,
        owner: &Owner<'_>,
        root: &Path,
        asset: &str,
        rgba: &[u8],
    ) -> Result<()> {
        let folder = self.fixture.parent().context("Missing fixture directory")?;
        let scoped = ["--access-profile", PROFILE];
        let profile = owner
            .required(&[
                "access",
                "profiles",
                "create",
                "--name",
                PROFILE,
                "--read-root",
                text(folder)?,
            ])
            .await?;
        ensure!(
            profile["name"] == PROFILE
                && profile["allowed_command_ids"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|id| id == "media.preview_frame")),
            "Scoped preview control has no command permission"
        );
        let scoped_asset = self.register(owner, root, &scoped).await?;
        let cpu = read(
            owner,
            &[scoped.as_slice(), &preview_args(&scoped_asset, "0")].concat(),
            25,
        )
        .await?;
        let (frame, pixels) = self.frame(&cpu, &scoped_asset)?;
        ensure!(
            frame.native_nvdec.is_none() && pixels == rgba,
            "Scoped CPU preview differs"
        );
        let gpu = self.gpu_flags();
        ensure!(
            owner
                .call_preview(
                    &[
                        scoped.as_slice(),
                        &preview_args(&scoped_asset, "0"),
                        gpu.as_slice()
                    ]
                    .concat(),
                    12,
                )
                .await?
                .error
                .is_some_and(|error| error.code == "PERMISSION_DENIED"
                    && error.message
                        == "Required NVIDIA decode must be selected by the local owner"),
            "Scoped preview did not reach local-owner device authorization"
        );
        ensure!(
            owner
                .call_preview(
                    &[preview_args(asset, "1").as_slice(), gpu.as_slice()].concat(),
                    12
                )
                .await?
                .error
                .is_some_and(|error| error.code == "INVALID_RANGE"
                    && error.message
                        == "Required NVIDIA decode admits only the first original frame"),
            "Required preview accepted a frame outside its reviewed profile"
        );
        Ok(())
    }

    fn gpu_flags(&self) -> Vec<&str> {
        ["--gpu-device", self.device.device.as_str()]
            .into_iter()
            .chain(self.expected.cli_flags.iter().copied())
            .collect()
    }

    async fn required_preview(
        &self,
        owner: &Owner<'_>,
        asset: &str,
        cpu: &Value,
        rgba: &[u8],
        component_passed: bool,
    ) -> Result<Value> {
        if !component_passed {
            return Ok(
                json!({"status":"not_run","reason":"Independent component decode did not pass"}),
            );
        }
        let args = [
            preview_args(asset, "0").as_slice(),
            self.gpu_flags().as_slice(),
        ]
        .concat();
        let reply = owner.call_preview(&args, 42).await?;
        if reply
            .error
            .as_ref()
            .is_some_and(|error| error.code == "GPU_ROUTE_UNAVAILABLE")
        {
            return Ok(json!({"status":"supported_but_failed",
                "reason":"The packaged owner could not admit the selected NVIDIA decode route",
                "owner_required_error_code":"GPU_ROUTE_UNAVAILABLE"}));
        }
        ensure!(
            reply.ok,
            "The packaged owner failed the required NVIDIA decode"
        );
        let mut value = reply.result.context("Missing required preview result")?;
        let (frame, pixels) = self.frame(&value, asset)?;
        let proof = frame
            .native_nvdec
            .context("Missing native required preview proof")?;
        let snapshot = hash_bytes(&serde_json::to_vec(self.device)?);
        let digest = hash_bytes(&pixels);
        value
            .as_object_mut()
            .context("Missing required preview object")?
            .remove("native_nvdec");
        ensure!(
            value == *cpu
                && pixels == rgba
                && proof.profile == self.expected.case.profile
                && proof.device == self.device.device
                && proof.device_snapshot_sha256 == snapshot
                && proof.component_sha256 == self.ffmpeg_sha256
                && proof.decoded_surface == self.expected.case.profile.decoded_surface()
                && proof.rgba_sha256 == digest
                && proof.closure.is_closed()
                && proof.closure.graph_sha256 == self.expected.case.graph_sha256,
            "Required preview did not bind the same pixels, selected device, reviewed graph and native closure"
        );
        Ok(json!({"status":"supported_and_passed","gpu":{
            "bytes":pixels.len(),"rgba_sha256":digest,"profile":proof.profile,
            "decoded_surface":proof.decoded_surface,"device_snapshot_sha256":snapshot,
            "native_closure":proof.closure,
        }}))
    }
}

fn preview_args<'a>(asset: &'a str, frame: &'a str) -> [&'a str; 8] {
    [
        "media",
        "preview-frame",
        "--asset",
        asset,
        "--stream",
        "0",
        "--frame",
        frame,
    ]
}

async fn successful(owner: &Owner<'_>, args: &[&str], seconds: u64) -> Result<Response> {
    owner
        .call(args, seconds)
        .await?
        .map_err(|why| anyhow::anyhow!("Unexpected packaged preview-control refusal ({why:?})"))
}

async fn read(owner: &Owner<'_>, args: &[&str], seconds: u64) -> Result<Value> {
    let reply = successful(owner, args, seconds).await?;
    ensure!(
        reply.receipt_id.is_none(),
        "Read-only preview produced a mutation receipt"
    );
    reply
        .result
        .context("Missing packaged preview-control result")
}
