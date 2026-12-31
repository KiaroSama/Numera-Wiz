//! Repository automation. Ordinary validation is executed by hosted CI.
use anyhow::{Context, Result, bail, ensure};
mod browser_e2e;
#[cfg(windows)]
mod build_windows_msi;
mod ci_host;
mod desktop_cpu_observation;
mod hosted_fixture_receipts;
mod hygiene;
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod linux_portable;
mod owner_case_inputs;
mod owner_preflight;
mod package;
mod preflight_contract;
mod project_compatibility;
mod release_evidence;
mod toolchain_capture;
mod web;
#[cfg(windows)]
mod windows_component;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};
fn main() -> std::process::ExitCode {
    nw_platform::init_logging();
    match run() {
        Ok(()) => {
            tracing::info!("Automation completed");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!(detail = %error, "Automation failed");
            std::process::ExitCode::FAILURE
        }
    }
}
fn run() -> Result<()> {
    let task = std::env::args().nth(1).unwrap_or_else(|| "help".into());
    tracing::info!(%task,"Starting repository automation");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("workspace root")?;
    tracing::debug!(root=%root.display(),"Resolved automation workspace");
    match task.as_str() {
        "verify-research" => verify_research(root),
        "schemas" => schemas(root),
        "release-gate" => release_gate(root),
        "release-qualification-ledger" => release_evidence::write_qualification_ledger(root),
        #[cfg(target_os = "linux")]
        "assemble-release-evidence" => release_evidence::assemble(root),
        "verify-partial-capability-claims" => release_evidence::verify_partial_capability(root),
        "release-source-obligations" => release_evidence::write_source_obligations(root),
        "release-candidate-coverage" => release_evidence::write_candidate_coverage(root),
        "collect-hosted-fixture-receipts" => hosted_fixture_receipts::collect(root),
        "build-fixture-profile" => build_fixture_profile(root),
        "build-web" => web::build(root),
        "browser-e2e" => browser_e2e::run(root, std::env::args().skip(2).collect()),
        #[cfg(windows)]
        "build-windows-msi" => build_windows_msi::run(root, std::env::args().skip(2).collect()),
        "package-development" => package::development(root),
        "record-ci-evidence" => package::evidence(root),
        "prepare-project-compatibility" => project_compatibility::prepare(root),
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        "prepare-mf7-cpu-fixture" => {
            owner_case_inputs::mf7_fixture::run(std::env::args_os().skip(2))
        }
        "import-owner-preflight" => owner_preflight::import(),
        "prepare-owner-qualification-plan" => owner_preflight::prepare_qualification_plan(),
        "ci-linux-dependencies" => ci_host::linux_dependencies(),
        "capture-linux-toolchain" => toolchain_capture::run(root),
        "build-standard-linux-profile" => toolchain_capture::bootstrap(root),
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        "build-standard-linux-arm64-profile" => toolchain_capture::bootstrap_arm64(root),
        #[cfg(all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))]
        "package-standard-linux-application" => linux_portable::build(root),
        #[cfg(all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))]
        "prepare-browser-preview-components" => linux_portable::prepare_browser_preview(root),
        #[cfg(all(windows, target_arch = "x86_64"))]
        "build-standard-windows-profile" => windows_component::x64::build(root),
        #[cfg(all(windows, target_arch = "aarch64"))]
        "build-standard-windows-arm64-profile" => windows_component::arm64::build(root),
        "help" => {
            println!(
                "xtask verify-research | schemas | release-gate | release-source-obligations | build-fixture-profile | build-web | package-development | prepare-project-compatibility | record-ci-evidence | ci-linux-dependencies <desktop|browser|native> | capture-linux-toolchain [--self-check] | build-standard-linux-profile"
            );
            println!("xtask release-qualification-ledger <evidence-directory>");
            #[cfg(target_os = "linux")]
            println!("xtask assemble-release-evidence <verified-staging-directory>");
            println!("xtask verify-partial-capability-claims <partial-report>");
            println!("xtask release-candidate-coverage <staging-directory>");
            println!("xtask collect-hosted-fixture-receipts <staging-directory>");
            #[cfg(all(windows, target_arch = "x86_64"))]
            println!("xtask build-standard-windows-profile");
            #[cfg(all(windows, target_arch = "aarch64"))]
            println!("xtask build-standard-windows-arm64-profile");
            #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
            println!("xtask build-standard-linux-arm64-profile");
            #[cfg(all(
                target_os = "linux",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ))]
            println!(
                "xtask package-standard-linux-application | prepare-browser-preview-components"
            );
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            println!(
                "xtask prepare-mf7-cpu-fixture <runtime-bin> <portable-receipt> <new-output-directory>"
            );
            println!("xtask prepare-owner-qualification-plan <staging-directory>");
            Ok(())
        }
        _ => bail!("Unknown task: {task}"),
    }
}
fn verify_research(root: &Path) -> Result<()> {
    hygiene::verify(root)?;
    release_evidence::self_check()?;
    hosted_fixture_receipts::self_check()?;
    let pack = root.join("docs/research-pack");
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(pack.join("research-pack-manifest.json"))?)?;
    let rows = manifest["files"].as_array().context("manifest files")?;
    owner_preflight::self_check()?;
    check_nvenc_output_buffers()?;
    for row in rows {
        let name = row["path"].as_str().context("manifest path")?;
        let relative = PathBuf::from(name);
        if relative.is_absolute()
            || relative
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            bail!("Unsafe manifest path: {name}");
        }
        let bytes =
            fs::read(pack.join(relative)).with_context(|| format!("Read archive member {name}"))?;
        let digest = hex::encode(Sha256::digest(&bytes));
        if row["bytes"].as_u64() != Some(bytes.len() as u64)
            || row["sha256"].as_str() != Some(digest.as_str())
        {
            bail!("Research integrity mismatch: {name}");
        }
    }
    tracing::info!(
        files = rows.len(),
        external = manifest["external_files"].as_array().map_or(0, Vec::len),
        "Retained research members match original hashes; external source bytes are not repository contents or runtime evidence"
    );
    Ok(())
}
fn check_nvenc_output_buffers() -> Result<()> {
    use preflight_contract::{NvencOutputBuffers, nvenc_output_buffers};

    let marker =
        "[h264_nvenc @ 000002a156dc5240] numera_nvenc_output_buffers_v1 slots=4 async_depth=3";
    let log = format!("Input #0, matroska\r\n{marker}\r\nOutput #0, matroska\r\n");
    ensure!(
        nvenc_output_buffers(&log, log.len() as u64)
            == Some(NvencOutputBuffers {
                slots: 4,
                async_depth: 3
            }),
        "The exact complete NVENC allocation diagnostic should be observed"
    );
    let boundary = format!(
        "[vost#0:0/h264_nvenc @ 1234] {}\n",
        marker
            .replace("000002a156dc5240", "0x1234")
            .replace("slots=4 async_depth=3", "slots=64 async_depth=0")
    );
    ensure!(
        nvenc_output_buffers(&boundary, boundary.len() as u64)
            == Some(NvencOutputBuffers {
                slots: 64,
                async_depth: 0
            }),
        "A complete parent-context diagnostic can report the bounded slot and depth edges"
    );
    ensure!(
        nvenc_output_buffers(&log, log.len() as u64 + 1).is_none()
            && nvenc_output_buffers(marker, marker.len() as u64).is_none(),
        "The NVENC allocation diagnostic must be complete"
    );
    for invalid in [
        "No encoder diagnostic\n".into(),
        format!("{marker}\n{marker}\n"),
        format!("{marker}\n{}\n", marker.replace("slots=4", "slots=5")),
        format!("{}{log}", " ".repeat(4096)),
        log.replace("h264_nvenc", "hevc_nvenc"),
        log.replace("000002a156dc5240", "non-pointer"),
        log.replace("slots=4", "slots=0"),
        log.replace("slots=4", "slots=65"),
        log.replace("slots=4", "slots=04"),
        log.replace("async_depth=3", "async_depth=4"),
        log.replace("async_depth=3", "async_depth=+2"),
        log.replace("async_depth=3", "async_depth=3 extra"),
    ] {
        ensure!(
            nvenc_output_buffers(&invalid, invalid.len() as u64).is_none(),
            "An unusable encoder diagnostic cannot supply effective allocation evidence"
        );
    }
    Ok(())
}
fn schemas(root: &Path) -> Result<()> {
    let path = root.join("docs/generated");
    fs::create_dir_all(&path)?;
    fs::write(
        path.join("commands.json"),
        serde_json::to_vec_pretty(&nw_domain::commands::active_registry())?,
    )?;
    fs::write(
        path.join("request.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::commands::Request))?,
    )?;
    fs::write(
        path.join("streams-clean.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::mux::CleanIntent))?,
    )?;
    fs::write(
        path.join("artifact-transfer.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::artifacts::ArtifactChunk))?,
    )?;
    fs::write(
        path.join("artifact-manifest.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(
            nw_domain::artifacts::ArtifactManifest
        ))?,
    )?;
    fs::write(
        path.join("media-observation.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(
            nw_domain::preview::InlineObservation
        ))?,
    )?;
    fs::write(
        path.join("execution-plan.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::records::Plan))?,
    )?;
    fs::write(
        path.join("plan-review.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::views::PlanReview))?,
    )?;
    fs::write(
        path.join("cleanup-limits.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::execution::CleanupLimits))?,
    )?;
    fs::write(
        path.join("stage-progress.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::execution::StageProgress))?,
    )?;
    fs::write(
        path.join("remux-progress.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::execution::RemuxProgress))?,
    )?;
    fs::write(
        path.join("cleanup-batch-input.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::batches::CleanBatchInput))?,
    )?;
    fs::write(
        path.join("cleanup-batch-plan.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::batches::BatchPlan))?,
    )?;
    fs::write(
        path.join("cleanup-batch-review.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::batches::BatchPlanReview))?,
    )?;
    fs::write(
        path.join("cleanup-batch-result.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(nw_domain::batches::BatchResult))?,
    )?;
    fs::write(
        path.join("migration-plan.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(
            nw_domain::maintenance::MigrationPlan
        ))?,
    )?;
    fs::write(
        path.join("migration-record.schema.json"),
        serde_json::to_vec_pretty(&schemars::schema_for!(
            nw_domain::maintenance::MigrationRecord
        ))?,
    )?;
    tracing::info!("Generated schemas from authoritative Rust types");
    Ok(())
}
fn release_gate(root: &Path) -> Result<()> {
    release_evidence::validate(root, &tracked_completion(root)?)
}

fn tracked_completion(root: &Path) -> Result<Vec<serde_json::Value>> {
    let ledger: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("docs/development/completion.json"))?)?;
    let rows = ledger["records"].as_array().context("completion records")?;
    for (prefix, count) in [("R", 22), ("F", 15), ("CD", 34), ("WP", 12)] {
        for index in 1..=count {
            let id = format!("{prefix}{index:02}");
            let matches = rows.iter().filter(|row| row["subject_id"] == id).count();
            if matches != 1 {
                bail!("Release requires exactly one evidence record for {id}");
            }
        }
    }
    Ok(rows.clone())
}

fn build_fixture_profile(root: &Path) -> Result<()> {
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        bail!("This source build belongs in GitHub CI");
    }
    let source = root.join("target/fixture-ffmpeg-src");
    let output = root.join("target/fixture-components");
    let flags = [
        "--disable-doc",
        "--disable-debug",
        "--disable-network",
        "--disable-autodetect",
        "--disable-everything",
        "--disable-x86asm",
        "--enable-ffmpeg",
        "--enable-ffprobe",
        "--enable-protocol=file,pipe,fd",
        "--enable-zlib",
        "--enable-demuxer=matroska,mov,wav,srt,nut,rawvideo,ffmetadata,image_png_pipe,image_jpeg_pipe,gif",
        // The pcm_s16le configure component registers the s16le muxer.
        "--enable-muxer=matroska,mov,mp4,null,rawvideo,pcm_s16le,nut,wav,streamhash,framehash,image2pipe,srt,gif",
        "--enable-encoder=ffv1,mpeg4,pcm_s16le,pcm_f32le,pcm_f64le,rawvideo,png,mjpeg,gif",
        "--enable-decoder=ffv1,h264,mpeg4,pcm_s16le,pcm_f32le,subrip,wrapped_avframe,rawvideo,png,mjpeg,gif",
        "--enable-bsf=pcm_rechunk,setts",
        "--enable-parser=png,mjpeg,gif,h264",
        "--enable-indev=lavfi",
        "--enable-filter=testsrc2,sine,anull,null,aformat,format,aresample,scale,pad,setsar,select,color,trim,reverse,loop,setpts,settb,concat,anullsrc,atrim,asettb,asetpts,setparams,adelay,amix,fps,astats,loudnorm,volume,split,psnr,ssim,showinfo,sidedata,metadata,scdet,lutrgb,curves,shuffleplanes,overlay,hflip,vflip,histogram,waveform,vectorscope,signalstats,geq,drawbox,palettegen,paletteuse,erosion,dilation",
        "--enable-swscale",
        "--enable-swresample",
    ];
    let mut configure = std::process::Command::new("sh");
    configure
        .current_dir(&source)
        .arg("configure")
        .args(flags)
        .arg(format!("--prefix={}", output.display()));
    tracing::info!(argv=?configure,"Preparing the CI-only FFmpeg fixture build");
    if !configure.status()?.success() {
        bail!("FFmpeg fixture configure failed");
    }
    for arguments in [["-j2"].as_slice(), ["install"].as_slice()] {
        let mut make = std::process::Command::new("make");
        make.current_dir(&source).args(arguments);
        tracing::info!(argv=?make,"Running fixture build stage");
        if !make.status()?.success() {
            bail!("FFmpeg fixture build stage failed");
        }
    }
    tracing::warn!(
        "WARNING: This limited fixture component profile is not the required standard distribution profile"
    );
    Ok(())
}
