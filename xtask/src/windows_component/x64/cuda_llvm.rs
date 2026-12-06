//! Native compiler and media build evidence for the Windows x64 CUDA filter.
use super::{TARGET, UCRT_BIN};
use crate::{
    package::digest,
    windows_component::{execute, field, filename, stage, unpack},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    env, fs,
    path::Path,
    process::Command,
};

pub(super) const LOCK_NAME: &str = "windows-x64-cuda-llvm-input-lock.json";
pub(super) const LOCK: &str =
    include_str!("../../../../components/windows-x64-cuda-llvm-input-lock.json");
pub(super) const RECEIPT: &str = "windows-x64-cuda-llvm-build.json";

const CLANG: &str = "clang.exe";
const TARGET_PTX: &str = "sm_89";
const ADA_OPTION: &str = "--nvccflags=--cuda-gpu-arch=sm_89";
const BUILD_CONF: [&str; 6] = [
    "--enable-gpl",
    "--enable-version3",
    "--enable-cuda-llvm",
    "--enable-filter=transpose_cuda",
    "--nvcc=/ucrt64/bin/clang.exe",
    ADA_OPTION,
];

fn observe_compiler_imports(tools: &Path, system32: &Path) -> Result<Value> {
    let mut queue = VecDeque::from([CLANG.to_owned()]);
    let mut observed = BTreeSet::new();
    let mut private = Vec::new();
    let mut system = Vec::new();
    while let Some(name) = queue.pop_front() {
        let name = name.to_ascii_lowercase();
        ensure!(
            filename(&name) && (name == CLANG || name.ends_with(".dll")),
            "Invalid CUDA LLVM compiler import"
        );
        if !observed.insert(name.clone()) {
            continue;
        }
        ensure!(
            observed.len() < 128,
            "Unbounded CUDA LLVM compiler import closure"
        );
        let path = tools.join(&name);
        if path.is_file() {
            queue.extend(super::pe_imports(tools, &path, system32)?);
            let mut identity = digest(&path)?;
            identity["name"] = json!(name);
            private.push(identity);
        } else {
            ensure!(
                name != CLANG
                    && (name.starts_with("api-ms-win-") || system32.join(&name).is_file()),
                "Missing staged CUDA LLVM import {name}"
            );
            system.push(name);
        }
    }
    Ok(json!({"private_build_files":private, "system_imports":system}))
}

pub(super) fn prepare(work: &Path, kit: &Path, tar: &Path, system32: &Path) -> Result<Value> {
    let lock: Value = serde_json::from_str(LOCK)?;
    ensure!(
        lock["schema_version"] == 1 && lock["target"] == TARGET,
        "Unexpected CUDA LLVM build input profile"
    );
    let rows = lock["archives"]
        .as_array()
        .filter(|rows| rows.len() == 4)
        .context("Expected four locked CUDA LLVM build inputs")?;
    let total = lock["total_bytes"]
        .as_u64()
        .context("CUDA LLVM download size")?;
    let expected_version = field(&lock, "llvm_version")?;
    let inputs = work.join("cuda-llvm-inputs");
    fs::create_dir(&inputs)?;
    stage(
        rows,
        total,
        64 * 1024 * 1024,
        &inputs,
        &system32.join("curl.exe"),
    )?;
    for row in rows {
        unpack(tar, &inputs.join(field(row, "filename")?), kit, "ucrt64")?;
    }

    let tools = kit.join(UCRT_BIN);
    let pe = observe_compiler_imports(&tools, system32)?;
    let clang = |argument| -> Result<String> {
        let output = execute(
            Command::new(tools.join(CLANG))
                .current_dir(work)
                .env_clear()
                .env("PATH", env::join_paths([tools.as_path(), system32])?)
                .env(
                    "SYSTEMROOT",
                    system32.parent().context("Windows system root")?,
                )
                .arg(argument),
        )?;
        String::from_utf8(output.stdout).context("CUDA LLVM compiler output is not UTF-8")
    };
    let version = clang("--version")?;
    let version = version.lines().next().context("CUDA LLVM version line")?;
    ensure!(
        version
            .split_whitespace()
            .skip_while(|word| *word != "version")
            .nth(1)
            == Some(expected_version),
        "Staged CUDA LLVM compiler version differs"
    );
    let targets = clang("--print-targets")?;
    ensure!(
        targets
            .lines()
            .any(|line| line.split_whitespace().next() == Some("nvptx64")),
        "Staged CUDA LLVM compiler does not provide NVPTX64"
    );
    Ok(json!({
        "input_lock": {"filename": LOCK_NAME, "sha256": nw_domain::projects::hash(LOCK.as_bytes())},
        "version":version, "nvptx_target":"nvptx64", "pe_closure":pe,
    }))
}

fn require_ptx(source_dir: &Path) -> Result<Value> {
    let path = source_dir.join("libavfilter/vf_transpose_cuda.ptx");
    ensure!(
        (1..=1_048_576).contains(&path.metadata()?.len()),
        "Unexpected compiled CUDA transpose PTX size"
    );
    let code = fs::read_to_string(&path)?;
    let tokens: Vec<_> = code.split_whitespace().collect();
    let isa = tokens
        .windows(2)
        .find(|pair| pair[0] == ".version")
        .map(|pair| pair[1])
        .context("Missing CUDA transpose PTX ISA")?;
    let (major, minor) = isa
        .split_once('.')
        .context("Invalid CUDA transpose PTX ISA")?;
    let version = (major.parse::<u8>()?, minor.parse::<u8>()?);
    ensure!(
        ((7, 8)..=(8, 7)).contains(&version),
        "Compiled CUDA transpose PTX ISA exceeds the reviewed driver family"
    );
    ensure!(
        tokens
            .windows(2)
            .any(|pair| pair[0] == ".target" && pair[1].trim_end_matches(',') == TARGET_PTX),
        "Compiled CUDA transpose PTX target differs"
    );
    for entry in ["Transpose_Cuda_uchar", "Transpose_Cuda_uchar2"] {
        ensure!(
            tokens
                .windows(2)
                .any(|pair| pair[0] == ".entry" && pair[1].trim_end_matches('(') == entry),
            "Missing NV12 CUDA transpose kernel {entry}"
        );
    }
    Ok(json!({"identity":digest(&path)?, "target":TARGET_PTX, "isa":isa}))
}

pub(super) fn record_build(
    work: &Path,
    source_dir: &Path,
    configure_log: &Path,
    ffmpeg: &Path,
    system32: &Path,
    compiler: Value,
) -> Result<()> {
    let ptx = require_ptx(source_dir)?;
    let run = |argument| -> Result<String> {
        let output = execute(
            Command::new(ffmpeg)
                .current_dir(work)
                .env_clear()
                .env("PATH", system32)
                .env(
                    "SYSTEMROOT",
                    system32.parent().context("Windows system root")?,
                )
                .args(["-hide_banner", argument]),
        )?;
        String::from_utf8(output.stdout).context("Relocated FFmpeg output is not UTF-8")
    };
    let configuration = run("-buildconf")?;
    let flags: BTreeSet<_> = configuration
        .lines()
        .map(|line| match line.trim() {
            // FFmpeg's configure quotes an option value containing an equals sign.
            "--nvccflags='--cuda-gpu-arch=sm_89'" => ADA_OPTION,
            flag => flag,
        })
        .collect();
    for flag in BUILD_CONF {
        ensure!(flags.contains(flag), "Relocated FFmpeg is missing {flag}");
    }
    for flag in [
        "--enable-cuda-nvcc",
        "--enable-cuda-sdk",
        "--enable-nonfree",
    ] {
        ensure!(
            !flags.contains(flag),
            "Relocated FFmpeg unexpectedly uses {flag}"
        );
    }
    let filters = run("-filters")?;
    let cuda: BTreeSet<_> = filters
        .lines()
        .filter_map(|line| {
            line.split_whitespace()
                .nth(1)
                .filter(|name| name.ends_with("_cuda"))
        })
        .collect();
    ensure!(
        cuda == BTreeSet::from(["hwupload_cuda", "transpose_cuda"]),
        "Relocated CUDA filter registry differs: {cuda:?}"
    );
    let report = json!({
        "schema_version":1,
        "scope":"windows_x64_ffmpeg_cuda_llvm_build",
        "compiler":compiler,
        "ffmpeg":{
            "identity":digest(ffmpeg)?,
            "configure_log":digest(configure_log)?,
            "configure_required_flags":BUILD_CONF,
            "relocated_build_configuration":configuration,
            "cuda_filters":cuda,
            "transpose_ptx":ptx,
        },
        "gpu_execution_observed":false,
    });
    fs::write(work.join(RECEIPT), serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
