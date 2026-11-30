//! Package the same-source Linux app with the already qualified CPU component.
use crate::package::{digest, output, source};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(target_arch = "aarch64")]
const TARGET: &str = "aarch64-unknown-linux-gnu";
#[cfg(target_arch = "x86_64")]
const TARGET: &str = "x86_64-unknown-linux-gnu";
#[cfg(target_arch = "aarch64")]
const LABEL: &str = "linux-arm64";
#[cfg(target_arch = "x86_64")]
const LABEL: &str = "linux-x64";
const CORRESPONDING: &str = "corresponding-source.tar";
const TOOLS: [&str; 2] = ["ffmpeg", "ffprobe"];
#[cfg(target_arch = "aarch64")]
const ELF_MACHINE: u16 = 183;
#[cfg(target_arch = "x86_64")]
const ELF_MACHINE: u16 = 62;

fn native_executable(path: &Path) -> Result<()> {
    let mut header = [0_u8; 20];
    fs::File::open(path)?.read_exact(&mut header)?;
    ensure!(
        &header[..6] == b"\x7fELF\x02\x01"
            && u16::from_le_bytes([header[18], header[19]]) == ELF_MACHINE,
        "Executable does not match the Linux release target: {}",
        path.display()
    );
    Ok(())
}

fn input_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !matches!(name, "." | "..")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+_-".contains(&byte))
}

fn extract_component(archive: &Path, profile: &Path) -> Result<()> {
    let listing = output(Command::new("/usr/bin/tar").args(["-tzf"]).arg(archive))?;
    let members = std::str::from_utf8(&listing)?;
    ensure!(
        (1..=256).contains(&members.lines().count()),
        "Invalid Linux component archive member count"
    );
    for member in members.lines() {
        let member = member.trim_end_matches('/');
        let (group, name) = member.split_once('/').unwrap_or((member, ""));
        ensure!(
            matches!(group, "bin" | "fonts" | "notices") && (name.is_empty() || input_name(name)),
            "Unexpected Linux component archive member"
        );
    }
    output(
        Command::new("/usr/bin/tar")
            .current_dir(profile)
            .args(["--extract", "--gzip", "--no-same-owner", "--file"])
            .arg(archive),
    )?;
    Ok(())
}

fn files(proof: &Value, profile: &Path) -> Result<Vec<Value>> {
    let mut files = Vec::new();
    let runtime = media_build(proof)["runtime"]["files"]
        .as_object()
        .context("Qualified Linux runtime closure")?;
    ensure!(
        (3..=127).contains(&runtime.len()) && TOOLS.iter().all(|name| runtime.contains_key(*name)),
        "Incomplete qualified Linux media helpers"
    );
    for (name, expected) in runtime {
        ensure!(input_name(name), "Unexpected Linux media filename");
        let relative = format!("bin/{name}");
        let path = profile.join(&relative);
        ensure!(
            fs::symlink_metadata(&path)?.is_file() && digest(&path)? == *expected,
            "Qualified Linux media bytes differ: {name}"
        );
        if TOOLS.contains(&name.as_str()) {
            native_executable(&path)?;
        }
        let mut entry = expected.clone();
        entry["path"] = json!(relative);
        files.push(entry);
    }
    let font_path = "fonts/DejaVuSans.ttf";
    let mut font = media_build(proof)["font"]["file"].clone();
    let installed_font = profile.join(font_path);
    ensure!(
        fs::symlink_metadata(&installed_font)?.is_file() && digest(&installed_font)? == font,
        "Qualified Linux font identity differs"
    );
    font["path"] = json!(font_path);
    files.push(font);
    Ok(files)
}

fn media_build(proof: &Value) -> &Value {
    #[cfg(target_arch = "aarch64")]
    let key = "component_build";
    #[cfg(target_arch = "x86_64")]
    let key = "offline_install";
    &proof[key]["ffmpeg"]
}

pub fn build(root: &Path) -> Result<()> {
    let app_source = source(root)?;
    let parent = nw_platform::security::private_directory(&root.join("target/linux-portable"))?;
    let work = parent.join(format!("build-{}", std::process::id()));
    fs::create_dir(&work)?;
    let result = assemble(root, &work, &app_source);
    if let Err(error) = &result {
        crate::package::retain_failure(&work.join("failure.json"), error);
    }
    result
}

fn verified_profile(root: &Path, profile: &Path, app_source: &str) -> Result<(PathBuf, Value)> {
    let supplied = root.join("target/qualified-linux-component");
    let candidates = fs::read_dir(supplied)?.collect::<std::io::Result<Vec<_>>>()?;
    ensure!(
        candidates.len() == 1 && candidates[0].file_type()?.is_dir(),
        "Expected one same-run Linux component profile"
    );
    let input = candidates[0].path();
    let metadata = input.join("verified-build.json");
    ensure!(
        fs::metadata(&metadata)?.len() <= 1024 * 1024,
        "Unbounded Linux component proof"
    );
    let proof: Value = serde_json::from_slice(&fs::read(&metadata)?)?;
    ensure!(
        proof["schema_version"] == 1
            && proof["app_source"] == app_source
            && proof["target"] == LABEL
            && proof["offline_relocation"]["network"] == "none",
        "Linux component provenance differs from the requested app source"
    );
    let component = format!("{LABEL}-ffmpeg-component.tar.gz");
    for archive in [component.as_str(), CORRESPONDING] {
        ensure!(
            digest(&input.join(archive))? == proof["archives"][archive],
            "Linux component archive identity differs"
        );
    }
    fs::create_dir(profile)?;
    extract_component(&input.join(component), profile)?;
    let identity = json!({"target":TARGET,"schema_version":1,"app_source":app_source,"files":files(&proof, profile)?});
    fs::write(
        profile.join("embed-profile.json"),
        serde_json::to_vec_pretty(&identity)?,
    )?;
    Ok((input, proof))
}

pub fn prepare_browser_preview(root: &Path) -> Result<()> {
    let profile = root.join("target/browser-preview-components");
    verified_profile(root, &profile, &source(root)?)?;
    Ok(())
}

fn assemble(root: &Path, work: &Path, app_source: &str) -> Result<()> {
    let profile = work.join("profile");
    let (input, proof) = verified_profile(root, &profile, app_source)?;
    let binary = crate::package::build_portable_executable(root, &profile)?;
    let bundle = work.join("bundle");
    let delivery = work.join("delivery");
    fs::create_dir(&bundle)?;
    fs::create_dir(&delivery)?;
    let executable = bundle.join("numera-wiz");
    fs::copy(binary, &executable)?;
    native_executable(&executable)?;
    fs::rename(profile.join("notices"), bundle.join("notices"))?;
    fs::copy(root.join("LICENSE"), bundle.join("LICENSE"))?;
    fs::copy(
        root.join("THIRD-PARTY-NOTICES.md"),
        bundle.join("THIRD-PARTY-NOTICES.md"),
    )?;
    crate::package::install_portable_guides(root, &bundle)?;
    let desktop = bundle.join("share/applications");
    let icons = bundle.join("share/icons/hicolor/256x256/apps");
    fs::create_dir_all(&desktop)?;
    fs::create_dir_all(&icons)?;
    fs::copy(
        root.join("assets/branding/numera-wiz.desktop"),
        desktop.join("numera-wiz.desktop"),
    )?;
    fs::copy(
        root.join("assets/branding/numera-wiz-256.png"),
        icons.join("numera-wiz.png"),
    )?;
    let state = nw_platform::security::private_directory(&work.join("first-launch-state"))?;
    let command = || {
        let mut command = Command::new(&executable);
        command
            .current_dir(&bundle)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", work)
            .arg("--data-dir")
            .arg(&state);
        command
    };
    let first_launch = crate::package::qualify_portable_application(
        command().args(["media", "capabilities", "refresh", "--force"]),
        work,
    )?;
    for name in TOOLS {
        ensure!(
            first_launch["result"][name]["sha256"]
                == media_build(&proof)["runtime"]["files"][name]["sha256"],
            "The application used a different Linux media helper"
        );
    }
    let first_export = crate::package::qualify_portable_export(&bundle, work, command)?;
    let archive = delivery.join(format!("numera-wiz-{LABEL}.tar.gz"));
    output(
        Command::new("/usr/bin/tar")
            .current_dir(bundle)
            .args(["-czf"])
            .arg(&archive)
            .arg("."),
    )?;
    fs::copy(input.join(CORRESPONDING), delivery.join(CORRESPONDING))?;
    let receipt = json!({"source":app_source,"target":TARGET,"executable":digest(&executable)?,
        "application_archive":digest(&archive)?,"component":proof,"first_launch":first_launch,
        "first_export":first_export,"release_ready":false});
    fs::write(
        delivery.join("linux-portable-package.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    Ok(())
}
