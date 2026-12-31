//! Pure-Rust WiX v5 Windows MSI builder with optional certificate-store Authenticode signing.
//! Never accepts signing passwords via CLI arguments.

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const WIX_VERSION: &str = "5.0.2";

struct MsiArgs {
    tag: String,
    platform: String,
    bin_dir: PathBuf,
    out_dir: PathBuf,
    sign_thumbprint: Option<String>,
}

fn parse_args(args: Vec<String>) -> Result<MsiArgs> {
    let mut tag = None;
    let mut platform = None;
    let mut bin_dir = None;
    let mut out_dir = None;
    let mut sign_thumbprint = None;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let next = |idx: usize| -> Result<&str> {
            args.get(idx + 1)
                .map(String::as_str)
                .with_context(|| format!("missing value for {flag}"))
        };
        match flag {
            "--tag" => {
                tag = Some(next(i)?.to_owned());
                i += 2;
            }
            "--platform" => {
                platform = Some(next(i)?.to_owned());
                i += 2;
            }
            "--bin-dir" => {
                bin_dir = Some(PathBuf::from(next(i)?));
                i += 2;
            }
            "--out-dir" => {
                out_dir = Some(PathBuf::from(next(i)?));
                i += 2;
            }
            "--sign-thumbprint" => {
                sign_thumbprint = Some(next(i)?.trim().to_owned());
                i += 2;
            }
            other => bail!("Unknown build-windows-msi arg: {other}"),
        }
    }
    let tag = tag.context("--tag required")?;
    let platform = platform.context("--platform required")?;
    ensure!(
        matches!(platform.as_str(), "windows-x64" | "windows-arm64"),
        "Expected windows-x64 or windows-arm64, got: {platform}"
    );
    Ok(MsiArgs {
        tag,
        platform,
        bin_dir: bin_dir.context("--bin-dir required")?,
        out_dir: out_dir.context("--out-dir required")?,
        sign_thumbprint,
    })
}

fn deterministic_product_code(tag: &str, platform: &str) -> String {
    let digest = Sha256::digest(format!("Numera-Wiz|{tag}|{platform}").as_bytes());
    let hex = hex::encode_upper(&digest[..16]);
    format!(
        "{{{}-{}-4{}-A{}-{}}}",
        &hex[0..8],
        &hex[8..12],
        &hex[13..16],
        &hex[17..20],
        &hex[20..32]
    )
}

fn validate_semver(tag: &str) -> Result<String> {
    let clean = tag.strip_prefix('v').unwrap_or(tag);
    let parts: Vec<&str> = clean.split('.').collect();
    ensure!(
        parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
        "Expected semantic version tag vX.Y.Z, got: {tag}"
    );
    Ok(clean.to_owned())
}

fn find_signtool() -> Result<PathBuf> {
    let sdk = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let sig_arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let mut dirs: Vec<PathBuf> = fs::read_dir(sdk)
        .context("read Windows Kits bin directory")?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    for d in dirs {
        let candidate = d.join(sig_arch).join("signtool.exe");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    bail!("Windows SDK signtool.exe ({sig_arch}) is missing.")
}

/// Strip Windows `\\?\` verbatim prefix from canonicalized paths so .NET `System.Uri` in WiX v5 accepts them.
fn strip_verbatim(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

pub fn run(root: &Path, args: Vec<String>) -> Result<()> {
    let cfg = parse_args(args)?;
    let version = validate_semver(&cfg.tag)?;
    let arch = if cfg.platform == "windows-arm64" {
        "arm64"
    } else {
        "x64"
    };
    let bin_dir = strip_verbatim(&cfg.bin_dir.canonicalize().context("resolve --bin-dir")?);
    fs::create_dir_all(&cfg.out_dir)?;
    let out_dir = strip_verbatim(&cfg.out_dir.canonicalize().context("resolve --out-dir")?);
    let root_clean = strip_verbatim(&root.canonicalize().unwrap_or_else(|_| root.to_path_buf()));
    let product_code = deterministic_product_code(&cfg.tag, &cfg.platform);

    let stage_tmp = tempfile::Builder::new()
        .prefix(&format!("msi-stage-{}-", cfg.platform))
        .tempdir()
        .context("create MSI staging tempdir")?;
    let stage = strip_verbatim(stage_tmp.path());
    for name in ["Numera Wiz.exe", "Numera-Wiz-cli.exe", "Uninstall.exe"] {
        let src = bin_dir.join(name);
        ensure!(
            src.is_file(),
            "Required signed binary missing for MSI packaging: {}",
            src.display()
        );
        fs::copy(&src, stage.join(name))?;
    }
    fs::write(stage.join("uninstall-product.txt"), &product_code)?;

    let wix_tmp = tempfile::Builder::new()
        .prefix("wix-cli-")
        .tempdir()
        .context("create WiX CLI tempdir")?;
    let wix_dir = wix_tmp.path();
    let wix_exe = wix_dir.join("wix.exe");
    {
        let status = Command::new("dotnet")
            .env("DOTNET_ROLL_FORWARD", "Major")
            .args(["tool", "install", "--tool-path"])
            .arg(wix_dir)
            .args(["wix", "--version", WIX_VERSION])
            .status()
            .context("install WiX CLI")?;
        ensure!(status.success(), "dotnet tool install wix failed");
    }
    let _ = Command::new(&wix_exe)
        .env("DOTNET_ROLL_FORWARD", "Major")
        .args([
            "extension",
            "add",
            &format!("WixToolset.UI.wixext/{WIX_VERSION}"),
        ])
        .status();

    let wxs_path = root_clean.join("installer/windows/Numera-Wiz.wxs");
    let msi_path = out_dir.join(format!("Numera-Wiz-{}-{}.msi", cfg.tag, cfg.platform));
    if msi_path.exists() {
        fs::remove_file(&msi_path)?;
    }
    let build_status = Command::new(&wix_exe)
        .env("DOTNET_ROLL_FORWARD", "Major")
        .args([
            "build",
            "-arch",
            arch,
            "-ext",
            "WixToolset.UI.wixext",
            "-d",
            &format!("Version={version}"),
            "-d",
            &format!("Arch={arch}"),
            "-d",
            &format!("ProductCode={product_code}"),
            "-d",
            &format!("StageDir={}", stage.display()),
            "-d",
            &format!("RepoRoot={}", root_clean.display()),
            "-o",
        ])
        .arg(&msi_path)
        .arg(&wxs_path)
        .status()
        .context("run wix build")?;
    ensure!(
        build_status.success() && msi_path.is_file(),
        "WiX MSI build failed"
    );

    if let Some(thumbprint) = cfg.sign_thumbprint {
        ensure!(
            thumbprint.len() == 40 && thumbprint.chars().all(|c| c.is_ascii_hexdigit()),
            "Invalid SHA-1 certificate thumbprint"
        );
        let signtool = find_signtool()?;
        let sign_status = Command::new(&signtool)
            .args([
                "sign",
                "/fd",
                "SHA256",
                "/d",
                "Numera Wiz",
                "/s",
                "My",
                "/sha1",
                &thumbprint,
                "/tr",
                "http://timestamp.digicert.com",
                "/td",
                "SHA256",
            ])
            .arg(&msi_path)
            .status()
            .context("run signtool sign via CurrentUser\\My store")?;
        ensure!(sign_status.success(), "Authenticode signing failed for MSI");
        println!(
            "Signed Windows MSI via store thumbprint: {}",
            msi_path.display()
        );
    } else {
        println!("Built unsigned MSI: {}", msi_path.display());
    }
    Ok(())
}
