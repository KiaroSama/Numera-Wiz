//! Assemble the authenticated UCRT64 build inputs and inspect the native runtime payload.
use crate::package::digest;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Output, Stdio},
};
#[cfg(target_arch = "aarch64")]
pub(crate) mod arm64;
#[cfg(target_arch = "x86_64")]
pub(crate) mod x64;

const LOCK: &str = include_str!("../../components/windows-standard-input-lock.json");
const APPS: [&str; 2] = ["ffmpeg.exe", "ffprobe.exe"];
fn field<'a>(row: &'a Value, name: &str) -> Result<&'a str> {
    row[name]
        .as_str()
        .with_context(|| format!("Missing Windows component field {name}"))
}

fn execute(command: &mut Command) -> Result<Output> {
    command.stdin(Stdio::null());
    let output = command.output().context("Start Windows component tool")?;
    ensure!(
        output.status.success(),
        "Windows component command failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr[..output.stderr.len().min(2048)])
    );
    Ok(output)
}

fn asset_folder(root: &Path) -> Result<PathBuf> {
    let parent = nw_platform::security::private_directory(&root.join("target/windows-component"))?;
    let folder = parent.join(format!("build-{}", std::process::id()));
    fs::create_dir(&folder)?;
    Ok(folder)
}

fn filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 180
        && !matches!(name, "." | "..")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.+~".contains(&byte))
}

fn stage(
    rows: &[Value],
    total: u64,
    maximum_file: u64,
    delivery: &Path,
    curl: &Path,
) -> Result<()> {
    ensure!(
        (1..=128).contains(&rows.len()) && total <= 320 * 1024 * 1024,
        "Windows build input lock exceeds review bounds"
    );
    let mut counted = 0_u64;
    let mut names = BTreeSet::new();
    for row in rows {
        let name = field(row, "filename")?;
        let base = field(row, "base_url")?;
        ensure!(
            filename(name) && names.insert(name.to_ascii_lowercase()),
            "Unsafe archive filename"
        );
        ensure!(
            matches!(
                base,
                "https://repo.msys2.org/mingw/ucrt64/"
                    | "https://repo.msys2.org/msys/x86_64/"
                    | "https://repo.msys2.org/mingw/sources/"
                    | "https://github.com/msys2/msys2-installer/releases/download/2026-09-27/"
                    | "https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/"
                    | "https://ffmpeg.org/releases/"
            ),
            "Unrecognized Windows source host"
        );
        let size = row["size"].as_u64().context("Archive byte count")?;
        ensure!(
            (1..=maximum_file).contains(&size),
            "Archive exceeds the package limit"
        );
        counted = counted
            .checked_add(size)
            .context("Windows package byte count overflow")?;
        ensure!(counted <= total, "Unexpected Windows build input bytes");
    }
    ensure!(
        counted == total,
        "Windows component lock byte count differs"
    );
    std::thread::scope(|scope| -> Result<()> {
        let tasks = rows
            .chunks(rows.len().div_ceil(6))
            .map(|group| {
                scope.spawn(move || -> Result<()> {
                    for row in group {
                        let name = field(row, "filename")?;
                        let base = field(row, "base_url")?;
                        let size = row["size"].as_u64().context("Archive byte count")?;
                        let expected_sha = field(row, "sha256")?;
                        let output = delivery.join(name);
                        execute(
                            Command::new(curl)
                                .args([
                                    "--disable",
                                    "--silent",
                                    "--show-error",
                                    "--fail",
                                    "--location",
                                    "--proto",
                                    "=https",
                                    "--proto-redir",
                                    "=https",
                                    "--max-redirs",
                                    "4",
                                    "--max-time",
                                    "90",
                                    "--max-filesize",
                                    &size.to_string(),
                                    "--output",
                                ])
                                .arg(&output)
                                .arg("--")
                                .arg(format!("{base}{name}")),
                        )?;
                        ensure!(
                            digest(&output)? == json!({"bytes":size,"sha256":expected_sha}),
                            "Windows build input differs from its signed identity: {name}"
                        );
                    }
                    Ok(())
                })
            })
            .collect::<Vec<_>>();
        for task in tasks {
            task.join()
                .map_err(|_| anyhow::anyhow!("Windows source transfer stopped"))??;
        }
        Ok(())
    })
}

fn input<'a>(rows: &'a [Value], role: &str) -> Result<&'a str> {
    let mut matches = rows.iter().filter(|row| row["role"] == role);
    let name = field(
        matches
            .next()
            .context("Missing single-role Windows input")?,
        "filename",
    )?;
    ensure!(
        matches.next().is_none(),
        "Repeated single-role Windows input"
    );
    Ok(name)
}

fn unpack(tar: &Path, archive: &Path, root: &Path, prefix: &str) -> Result<()> {
    let contents = execute(Command::new(tar).args(["--list", "--file"]).arg(archive))?;
    let names = std::str::from_utf8(&contents.stdout)?;
    ensure!(
        !names.is_empty() && names.lines().count() <= 180_000,
        "Unbounded Windows archive inventory"
    );
    for name in names.lines() {
        let name = name.trim_end_matches('/').trim_start_matches("./");
        ensure!(
            !name.contains(['\\', ':'])
                && Path::new(name)
                    .components()
                    .all(|part| matches!(part, Component::Normal(_))),
            "Unsafe verified archive path"
        );
        let admitted =
            [".PKGINFO", ".BUILDINFO", ".MTREE", ".INSTALL", ".CHANGELOG"].contains(&name);
        let hook = prefix == "ucrt64"
            && (matches!(
                name,
                "usr" | "usr/share" | "usr/share/libalpm" | "usr/share/libalpm/hooks"
            ) || name
                .strip_prefix("usr/share/libalpm/hooks/")
                .is_some_and(|name| filename(name) && name.ends_with(".hook")));
        ensure!(
            admitted
                || hook
                || name == prefix
                || name
                    .strip_prefix(prefix)
                    .is_some_and(|tail| tail.starts_with('/')),
            "Unexpected archive member directory"
        );
    }
    let mut extract = Command::new(tar);
    extract
        .current_dir(root)
        .args(["--extract", "--file"])
        .arg(archive)
        .args([
            "--exclude=.PKGINFO",
            "--exclude=.BUILDINFO",
            "--exclude=.MTREE",
            "--exclude=.INSTALL",
            "--exclude=.CHANGELOG",
        ]);
    if prefix == "ucrt64" {
        extract.args(["--exclude=usr", "--exclude=usr/*"]);
    }
    execute(&mut extract)?;
    Ok(())
}

struct Delivery<'a> {
    target: &'a str,
    source_archive: &'a str,
    ffmpeg_license: &'a Path,
}

fn bundle_app(
    root: &Path,
    work: &Path,
    profile: &Path,
    system32: &Path,
    package: Delivery<'_>,
) -> Result<()> {
    let binary = crate::package::build_portable_executable(root, profile)?;
    let delivery = work.join("delivery");
    fs::create_dir(&delivery)?;
    let executable = delivery.join("numera-wiz.exe");
    fs::copy(binary, &executable)?;
    #[cfg(target_arch = "aarch64")]
    if package.target == arm64::TARGET {
        arm64::require_arm64_image(&executable)?;
    }
    crate::package::install_portable_guides(root, &delivery)?;
    let isolated_state = work.join("first-launch-state");
    let command = || {
        let mut command = Command::new(&executable);
        command
            .current_dir(&delivery)
            .env("PATH", system32)
            .arg("--data-dir")
            .arg(&isolated_state);
        command
    };
    let smoke = crate::package::qualify_portable_application(
        command().args(["media", "capabilities", "refresh", "--force"]),
        work,
    )?;
    let profile_manifest: Value =
        serde_json::from_slice(&fs::read(profile.join("embed-profile.json"))?)?;
    let items = profile_manifest["files"]
        .as_array()
        .context("Embedded Windows content list")?;
    for (tool, exe) in ["ffmpeg", "ffprobe"].into_iter().zip(APPS) {
        let name = format!("bin/{exe}");
        let managed = items
            .iter()
            .find(|item| item["path"] == name)
            .context("Missing embedded application helper")?;
        ensure!(
            smoke["result"][tool]["sha256"] == managed["sha256"],
            "Portable owner resolved a different media executable"
        );
    }
    let first_export = crate::package::qualify_portable_export(&delivery, work, command)?;
    fs::write(
        delivery.join("portable-first-launch.json"),
        serde_json::to_vec_pretty(&smoke)?,
    )?;
    let archive = package.source_archive;
    fs::rename(work.join(archive), delivery.join(archive))?;
    let notice = delivery.join("notices");
    fs::create_dir(&notice)?;
    fs::copy(package.ffmpeg_license, notice.join("FFmpeg.GPLv3.txt"))?;
    fs::copy(
        work.join("dejavu-sans-ttf-2.37/LICENSE"),
        notice.join("DejaVuSans.LICENSE.txt"),
    )?;
    fs::copy(root.join("LICENSE"), notice.join("Numera-Wiz.LICENSE.txt"))?;
    fs::copy(
        root.join("THIRD-PARTY-NOTICES.md"),
        notice.join("THIRD-PARTY-NOTICES.md"),
    )?;
    let manifest = json!({"source":profile_manifest["app_source"], "target":package.target,
        "executable":digest(&executable)?,"source_archive":digest(&delivery.join(archive))?,
        "component":profile_manifest,"cpu_first_launch":smoke["result"]["cpu_round_trip"],
        "first_export":first_export});
    fs::write(
        delivery.join("portable-package.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(())
}
