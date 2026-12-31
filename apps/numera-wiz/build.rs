//! Embed only verified same-source UI assets, never arbitrary runtime files.
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};
mod media_build;

fn main() {
    let target = env::var("TARGET").expect("Cargo target");
    if target.ends_with("-pc-windows-msvc") {
        for bin in ["Numera-Wiz", "Numera-Wiz-cli"] {
            println!("cargo:rustc-link-arg-bin={bin}=/STACK:8388608");
        }
        println!("cargo:rustc-link-arg-bin=Numera-Wiz=/EXPORT:NvOptimusEnablement,DATA");
        println!(
            "cargo:rustc-link-arg-bin=Numera-Wiz=/EXPORT:AmdPowerXpressRequestHighPerformance,DATA"
        );
        #[cfg(windows)]
        if env::var_os("CARGO_FEATURE_DESKTOP").is_none() {
            embed_windows_icon(&target);
        }
    }
    if env::var_os("CARGO_FEATURE_DESKTOP").is_some() {
        #[cfg(windows)]
        tauri_build::try_build(
            tauri_build::Attributes::new().windows_attributes(
                tauri_build::WindowsAttributes::new()
                    .window_icon_path("../../assets/branding/numera-wiz.ico"),
            ),
        )
        .expect("Tauri Windows resource build");
        #[cfg(not(windows))]
        tauri_build::try_build(tauri_build::Attributes::new())
            .expect("Tauri desktop resource build");
    }
    media_build::generate();
    println!("cargo:rerun-if-env-changed=NW_EMBED_WEB_DIR");
    let destination =
        PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("embedded_web.rs");
    if env::var_os("CARGO_FEATURE_EMBEDDED_WEB").is_none() {
        fs::write(
            destination,
            "pub const UI_SOURCE: &str = \"none\"; pub const ASSETS: &[Asset] = &[];",
        )
        .expect("empty development assets");
        return;
    }
    let directory = PathBuf::from(
        env::var_os("NW_EMBED_WEB_DIR")
            .expect("Embedded UI requires the CI-built NW_EMBED_WEB_DIR"),
    );
    println!(
        "cargo:rerun-if-changed={}",
        directory.join("manifest.json").display()
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("manifest.json")).expect("UI manifest"))
            .expect("valid UI manifest");
    assert_eq!(
        manifest["source"].as_str(),
        env::var("NW_SOURCE_SHA")
            .or_else(|_| env::var("GITHUB_SHA"))
            .ok()
            .as_deref(),
        "UI source identity mismatch"
    );
    let assets = manifest["assets"].as_array().expect("asset records");
    assert!(assets.len() <= 512);
    let mut code = format!(
        "pub const UI_SOURCE: &str = {:?};\npub const ASSETS: &[Asset] = &[\n",
        manifest["source"].as_str().expect("source")
    );
    let mut total = 0usize;
    for asset in assets {
        let name = asset["path"].as_str().expect("asset path");
        let path = PathBuf::from(name);
        assert!(
            !path.is_absolute()
                && !name.contains("..")
                && path
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
        );
        let mime = asset["mime"].as_str().expect("MIME");
        assert!(
            [
                "application/wasm",
                "application/javascript",
                "application/json",
                "text/css",
                "text/html; charset=utf-8",
                "text/plain; charset=utf-8",
                "image/png",
                "image/svg+xml",
                "image/x-icon",
                "font/woff2",
            ]
            .contains(&mime),
            "Unexpected embedded asset MIME: {mime}"
        );
        let canon_dir = directory.canonicalize().expect("canonicalize web dir");
        let full = directory.join(&path);
        let canon_full = full.canonicalize().expect("canonicalize asset path");
        assert!(
            canon_full.starts_with(&canon_dir),
            "Embedded asset escapes web dir: {name}"
        );
        let bytes = fs::read(&canon_full).expect("asset bytes");
        total = total.checked_add(bytes.len()).expect("asset byte overflow");
        assert!(total <= 64 * 1024 * 1024);
        assert_eq!(asset["bytes"].as_u64(), Some(bytes.len() as u64));
        let digest = hex::encode(Sha256::digest(&bytes));
        assert_eq!(asset["sha256"].as_str(), Some(digest.as_str()));
        println!("cargo:rerun-if-changed={}", full.display());
        code.push_str(&format!(
            "Asset {{ path: {:?}, mime: {:?}, immutable: {}, bytes: include_bytes!({:?}) }},\n",
            name,
            mime,
            asset["immutable"].as_bool().expect("cache policy"),
            full
        ));
    }
    code.push_str("];\n");
    fs::write(destination, code).expect("embedded namespace");
}

#[cfg(windows)]
fn embed_windows_icon(target: &str) {
    const ICON: &str = "../../assets/branding/numera-wiz.ico";
    println!("cargo:rerun-if-changed={ICON}");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::copy(ICON, out.join("numera-wiz.ico")).expect("Approved Windows icon");
    fs::write(out.join("numera-wiz.rc"), "1 ICON \"numera-wiz.ico\"\n")
        .expect("Windows icon resource script");
    let compiler =
        cc::windows_registry::find_tool(target, "rc.exe").expect("Windows SDK resource compiler");
    let status = compiler
        .to_command()
        .current_dir(&out)
        .args(["/nologo", "/fo", "numera-wiz.res", "numera-wiz.rc"])
        .status()
        .expect("Start Windows resource compiler");
    assert!(status.success(), "Windows icon resource compiler failed");
    for bin in ["Numera-Wiz", "Numera-Wiz-cli"] {
        println!(
            "cargo:rustc-link-arg-bin={bin}={}",
            out.join("numera-wiz.res").display()
        );
    }
}
