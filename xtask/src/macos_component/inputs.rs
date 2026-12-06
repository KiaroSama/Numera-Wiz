//! Stage and verify locked macOS archives and native pkg-config inputs.
use super::{BuildInputs, basename, execute, field};
use crate::package::digest;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
#[cfg(target_arch = "aarch64")]
use std::{collections::BTreeMap, os::unix::fs::symlink, path::PathBuf};
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Component, Path},
    process::Command,
};

pub(super) fn allow_staged_write(path: &Path) -> Result<()> {
    let permissions = fs::metadata(path)?.permissions();
    if permissions.mode() & 0o200 == 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(permissions.mode() | 0o200))?;
    }
    Ok(())
}

fn http() -> Command {
    let mut curl = Command::new("/usr/bin/curl");
    curl.args([
        "--disable",
        "--fail",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "120",
        "--retry",
        "2",
    ]);
    curl
}

fn expand_patch_index(path: &Path, before: &str, after: &str) -> Result<()> {
    for hash in [before, after] {
        ensure!(
            hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "Invalid Git blob identity for the pinned source patch"
        );
    }
    let short = format!("\nindex {}..{} ", &before[..8], &after[..8]);
    let full = format!("\nindex {before}..{after} ");
    let patch = fs::read_to_string(path)?;
    ensure!(
        patch.matches(short.as_str()).count() == 1,
        "Expected one abbreviated Git index line in the source patch"
    );
    fs::write(path, patch.replacen(short.as_str(), &full, 1))?;
    Ok(())
}

pub(super) fn download(row: &Value, path: &Path, bottle: Option<&str>) -> Result<()> {
    let bytes = row["bytes"]
        .as_u64()
        .context("Locked macOS input byte count")?;
    let sha = field(row, "sha256")?;
    let url = field(row, "url")?;
    let alternate = row
        .get("alternate_url")
        .map(|_| field(row, "alternate_url"))
        .transpose()?;
    ensure!(
        (1..=180 * 1024 * 1024).contains(&bytes)
            && sha.len() == 64
            && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
            && url.starts_with("https://"),
        "Unexpected locked macOS input identity"
    );
    if let Some(next) = alternate {
        ensure!(
            bottle.is_none() && next.starts_with("https://") && next != url,
            "Unexpected alternate location for a locked macOS input"
        );
    }
    let mut request = http();
    if let Some(name) = bottle {
        let repository = format!("homebrew/core/{}", name.replace('@', "/"));
        ensure!(
            url == format!("https://ghcr.io/v2/{repository}/blobs/sha256:{sha}"),
            "Unexpected Homebrew registry location"
        );
        let token = execute(
            http().args([
                "--max-filesize",
                "16384",
                "--get",
                "--data-urlencode",
                "service=ghcr.io",
                "--data-urlencode",
                &format!("scope=repository:{repository}:pull"),
                "https://ghcr.io/token",
            ]),
            "Request the public Homebrew registry grant",
        )?;
        let grant: Value = serde_json::from_slice(&token.stdout)?;
        request.arg("--oauth2-bearer").arg(field(&grant, "token")?);
    }
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("macOS input filename")?;
    ensure!(basename(filename), "Unexpected macOS input filename");
    // A small public source with alternate delivery can tolerate a larger HTTP response.
    // The file can enter the source archive only after its exact locked length and hash match.
    let limit = alternate.map_or(bytes, |_| bytes.max(4096)).to_string();
    let transfer = |mut request: Command, endpoint: &str, ceiling: &str| -> Result<()> {
        // curl removes the scoped registry authorization when redirected to the CDN.
        execute(
            request
                .args(["--location", "--max-redirs", "5", "--max-filesize"])
                .arg(ceiling)
                .arg("--output")
                .arg(path)
                .arg("--")
                .arg(endpoint),
            &format!("Download {filename}"),
        )?;
        Ok(())
    };
    let verify = || -> Result<()> {
        ensure!(
            digest(path)? == json!({"bytes": bytes, "sha256": sha}),
            "Downloaded macOS input failed its digest check: {filename}"
        );
        Ok(())
    };
    let api_attempt = row.get("github_patch_api").map(|patch| -> Result<()> {
        let endpoint = field(patch, "url")?;
        ensure!(
            bottle.is_none()
                && filename.ends_with(".patch")
                && bytes <= 4096
                && endpoint.starts_with("https://api.github.com/repos/"),
            "Unexpected commit API location for a pinned source patch"
        );
        let mut api = http();
        api.args([
            "--header",
            "Accept: application/vnd.github.patch",
            "--header",
            "Accept-Encoding: identity",
        ]);
        transfer(api, endpoint, "4096")?;
        expand_patch_index(path, field(patch, "before")?, field(patch, "after")?)?;
        verify()?;
        tracing::info!(
            target: super::LOG_TARGET,
            filename,
            "Verified the full-index source patch from the commit API"
        );
        Ok(())
    });
    if api_attempt.as_ref().is_some_and(|result| result.is_ok()) {
        return Ok(());
    }
    let fetch = |mut request: Command, endpoint: &str| -> Result<()> {
        if alternate.is_some() {
            request.args(["--http1.1", "--header", "Accept-Encoding: identity"]);
        }
        transfer(request, endpoint, &limit)?;
        verify()
    };
    let result = fetch(request, url).or_else(|error| {
        let Some(endpoint) = alternate else {
            return Err(error);
        };
        fetch(http(), endpoint)
            .with_context(|| format!("Primary download failed for {filename}: {error}"))
    });
    if let Some(Err(error)) = api_attempt {
        result.with_context(|| format!("Commit API failed for {filename}: {error}"))
    } else {
        result
    }
}

pub(super) fn unpack(archive: &Path, root: &Path, prefix: &str) -> Result<()> {
    let listing = execute(
        Command::new("/usr/bin/tar").args(["-tf"]).arg(archive),
        "List verified archive",
    )?;
    let contents = std::str::from_utf8(&listing.stdout)?;
    ensure!(
        !contents.is_empty() && contents.lines().count() <= 120_000,
        "Unbounded macOS archive"
    );
    for line in contents.lines() {
        let member = line.trim_end_matches('/').trim_start_matches("./");
        let mut parts = Path::new(member).components();
        ensure!(
            !member.contains(['\\', ':'])
                && parts.next() == Some(Component::Normal(prefix.as_ref()))
                && parts.all(|part| matches!(part, Component::Normal(_))),
            "Unexpected macOS archive member"
        );
    }
    execute(
        Command::new("/usr/bin/tar")
            .current_dir(root)
            .args(["-xf"])
            .arg(archive),
        "Extract verified macOS archive",
    )?;
    Ok(())
}

#[cfg(target_arch = "aarch64")]
pub(super) fn package_kegs(lock: &Value, work: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let downloads = work.join("bottles");
    let cellar = work.join("Cellar");
    let opt = work.join("opt");
    for directory in [&downloads, &cellar, &opt] {
        fs::create_dir(directory)?;
    }
    let packages = lock["bottles"].as_array().context("Locked ARM64 bottles")?;
    ensure!(packages.len() == 43, "Incomplete ARM64 bottle closure");
    let mut kegs = BTreeMap::new();
    for row in packages {
        let name = field(row, "name")?;
        let keg_version = field(row, "keg")?;
        ensure!(
            basename(name) && basename(keg_version),
            "Unexpected Homebrew package identity"
        );
        let archive = downloads.join(format!("{name}.tar.gz"));
        download(row, &archive, Some(name))?;
        unpack(&archive, &cellar, name)?;
        let keg = cellar.join(name).join(keg_version);
        ensure!(
            keg.is_dir() && keg.canonicalize()? == keg,
            "Missing exact package keg for {name}"
        );
        symlink(&keg, opt.join(name))?;
        ensure!(
            kegs.insert(name.to_owned(), keg).is_none(),
            "Repeated Homebrew package"
        );
    }
    Ok(kegs)
}

pub(super) fn pkg_config_files(
    work: &Path,
    dependencies: &BuildInputs,
) -> Result<std::ffi::OsString> {
    let mut search = Vec::new();
    let mut rewritten = BTreeSet::new();
    let prefix = work.to_str().context("UTF-8 media prefix")?;
    let cellar = work.join("Cellar");
    let cellar = cellar.to_str().context("UTF-8 Homebrew Cellar")?;
    ensure!(
        !prefix.contains(char::is_whitespace),
        "The component compiler requires a whitespace-free workspace"
    );
    for keg in dependencies.libraries.values() {
        for subdir in ["lib/pkgconfig", "share/pkgconfig"] {
            let config = keg.join(subdir);
            if !config.is_dir() {
                continue;
            }
            search.push(config.clone());
            for file in fs::read_dir(&config)? {
                let path = file?.path();
                if path.extension().is_none_or(|ext| ext != "pc") {
                    continue;
                }
                let path = path.canonicalize()?;
                let metadata = fs::metadata(&path)?;
                ensure!(
                    path.starts_with(keg) && metadata.is_file() && metadata.len() <= 128 * 1024,
                    "Invalid pkg-config input from the downloaded keg"
                );
                if !rewritten.insert(path.clone()) {
                    continue;
                }
                let contents = fs::read_to_string(&path)?;
                let mut relocated = contents
                    .replace("@@HOMEBREW_CELLAR@@", cellar)
                    .replace("@@HOMEBREW_PREFIX@@", prefix)
                    .replace("/opt/homebrew/Cellar/", &format!("{cellar}/"))
                    .replace("/opt/homebrew/opt/", &format!("{prefix}/opt/"));
                if let Some(prefix) = &dependencies.macports_prefix {
                    relocated = relocated.replace(
                        "/opt/local",
                        prefix.to_str().context("UTF-8 MacPorts prefix")?,
                    );
                }
                if relocated != contents {
                    allow_staged_write(&path)
                        .context("Make staged pkg-config metadata writable")?;
                    fs::write(path, relocated).context("Write relocated pkg-config metadata")?;
                }
            }
        }
    }
    ensure!(
        !search.is_empty(),
        "No reviewed macOS package configuration"
    );
    Ok(std::env::join_paths(search)?)
}
