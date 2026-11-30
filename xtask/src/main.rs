//! Repository automation. Ordinary validation is executed by hosted CI.
use anyhow::{Context, Result, bail};
mod ci_host;
mod hygiene;
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod linux_portable;
#[cfg(target_os = "macos")]
mod macos_component;
mod package;
mod project_compatibility;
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
            tracing::error!(%error,"Automation failed");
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
        "build-fixture-profile" => build_fixture_profile(root),
        "build-web" => web::build(root),
        "package-development" => package::development(root),
        "record-ci-evidence" => package::evidence(root),
        "prepare-project-compatibility" => project_compatibility::prepare(root),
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
        #[cfg(target_os = "macos")]
        "build-standard-macos-profile" => macos_component::build(root),
        #[cfg(windows)]
        "build-standard-windows-profile" => windows_component::build(root),
        #[cfg(all(windows, target_arch = "aarch64"))]
        "build-standard-windows-arm64-profile" => windows_component::arm64::build(root),
        "help" => {
            println!(
                "xtask verify-research | schemas | release-gate | build-fixture-profile | build-web | package-development | prepare-project-compatibility | record-ci-evidence | ci-linux-dependencies <desktop|browser|native> | capture-linux-toolchain [--self-check] | build-standard-linux-profile"
            );
            #[cfg(windows)]
            println!("xtask build-standard-windows-profile");
            #[cfg(all(windows, target_arch = "aarch64"))]
            println!("xtask build-standard-windows-arm64-profile");
            #[cfg(target_os = "macos")]
            println!("xtask build-standard-macos-profile");
            #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
            println!("xtask build-standard-linux-arm64-profile");
            #[cfg(all(
                target_os = "linux",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ))]
            println!(
                "xtask package-standard-linux-application | prepare-browser-preview-components"
            );
            Ok(())
        }
        _ => bail!("Unknown task: {task}"),
    }
}
fn verify_research(root: &Path) -> Result<()> {
    hygiene::verify(root)?;
    let pack = root.join("docs/research-pack");
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(pack.join("research-pack-manifest.json"))?)?;
    let rows = manifest["files"].as_array().context("manifest files")?;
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
    for row in rows.iter().filter(|row| row["status"] == "qualified") {
        let evidence = row["evidence"]
            .as_array()
            .context("Qualified record requires actual evidence")?;
        if evidence.is_empty() {
            bail!("Qualified record has no evidence: {}", row["subject_id"]);
        }
        for item in evidence {
            let run = item["ci_run_url"]
                .as_str()
                .context("Actual CI run URL required")?;
            if !run.starts_with("https://github.com/KiaroSama/Numera-Wiz/actions/runs/") {
                bail!("Invalid CI evidence origin");
            }
            let hash = item["artifact_sha256"]
                .as_str()
                .context("Exact artifact hash required")?;
            if hash.len() != 64
                || !hash.bytes().all(|b| b.is_ascii_hexdigit())
                || hash == "0".repeat(64)
            {
                bail!("Invalid artifact hash");
            }
            if item["asserted_domain"].as_str().is_none_or(str::is_empty)
                || item["observed_outcome"].as_str().is_none_or(str::is_empty)
            {
                bail!("Evidence requires domain and observed outcome");
            }
        }
    }
    let pending = rows
        .iter()
        .filter(|row| row["status"] != "qualified")
        .count();
    if pending > 0 {
        tracing::warn!(
            pending,
            "WARNING: Required release evidence remains incomplete"
        );
        bail!("Release blocked by {pending} incomplete requirement/workflow records");
    }
    if rows.is_empty() {
        bail!("An empty ledger cannot qualify a release");
    }
    Ok(())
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
        "--enable-demuxer=matroska,mov,wav,srt,nut,rawvideo,ffmetadata,image_png_pipe,image_jpeg_pipe",
        "--enable-muxer=matroska,mov,mp4,null,rawvideo,pcm_s16le,nut,wav,streamhash,image2pipe",
        "--enable-encoder=ffv1,mpeg4,pcm_s16le,pcm_f32le,pcm_f64le,rawvideo,png,mjpeg",
        "--enable-decoder=ffv1,mpeg4,pcm_s16le,pcm_f32le,subrip,wrapped_avframe,rawvideo,png,mjpeg",
        "--enable-bsf=pcm_rechunk",
        "--enable-parser=png,mjpeg",
        "--enable-indev=lavfi",
        "--enable-filter=testsrc2,sine,anull,null,aformat,format,aresample,scale,pad,setsar,select,color,trim,setpts,settb,concat,anullsrc,atrim,asettb,asetpts,setparams,adelay,amix,fps,astats,loudnorm,volume,split,psnr,ssim,showinfo,sidedata",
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
