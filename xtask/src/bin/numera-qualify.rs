//! Candidate-bound NVIDIA capability preflight for the owner's Windows x64 PC.

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/application_contender.rs"]
mod application_contender;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/application_lifecycle.rs"]
mod application_lifecycle;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/application_nvdec.rs"]
mod application_nvdec;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/application_nvenc.rs"]
mod application_nvenc;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/application_window.rs"]
mod application_window;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "../preflight_contract.rs"]
mod preflight_contract;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "../owner_case_inputs.rs"]
mod owner_case_inputs;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/case_inputs.rs"]
mod case_inputs;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/decode.rs"]
mod decode;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/compute.rs"]
mod compute;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/nvenc.rs"]
mod nvenc;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/overlap.rs"]
mod overlap;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/wddm_worker.rs"]
mod wddm_worker;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/wddm_report.rs"]
mod wddm_report;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "numera-qualify/proof_files.rs"]
mod proof_files;
#[cfg(all(windows, target_arch = "x86_64"))]
mod windows {
    use crate::proof_files::MIB;
    pub(super) use crate::proof_files::{hash_bytes, hash_file, read_document, write_report};
    use crate::{
        application_contender, application_lifecycle, application_nvenc, application_window,
        case_inputs, compute, decode, nvenc, overlap, owner_case_inputs,
        preflight_contract as policy,
    };
    use anyhow::{Context, Result, ensure};
    use nw_domain::avc_export::{NvidiaBinding, NvidiaDeviceId};
    use nw_domain::capabilities::{CapabilityReport, Observation};
    use serde_json::{Value, json};
    use std::{
        env, fs,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };
    use tokio_util::sync::CancellationToken;

    const PROBE: [&str; 5] = ["media", "capabilities", "refresh", "--force", "--devices"];
    const OS_QUERY: &str = r#"
        $ErrorActionPreference = 'Stop'
        $os = Get-CimInstance Win32_OperatingSystem
        $system = Get-CimInstance Win32_ComputerSystem
        [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
        [ordered]@{
            os = $os.Caption
            os_build = [int]$os.BuildNumber
            os_sku = [int]$os.OperatingSystemSKU
            cpu = (Get-CimInstance Win32_Processor | ForEach-Object Name) -join '; '
            ram_bytes = $system.TotalPhysicalMemory
        } | ConvertTo-Json -Compress
    "#;

    struct Candidate {
        manifest: Value,
        package: Value,
        executable: PathBuf,
        executable_sha256: [u8; 32],
    }

    fn candidate(manifest_path: &Path, expected: &str, application: &Path) -> Result<Candidate> {
        let manifest_bytes = read_document(manifest_path)?;
        ensure!(
            hash_bytes(&manifest_bytes) == expected,
            "Candidate manifest checksum mismatch"
        );
        let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
        ensure!(
            manifest["schema_version"] == 1
                && manifest["owner_target"]["platform"] == "windows-x64",
            "Candidate manifest does not name a Windows x64 owner payload"
        );
        let assets = manifest["assets"]
            .as_array()
            .context("Missing candidate assets")?;
        let mut packages = assets.iter().filter(|asset| {
            asset["name"]
                .as_str()
                .is_some_and(|name| name.ends_with("-windows-x64-verification.json"))
        });
        let verified = packages
            .next()
            .context("Missing Windows x64 verification identity")?;
        ensure!(
            packages.next().is_none(),
            "Ambiguous Windows x64 verification identity"
        );
        let package_bytes = read_document(&application.join("portable-package.json"))?;
        ensure!(
            verified["bytes"] == package_bytes.len() as u64
                && verified["sha256"] == hash_bytes(&package_bytes),
            "Windows x64 verification file checksum mismatch"
        );
        let package: Value = serde_json::from_slice(&package_bytes)?;
        ensure!(
            package["source"] == manifest["source_sha"]
                && package["target"] == "x86_64-pc-windows-msvc",
            "Windows package does not match the candidate source or target"
        );
        let executable = application.join("numera-wiz.exe");
        let (bytes, sha256) = hash_file(&executable)?;
        ensure!(
            package["executable"]["bytes"] == bytes
                && package["executable"]["sha256"] == sha256
                && manifest["owner_target"]["application_sha256"] == sha256,
            "Numera Wiz executable checksum mismatch"
        );
        let mut executable_sha256 = [0; 32];
        hex::decode_to_slice(&sha256, &mut executable_sha256)?;
        Ok(Candidate {
            manifest,
            package,
            executable,
            executable_sha256,
        })
    }

    pub(super) async fn run(
        program: &Path,
        args: &[String],
        seconds: u64,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let output = nw_platform::process::run(
            program,
            args,
            Duration::from_secs(seconds),
            limit,
            CancellationToken::new(),
        )
        .await
        .map_err(|error| anyhow::anyhow!("Bounded command failed ({})", error.code))?;
        Ok(output.stdout)
    }

    pub(super) fn nvidia_program() -> Result<PathBuf> {
        let system32 =
            PathBuf::from(env::var_os("SystemRoot").context("Missing Windows system root")?)
                .join("System32");
        let nvidia = system32.join("nvidia-smi.exe");
        let nvidia = if nvidia.is_file() {
            nvidia
        } else {
            PathBuf::from(env::var_os("ProgramW6432").context("Missing native Program Files path")?)
                .join("NVIDIA Corporation/NVSMI/nvidia-smi.exe")
        };
        ensure!(nvidia.is_file(), "NVIDIA driver's nvidia-smi was not found");
        Ok(nvidia)
    }

    async fn device() -> Result<(Value, NvidiaBinding)> {
        let system32 =
            PathBuf::from(env::var_os("SystemRoot").context("Missing Windows system root")?)
                .join("System32");
        let powershell = system32.join("WindowsPowerShell/v1.0/powershell.exe");
        let args = ["-NoProfile", "-NonInteractive", "-Command", OS_QUERY].map(String::from);
        let mut identity: Value =
            serde_json::from_slice(&run(&powershell, &args, 30, 8192).await?)?;
        ensure!(
            identity["os_build"]
                .as_u64()
                .is_some_and(|build| build >= policy::MIN_BUILD)
                && identity["os_sku"] == policy::OS_SKU,
            "This preflight requires Windows 11 Enterprise"
        );
        let nvidia = nvidia_program()?;
        let args = [
            "--query-gpu=name,memory.total,driver_version,uuid",
            "--format=csv,noheader,nounits",
        ]
        .map(String::from);
        let devices = String::from_utf8(run(&nvidia, &args, 15, 8192).await?)?;
        let mut lines = devices.lines().filter(|line| !line.trim().is_empty());
        let device = lines.next().context("No NVIDIA device was reported")?;
        ensure!(
            lines.next().is_none(),
            "The default NVIDIA device is ambiguous"
        );
        let fields: Vec<&str> = device.split(',').map(str::trim).collect();
        let [name, memory, driver, uuid] = fields.as_slice() else {
            anyhow::bail!("Unexpected NVIDIA device observation");
        };
        let memory: u64 = memory.parse()?;
        ensure!(
            *name == policy::GPU && (policy::MIN_VRAM..=policy::MAX_VRAM).contains(&memory),
            "The NVIDIA device does not match the RTX 4070 Ti 12 GB owner policy"
        );
        ensure!(
            !driver.is_empty()
                && driver.len() <= 32
                && driver
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'.'),
            "Invalid NVIDIA driver identity"
        );
        identity["gpu"] = json!(name);
        identity["reported_vram_mib"] = json!(memory);
        identity["driver"] = json!(driver);
        let binding = NvidiaBinding {
            device: NvidiaDeviceId::parse(uuid)?,
            driver: (*driver).to_owned(),
            memory_mib: memory,
        };
        Ok((identity, binding))
    }

    fn match_component(candidate: &Candidate, name: &str, digest: &str) -> Result<()> {
        let files = candidate.package["component"]["files"]
            .as_array()
            .context("Missing component bundle identities")?;
        let path = format!("bin/{name}.exe");
        let mut matches = files.iter().filter(|item| item["path"] == path);
        let identity = matches
            .next()
            .context("Missing expected runtime component")?;
        ensure!(
            matches.next().is_none() && identity["sha256"] == digest,
            "Runtime component checksum does not match the candidate"
        );
        Ok(())
    }

    fn outcome(observation: Observation) -> &'static str {
        match observation {
            Observation::Exercised => "supported_and_passed",
            Observation::Failed => "supported_but_failed",
            Observation::Unavailable => "unavailable_on_this_device",
            Observation::Unknown => "not_run",
        }
    }

    fn path_arg(
        args: &mut impl Iterator<Item = std::ffi::OsString>,
        name: &str,
    ) -> Result<PathBuf> {
        Ok(PathBuf::from(
            args.next().with_context(|| format!("Missing {name}"))?,
        ))
    }

    fn digest_arg(args: &mut impl Iterator<Item = std::ffi::OsString>) -> Result<String> {
        let digest = args
            .next()
            .context("Missing expected manifest SHA-256")?
            .into_string()
            .map_err(|_| anyhow::anyhow!("Manifest SHA-256 must use UTF-8"))?;
        ensure!(
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')),
            "Expected a lowercase SHA-256 digest"
        );
        Ok(digest)
    }

    pub(super) async fn run_app(app: &Path, root: &Path, command: &[&str]) -> Result<Value> {
        let root = root
            .to_str()
            .context("Application root must have a UTF-8 path")?;
        let args = ["--data-dir", root]
            .into_iter()
            .chain(command.iter().copied())
            .map(String::from)
            .collect::<Vec<_>>();
        let response: Value = serde_json::from_slice(&run(app, &args, 180, MIB as usize).await?)?;
        ensure!(
            response["ok"] == true,
            "Candidate application boundary returned an error"
        );
        response
            .get("result")
            .cloned()
            .context("Missing candidate response")
    }

    fn admitted_components(
        candidate: &Candidate,
        root: &Path,
        report: &CapabilityReport,
    ) -> Result<PathBuf> {
        match_component(candidate, "ffmpeg", &report.ffmpeg.sha256)?;
        match_component(candidate, "ffprobe", &report.ffprobe.sha256)?;
        let files = candidate.package["component"]["files"]
            .as_array()
            .context("Missing exact component files")?;
        ensure!(
            !files.is_empty() && files.len() <= 128,
            "Invalid runtime component count"
        );
        let mut records = Vec::with_capacity(files.len());
        for file in files {
            let path = file["path"]
                .as_str()
                .context("Missing relative runtime component path")?;
            let (group, name) = path
                .split_once('/')
                .context("Invalid runtime component path")?;
            ensure!(
                matches!(group, "bin" | "fonts")
                    && !name.is_empty()
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
                    && name != "."
                    && name != "..",
                "Invalid embedded component filename"
            );
            let bytes = file["bytes"]
                .as_u64()
                .context("Invalid runtime component length")?;
            let digest = file["sha256"]
                .as_str()
                .context("Invalid runtime component digest")?;
            records.push((path, bytes, digest));
        }
        records.sort_unstable();
        let identity = records
            .iter()
            .map(|(path, bytes, digest)| format!("{path}\t{bytes}\t{digest}\n"))
            .collect::<String>();
        let profile = root
            .join("embedded-media")
            .join(hash_bytes(identity.as_bytes()));
        ensure!(
            profile.canonicalize()? == profile,
            "Embedded runtime profile path was redirected"
        );
        for (path, size, expected) in records {
            let (bytes, actual) = hash_file(&profile.join(path))?;
            ensure!(
                bytes == size && actual == expected,
                "Materialized runtime component identity changed"
            );
        }
        Ok(profile.join("bin"))
    }

    pub async fn prepare_fixtures() -> Result<()> {
        ensure!(
            env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
            "Fixture production belongs in GitHub Actions"
        );
        let mut args = env::args_os().skip(2);
        let manifest = path_arg(&mut args, "candidate manifest")?;
        let expected = digest_arg(&mut args)?;
        let application = path_arg(&mut args, "extracted Windows package")?;
        let output = path_arg(&mut args, "new fixture directory")?;
        let state = path_arg(&mut args, "new fixture build data root")?;
        let contender = args.next().map(PathBuf::from);
        ensure!(
            args.next().is_none(),
            "Unexpected fixture preparation argument"
        );
        let candidate = candidate(&manifest, &expected, &application.canonicalize()?)?;
        fs::create_dir(&state)?;
        let state = state.canonicalize()?;
        let report: CapabilityReport =
            serde_json::from_value(run_app(&candidate.executable, &state, &PROBE[..4]).await?)?;
        ensure!(
            report.cpu_round_trip == Observation::Exercised,
            "Packaged CPU baseline did not pass"
        );
        let bin = admitted_components(&candidate, &state, &report)?;
        fs::create_dir(&output)?;
        decode::prepare(
            &bin.join("ffmpeg.exe"),
            &bin.join("ffprobe.exe"),
            &output.canonicalize()?,
            &expected,
        )
        .await?;
        case_inputs::prepare(&output, &candidate.manifest, &expected)?;
        if let Some(contender) = contender {
            fs::create_dir(&contender)?;
            application_contender::prepare(
                &bin,
                &contender.canonicalize()?,
                &expected,
                &candidate.manifest,
                &report,
            )
            .await?;
        }
        Ok(())
    }

    pub fn write_preflight_policy() -> Result<()> {
        let mut args = env::args_os().skip(2);
        let path = path_arg(&mut args, "new preflight policy output")?;
        ensure!(
            args.next().is_none(),
            "Unexpected preflight policy argument"
        );
        write_report(&path, &policy::policy())
    }

    pub async fn run_preflight() -> Result<()> {
        let mut args = env::args_os().skip(1);
        let manifest = path_arg(&mut args, "owner bundle manifest")?;
        let bundle_digest = digest_arg(&mut args)?;
        let application = path_arg(&mut args, "extracted Windows package")?;
        let output = path_arg(&mut args, "new report directory")?;
        let contender_path = args.next().map(PathBuf::from);
        ensure!(args.next().is_none(), "Unexpected preflight argument");
        let bundle_root = manifest
            .parent()
            .context("Missing owner bundle directory")?;
        let bundle_bytes = read_document(&manifest)?;
        ensure!(
            hash_bytes(&bundle_bytes) == bundle_digest,
            "Owner bundle manifest checksum mismatch"
        );
        let bundle: Value = serde_json::from_slice(&bundle_bytes)?;
        ensure!(
            bundle["schema_version"] == 1 && bundle["scope"] == policy::SCOPE,
            "Unexpected owner bundle manifest"
        );
        let expected = bundle["candidate_sha256"]
            .as_str()
            .context("Missing candidate manifest digest")?;
        let candidate = candidate(
            &bundle_root.join("candidate-manifest.json"),
            expected,
            &application.canonicalize()?,
        )?;
        let (_, harness) = hash_file(&env::current_exe()?)?;
        ensure!(
            bundle["harness_sha256"] == harness
                && bundle["source_sha"] == candidate.manifest["source_sha"],
            "Owner harness identity does not match the candidate"
        );
        let fixtures_root = bundle_root.join("fixtures").canonicalize()?;
        let fixtures_digest = bundle["decode_fixtures_sha256"]
            .as_str()
            .context("Missing decode fixture manifest digest")?;
        let fixtures = decode::load_fixtures(&fixtures_root, expected, fixtures_digest)?;
        let policy_bytes = read_document(&bundle_root.join("owner-preflight-policy.json"))?;
        let device_policy_sha256 = hash_bytes(&policy_bytes);
        ensure!(
            bundle["device_policy_sha256"] == device_policy_sha256
                && serde_json::from_slice::<Value>(&policy_bytes)? == policy::policy(),
            "Owner preflight policy differs from the compiled source"
        );
        let inputs = owner_case_inputs::authenticate(bundle_root, &candidate.manifest, &bundle)?;
        let (device, nvidia_binding) = device().await?;
        let device_sha256 = hash_bytes(&serde_json::to_vec(&device)?);

        fs::create_dir(&output).context("Create a new preflight report directory")?;
        let output = output.canonicalize()?;
        let state = output.join("application-state");
        let clock = Instant::now();
        let report: CapabilityReport =
            serde_json::from_value(run_app(&candidate.executable, &state, &PROBE).await?)?;
        let bin = admitted_components(&candidate, &state, &report)?;
        let nvenc = report
            .nvenc
            .as_ref()
            .context("Missing NVIDIA encode case observations")?;
        let mut cases = vec![
            json!({"id": policy::PROBES[0], "status": outcome(report.cpu_round_trip)}),
            json!({"id": policy::PROBES[1], "status": outcome(nvenc.h264_nvenc)}),
            json!({"id": policy::PROBES[2], "status": outcome(nvenc.hevc_nvenc)}),
        ];
        cases.extend(
            decode::exercise(
                decode::Runtime {
                    app: &candidate.executable,
                    state: &state,
                    ffmpeg: &bin.join("ffmpeg.exe"),
                    ffprobe: &bin.join("ffprobe.exe"),
                },
                &fixtures_root,
                &fixtures,
            )
            .await?,
        );
        let gpu_encode = if nvenc.h264_nvenc == Observation::Exercised {
            nvenc::exercise(
                &bin.join("ffmpeg.exe"),
                &bin.join("ffprobe.exe"),
                &fixtures_root,
                &output,
            )
            .await
            .unwrap_or_else(|error| {
                eprintln!("Component GPU preflight: {error:#}");
                json!({
                    "id":policy::COMPONENT_ENCODE,
                    "status":"supported_but_failed",
                    "reason":"The fixed component encode or independent verification failed"
                })
            })
        } else {
            json!({
                "id":policy::COMPONENT_ENCODE,
                "status":"not_run","reason":"The prerequisite application NVENC availability probe did not pass"
            })
        };
        let single_encode_passed = gpu_encode["status"] == "supported_and_passed";
        cases.push(gpu_encode);
        let (overlap_cases, wddm_observation) = if single_encode_passed {
            let overlap_fixture = fixtures.first().context("Missing H.264 fixture identity")?;
            overlap::exercise(
                &bin.join("ffmpeg.exe"),
                &bin.join("ffprobe.exe"),
                &fixtures_root,
                &output,
                &nvidia_binding,
                (&report.ffmpeg.sha256, &harness),
                overlap_fixture,
            )
            .await
            .unwrap_or_else(|error| {
                eprintln!("Component overlap preflight: {error:#}");
                (
                    [
                        json!({"id":overlap::CANCELLATION_CASE,"status":"supported_but_failed",
                        "reason":"The fixed component overlap or its cancellation checks failed"}),
                        json!({"id":overlap::DEVICE_MEMORY_CASE,"status":"not_run",
                        "reason":"The supervised overlap did not complete its verification"}),
                    ],
                    None,
                )
            })
        } else {
            ([overlap::CANCELLATION_CASE, overlap::DEVICE_MEMORY_CASE].map(|id| json!({
                "id":id,"status":"not_run","reason":"The prerequisite single NVENC profile did not pass"
            })), None)
        };
        cases.extend(overlap_cases);
        let (cpu, cpu_reference) = compute::exercise(
            &candidate.executable,
            candidate.executable_sha256,
            &fixtures_root,
            &output,
            &bin,
            &report,
            &fixtures[0],
        )
        .await;
        let fixture = decode::h264_fixture(&fixtures_root);
        let fixture_sha256 = fixtures[0]["encoded"]["sha256"]
            .as_str()
            .context("Missing candidate H.264 fixture digest")?;
        let route = application_nvenc::Route {
            app: &candidate.executable,
            application_sha256: candidate.executable_sha256,
            fixture: &fixture,
            fixture_sha256,
            output: &output,
            bin: &bin,
            ffmpeg_sha256: &report.ffmpeg.sha256,
            ffprobe_sha256: &report.ffprobe.sha256,
            device: nvidia_binding,
        };
        let application_nvenc =
            if nvenc.h264_nvenc == Observation::Exercised {
                route.exercise().await.unwrap_or_else(|_| json!({
                "status":"supported_but_failed",
                "reason":"Packaged application NVENC review, submission, or verification failed"
            }))
            } else {
                let (status, reason) = if nvenc.h264_nvenc == Observation::Unavailable {
                    (
                        "unavailable_on_this_device",
                        "The H.264 NVENC prerequisite is unavailable",
                    )
                } else {
                    ("not_run", "The H.264 NVENC prerequisite did not pass")
                };
                json!({"status":status,"reason":reason})
            };
        write_report(
            &output.join("owner-application-nvenc-observation.json"),
            &json!({
                "schema_version":1,"scope":application_nvenc::SCOPE,"case_id":application_nvenc::CASE,
                "candidate_sha256":expected,"bundle_manifest_sha256":bundle_digest,
                "application_sha256":candidate.manifest["owner_target"]["application_sha256"],
                "profile_sha256":candidate.manifest["owner_target"]["profile_sha256"],
                "harness_sha256":harness,"fixtures_sha256":fixtures_digest,
                "device_sha256":device_sha256,"device_policy_sha256":device_policy_sha256,
                "ffmpeg_sha256":report.ffmpeg.sha256,"ffprobe_sha256":report.ffprobe.sha256,
                "recorded_epoch_seconds":nw_platform::epoch_seconds(),"observation":application_nvenc,
                "qualifies_release":false
            }),
        )?;
        let contender = contender_path
            .as_deref()
            .map(|path| {
                let manifest_sha = bundle["application_fixtures_sha256"]
                    .as_str()
                    .context("Missing authenticated contender manifest digest")?;
                application_contender::authenticate(
                    path,
                    manifest_sha,
                    expected,
                    &candidate.manifest,
                    &report,
                )
            })
            .transpose();
        let lifecycle = match &contender {
            Err(_) => json!({"status":"supported_but_failed", "reason":"The contender fixture failed candidate verification"}),
            Ok(None) => json!({"status":"not_run", "reason":"The authenticated contender fixture was not provided"}),
            Ok(Some(contender)) if nvenc.h264_nvenc == Observation::Exercised => {
                application_lifecycle::exercise(&route, contender).await.unwrap_or_else(|_| json!({
                    "status":"supported_but_failed", "reason":"Could not settle and observe both packaged owner roots"
                }))
            }
            Ok(Some(_)) => json!({"status":"not_run", "reason":"The H.264 NVENC prerequisite did not pass"}),
        };
        let contender = contender.as_ref().ok().and_then(Option::as_ref);
        let native_window = application_window::observe(
            &candidate.executable,
            &candidate.executable_sha256,
            &output,
        );
        let passed = cases
            .iter()
            .all(|case| case["status"] == "supported_and_passed")
            && cpu["status"] == "supported_and_passed";
        let report_path = output.join("owner-preflight.json");
        write_report(
            &report_path,
            &json!({
                "schema_version": 1,
                "scope": policy::SCOPE,
                "candidate_sha256": expected,
                "bundle_manifest_sha256": bundle_digest,
                "application_sha256": candidate.manifest["owner_target"]["application_sha256"],
                "profile_sha256": candidate.manifest["owner_target"]["profile_sha256"],
                "harness_sha256": harness,
                "decode_fixtures_sha256": fixtures_digest,
                "device": device,
                "device_sha256": device_sha256,
                "device_policy_sha256": device_policy_sha256,
                "recorded_epoch_seconds": nw_platform::epoch_seconds(),
                "elapsed_ms": clock.elapsed().as_millis(),
                "ffmpeg": {"bytes": report.ffmpeg.bytes, "sha256": report.ffmpeg.sha256},
                "ffprobe": {"bytes": report.ffprobe.bytes, "sha256": report.ffprobe.sha256},
                "cases": cases,
                "native_cpu_compute": cpu
            }),
        )?;
        let (report_bytes, report_digest) = hash_file(&report_path)?;
        let receipt_path = output.join("owner-preflight-receipt.json");
        write_report(
            &receipt_path,
            &json!({
                "schema_version": 1, "scope": policy::SCOPE,
                "candidate_sha256": expected, "bundle_manifest_sha256": bundle_digest,
                "report": {"name": "owner-preflight.json", "bytes": report_bytes, "sha256": report_digest},
                "all_observed_cases_passed": passed
            }),
        )?;
        let receipt_digest = hash_file(&receipt_path)?.1;
        let receipt_family = json!({
            "source_sha":candidate.manifest["source_sha"], "candidate_sha256":expected,
            "owner_preflight_receipt_sha256":receipt_digest, "owner_preflight_report_sha256":report_digest,
            "bundle_manifest_sha256":bundle_digest, "application_sha256":candidate.manifest["owner_target"]["application_sha256"],
            "profile_sha256":candidate.manifest["owner_target"]["profile_sha256"], "harness_sha256":harness,
        });
        if crate::wddm_report::record(
            &output,
            receipt_family.clone(),
            fixture_sha256,
            &report.ffmpeg.sha256,
            &device_sha256,
            &device_policy_sha256,
            wddm_observation,
        )
        .is_err()
        {
            eprintln!("Unable to retain the supplemental WDDM observation.");
        }
        let native_receipt = case_inputs::bind(
            receipt_family.clone(),
            &bundle,
            &inputs,
            "supplemental_native_window",
        );
        application_window::record(&output, native_window, native_receipt)?;
        let cpu_receipt = case_inputs::bind(receipt_family, &bundle, &inputs, "cpu_reference");
        compute::record_reference(&output, cpu_reference, cpu_receipt)?;
        write_report(
            &output.join("owner-application-nvenc-lifecycle-observation.json"),
            &json!({
                "schema_version":1, "scope":application_lifecycle::SCOPE, "case_id":application_lifecycle::CASE,
                "source_sha":candidate.manifest["source_sha"], "candidate_sha256":expected,
                "owner_preflight_receipt_sha256":receipt_digest,
                "owner_preflight_report_sha256":report_digest,
                "bundle_manifest_sha256":bundle_digest, "application_sha256":candidate.manifest["owner_target"]["application_sha256"],
                "profile_sha256":candidate.manifest["owner_target"]["profile_sha256"], "harness_sha256":harness,
                "fixtures_sha256":fixtures_digest, "short_fixture_sha256":fixture_sha256,
                "contender_manifest_sha256":contender.map(|input| &input.manifest_sha256),
                "contender_sha256":contender.map(|input| &input.sha256),
                "device_sha256":device_sha256, "device_policy_sha256":device_policy_sha256,
                "ffmpeg_sha256":report.ffmpeg.sha256, "ffprobe_sha256":report.ffprobe.sha256,
                "recorded_epoch_seconds":nw_platform::epoch_seconds(), "observation":lifecycle, "qualifies_release":false,
            }),
        )?;
        crate::application_nvdec::record(
            &route, &fixtures[0], &cases, &candidate.manifest,
            json!({
                "candidate_sha256":expected,"bundle_manifest_sha256":bundle_digest,
                "owner_preflight_receipt_sha256":hash_file(&receipt_path)?.1,"owner_preflight_report_sha256":report_digest,
                "harness_sha256":harness,"fixtures_sha256":fixtures_digest,"device_sha256":device_sha256,"device_policy_sha256":device_policy_sha256
            }),
        ).await?;
        ensure!(
            passed,
            "A preflight route did not pass; observations are in owner-preflight.json"
        );
        Ok(())
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    if mode.as_deref() == Some(std::ffi::OsStr::new(wddm_worker::WORKER_MODE)) {
        return wddm_worker::run(args);
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--version")) && args.next().is_none() {
        println!("numera-qualify {}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    let result = match mode.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("--prepare-decode-fixtures") => windows::prepare_fixtures().await,
        Some("--write-preflight-policy") => windows::write_preflight_policy(),
        _ => windows::run_preflight().await,
    };
    match result {
        Ok(()) => {
            println!("Completed the requested qualification step.");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Qualification preflight failed: {error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn main() -> std::process::ExitCode {
    eprintln!("Numera Wiz's owner qualification preflight requires Windows x64.");
    std::process::ExitCode::FAILURE
}
