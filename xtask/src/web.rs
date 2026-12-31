//! Package the Next.js static export (`apps/studio-web/out`) into `target/web-ui` with a SHA-256 manifest.

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn run(command: &mut Command) -> Result<()> {
    let status = command.status().context("run command")?;
    if !status.success() {
        bail!("Command failed with exit status {status}: {command:?}");
    }
    Ok(())
}

fn mime_for(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => Some("text/html; charset=utf-8"),
        Some("js" | "mjs") => Some("application/javascript"),
        Some("css") => Some("text/css"),
        Some("json") => Some("application/json"),
        Some("txt") => Some("text/plain; charset=utf-8"),
        Some("png") => Some("image/png"),
        Some("svg") => Some("image/svg+xml"),
        Some("ico") => Some("image/x-icon"),
        Some("woff2") => Some("font/woff2"),
        Some("wasm") => Some("application/wasm"),
        _ => None,
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

pub(super) fn build(root: &Path) -> Result<()> {
    let source = std::env::var("NW_SOURCE_SHA")
        .or_else(|_| std::env::var("GITHUB_SHA"))
        .context("Set NW_SOURCE_SHA or GITHUB_SHA to the exact source commit")?;
    let studio_dir = root.join("apps/studio-web");
    let out_dir = studio_dir.join("out");
    let skip_pnpm = std::env::var_os("NW_SKIP_PNPM_BUILD")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if !(skip_pnpm && out_dir.join("index.html").is_file()) {
        let pnpm_bin = if cfg!(windows) { "pnpm.cmd" } else { "pnpm" };
        run(Command::new(pnpm_bin)
            .arg("--dir")
            .arg(&studio_dir)
            .arg("build"))?;
    }
    if !out_dir.join("index.html").is_file() {
        bail!("Missing Next.js static export at {}", out_dir.display());
    }

    let target_dir = root.join("target/web-ui");
    if target_dir.exists() {
        fs::remove_dir_all(&target_dir)?;
    }
    fs::create_dir_all(&target_dir)?;

    let mut files = Vec::new();
    collect_files(&out_dir, &mut files)?;
    files.sort();

    let mut assets = Vec::new();
    for file in files {
        let rel = file
            .strip_prefix(&out_dir)
            .context("relative asset path")?
            .to_string_lossy()
            .replace('\\', "/");
        let Some(mime) = mime_for(&file) else {
            continue;
        };
        let bytes = fs::read(&file)?;
        let dest = target_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest, &bytes)?;
        let sha256 = hex::encode(Sha256::digest(&bytes));
        assets.push(serde_json::json!({
            "path": rel,
            "sha256": sha256,
            "bytes": bytes.len(),
            "mime": mime,
            "immutable": rel.starts_with("_next/static/"),
        }));
    }

    if assets.len() > 512 {
        bail!(
            "Next.js static export has {} files (limit 512)",
            assets.len()
        );
    }

    fs::write(
        target_dir.join("manifest.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "schema_version": 1,
            "source": source,
            "registry": nw_domain::commands::registry_fingerprint(),
            "assets": assets,
        }))?,
    )?;
    tracing::info!(
        output = %target_dir.display(),
        count = assets.len(),
        "Packaged Next.js static export into target/web-ui"
    );
    Ok(())
}
