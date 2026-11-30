//! Native hosted ARM64 media build and corresponding-source archive.
use super::{bootstrap, process, standard_linux};
use crate::package::{digest, retain_failure, source};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const PLATFORM: &str = "linux/arm64";
const LABEL: &str = "linux-arm64";
const IMAGE: &str = "docker.io/library/ubuntu@sha256:cd04f18ea6639206fcecf4c148bde909cd08098e1d0569117c2af59242059558";
const COMPONENT: &str = "linux-arm64-ffmpeg-component.tar.gz";
const CORRESPONDING: &str = "corresponding-source.tar";

fn text<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value[field]
        .as_str()
        .with_context(|| format!("Missing ARM64 component field {field}"))
}

fn signed_source_indexes(directory: &Path) -> Result<Command> {
    let list = directory.join("sources.list");
    let indexes = directory.join("lists");
    fs::create_dir_all(indexes.join("partial"))?;
    let sources = ["noble", "noble-updates", "noble-security"]
        .map(|suite| {
            format!(
                "deb-src [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] https://ports.ubuntu.com/ubuntu-ports/ {suite} main restricted universe multiverse\n"
            )
        })
        .concat();
    fs::write(&list, sources)?;
    let mut apt = process::command("/usr/bin/apt-get");
    apt.arg("-o")
        .arg(format!("Dir::Etc::sourcelist={}", list.display()))
        .args(["-o", "Dir::Etc::sourceparts=-"])
        .arg("-o")
        .arg(format!("Dir::State::lists={}", indexes.display()))
        .args([
            "-o",
            "Dir::Cache::pkgcache=",
            "-o",
            "Dir::Cache::srcpkgcache=",
            "-o",
            "Acquire::Languages=none",
            "-o",
            "Acquire::Retries=2",
            "-o",
            "APT::Update::Error-Mode=any",
        ]);
    Ok(apt)
}

fn source_archive(
    build: &Value,
    inputs: &Path,
    delivery: &Path,
    ffmpeg: &Value,
    deadline: Instant,
) -> Result<Value> {
    let provenance = build["runtime"]["package_provenance"]
        .as_object()
        .context("Missing ARM64 library provenance")?;
    let mut packages = BTreeSet::new();
    for item in provenance.values().chain([&build["font"]["provenance"]]) {
        let name = text(item, "source")?;
        let version = text(item, "source_version")?;
        ensure!(
            name.len() <= 128
                && !name.is_empty()
                && !name.starts_with('-')
                && name.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".+-".contains(&byte)
                })
                && version.len() <= 128
                && !version.is_empty()
                && version
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b".:+~-".contains(&byte)),
            "Unexpected Ubuntu source package identity"
        );
        packages.insert(format!("{name}={version}"));
    }
    ensure!(
        (1..=127).contains(&packages.len()),
        "Unexpected ARM64 corresponding-source package count"
    );

    let directory = inputs.join("corresponding-source");
    fs::create_dir(&directory)?;
    let mut apt = signed_source_indexes(&inputs.join("ubuntu-source-indexes"))?;
    bootstrap::run_tool(apt.arg("update"), deadline, 180)
        .context("Authenticate Ubuntu ARM64 source indexes")?;
    let mut apt = signed_source_indexes(&inputs.join("ubuntu-source-indexes"))?;
    bootstrap::run_tool(
        apt.current_dir(&directory)
            .args(["--download-only", "source"])
            .args(&packages),
        deadline,
        420,
    )
    .context("Download the exact corresponding Ubuntu source packages")?;
    let ffmpeg_name = text(ffmpeg, "filename")?;
    fs::copy(inputs.join(ffmpeg_name), directory.join(ffmpeg_name))?;

    let mut files = BTreeMap::new();
    let mut total = 0;
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().context("Ubuntu source archive filename")?;
        let metadata = entry.metadata()?;
        ensure!(
            entry.file_type()?.is_file()
                && (1..=process::FILE_LIMIT).contains(&metadata.len())
                && files.len() < 512,
            "Unexpected Ubuntu source archive member"
        );
        total = process::check_count(total, metadata.len(), 512 * 1024 * 1024)?;
        files.insert(name.to_owned(), digest(&entry.path())?);
    }
    ensure!(
        files.keys().filter(|name| name.ends_with(".dsc")).count() == packages.len(),
        "The ARM64 corresponding-source archive is incomplete"
    );
    let manifest = json!({
        "ubuntu_archive": "https://ports.ubuntu.com/ubuntu-ports/",
        "packages": packages,
        "ffmpeg": ffmpeg,
        "files": files,
    });
    fs::write(
        directory.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    bootstrap::run_tool(
        process::command("/usr/bin/tar")
            .current_dir(inputs)
            .args(["--create", "--sort=name", "--format=posix", "--file"])
            .arg(delivery.join(CORRESPONDING))
            .arg("corresponding-source"),
        deadline,
        120,
    )?;
    Ok(manifest)
}

pub(super) fn build(root: &Path) -> Result<()> {
    let app_source = source(root)?;
    let parent =
        nw_platform::security::private_directory(&root.join("target/toolchain-bootstrap"))?;
    let process = std::process::id();
    let inputs = parent.join(format!("arm64-inputs-{process}"));
    let delivery = parent.join(format!("profile-{process}"));
    fs::create_dir(&inputs)?;
    assemble(&inputs, &delivery, &app_source)
        .inspect_err(|error| retain_failure(&parent.join("host-failure.json"), error))?;
    fs::remove_dir_all(inputs).context("Remove the verified ARM64 build staging directory")
}

fn assemble(inputs: &Path, delivery: &Path, app_source: &str) -> Result<()> {
    let lock: Value = serde_json::from_str(bootstrap::LOCK)?;
    let ffmpeg = &lock["ffmpeg"];
    let filename = text(ffmpeg, "filename")?;
    let url = text(ffmpeg, "url")?;
    ensure!(
        filename == "ffmpeg-9.0.2.tar.xz"
            && url == "https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz",
        "Unexpected FFmpeg release source"
    );
    let deadline = Instant::now() + Duration::from_secs(2100);
    bootstrap::download(
        url,
        &inputs.join(filename),
        ffmpeg["size"]
            .as_u64()
            .context("FFmpeg source archive size")?,
        text(ffmpeg, "sha256")?,
        deadline,
        false,
    )?;
    let built = standard_linux::build_in(
        inputs,
        ffmpeg,
        &inputs.join("build"),
        delivery,
        &[],
        deadline,
    )?;
    bootstrap::run_tool(
        process::command("/usr/bin/docker").args(["pull", "--platform", PLATFORM, IMAGE]),
        deadline,
        120,
    )
    .context("Fetch the locked OCI base for isolated ARM64 relocation")?;
    let relocated = bootstrap::qualify_relocated(delivery, IMAGE, PLATFORM)
        .context("Qualify the ARM64 runtime in a fresh container without network")?;
    let corresponding = source_archive(&built, inputs, delivery, ffmpeg, deadline)?;
    bootstrap::run_tool(
        process::command("/usr/bin/tar")
            .current_dir(delivery)
            .args([
                "--create",
                "--gzip",
                "--sort=name",
                "--file",
                COMPONENT,
                "bin",
                "fonts",
                "notices",
            ]),
        deadline,
        120,
    )?;
    let archives = [COMPONENT, CORRESPONDING]
        .into_iter()
        .map(|name| Ok((name, digest(&delivery.join(name))?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let report = json!({
        "schema_version": 1,
        "app_source": app_source,
        "target": LABEL,
        "component_build": {"ffmpeg": built},
        "offline_relocation": relocated,
        "corresponding_sources": corresponding,
        "archives": archives,
    });
    fs::write(
        delivery.join("verified-build.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    tracing::info!(target = LABEL, path = %delivery.display(), "Verified relocatable ARM64 CPU component");
    Ok(())
}
