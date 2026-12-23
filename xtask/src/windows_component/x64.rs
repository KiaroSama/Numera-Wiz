//! Build the reviewed Windows x64 UCRT64 FFmpeg profile and corresponding sources.
mod cuda_llvm;

use super::{
    APPS, Delivery, LOCK, asset_folder, bundle_app, execute, field, filename, input, stage, unpack,
};
use crate::package::{digest, source};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const SOURCE_LOCK: &str = include_str!("../../../components/windows-standard-source-lock.json");
const TARGET: &str = "x86_64-pc-windows-msvc";
const MSYS_ROOT: &str = "msys64";
const FFMPEG_ROOT: &str = "ffmpeg-9.0.2";
const BASH: &str = "usr/bin/bash.exe";
const BASH_FLAGS: [&str; 2] = ["--noprofile", "--norc"];
const UCRT_BIN: &str = "ucrt64/bin";
const MSYS_BIN: &str = "usr/bin";
const COMPILER_ENVIRONMENT: [(&str, &str); 4] = [
    ("MSYSTEM", "UCRT64"),
    ("LANG", "C"),
    ("LC_ALL", "C"),
    ("TZ", "UTC"),
];
const CONFIGURE: &str = "./configure";
const MAKE: [&str; 2] = ["-c", "exec /usr/bin/make -j4 ffmpeg.exe ffprobe.exe"];
const GIT_PATCH: [&str; 2] = ["apply", "--whitespace=error"];
const NVENC_BUFFER_PATCH: &str = "ffmpeg-9.0.2-nvenc-output-buffers.patch";
const NVENC_BUFFER_PATCH_BYTES: &[u8] =
    include_bytes!("../../../components/patches/ffmpeg-9.0.2-nvenc-output-buffers.patch");
const NVENC_UPSTREAM_SHA256: &str =
    "72bb256ab1665d407b468d6eab7756672fe257bef87a2dcae79b0ec1b731f39c";
const NVENC_PATCHED_SHA256: &str =
    "6b0e6b98ec015b7ca190bad746f28c70fc0230578c70f762d51d45e411c0b637";

const OPTIONS: &[&str] = &[
    "--disable-ffplay",
    "--disable-doc",
    "--disable-debug",
    "--disable-network",
    "--disable-autodetect",
    "--enable-gpl",
    "--enable-version3",
    "--enable-small",
    "--disable-protocols",
    "--enable-protocol=file,pipe,fd",
    "--enable-zlib",
    "--enable-libx264",
    "--enable-libx265",
    "--enable-libdav1d",
    "--enable-libsvtav1",
    "--enable-libvpx",
    "--enable-libmp3lame",
    "--enable-libopus",
    "--enable-libass",
    "--enable-libfreetype",
    "--enable-libharfbuzz",
    "--enable-libfribidi",
    "--enable-libfontconfig",
    "--enable-libzimg",
    "--enable-librubberband",
    "--enable-libvidstab",
    "--enable-cairo",
    "--enable-ffnvcodec",
    "--enable-nvenc",
    "--enable-nvdec",
    "--enable-cuda-llvm",
    "--nvcc=/ucrt64/bin/clang.exe",
    "--nvccflags=--cuda-gpu-arch=sm_89",
    "--disable-filter=bilateral_cuda,bwdif_cuda,chromakey_cuda,colorspace_cuda,libvmaf_cuda,overlay_cuda,pad_cuda,scale_cuda,thumbnail_cuda,yadif_cuda",
    "--enable-filter=transpose_cuda",
    "--pkg-config=/ucrt64/bin/pkgconf",
    "--cc=/ucrt64/bin/gcc",
    "--cxx=/ucrt64/bin/g++",
    "--x86asmexe=/ucrt64/bin/nasm",
];

fn compiler(kit: &Path, work: &Path, system32: &Path) -> Result<Command> {
    let mut command = Command::new(kit.join(BASH));
    command
        .env_clear()
        .current_dir(work)
        .envs(COMPILER_ENVIRONMENT)
        .env(
            "SYSTEMROOT",
            system32.parent().context("Windows system root")?,
        )
        .env(
            "PATH",
            env::join_paths([kit.join(UCRT_BIN), kit.join(MSYS_BIN), system32.to_owned()])?,
        )
        .args(BASH_FLAGS);
    Ok(command)
}

fn collect_deps(kit: &Path, directory: &Path, system32: &Path) -> Result<Vec<String>> {
    let tools = kit.join("ucrt64/bin");
    let mut files = BTreeMap::new();
    let mut queue = VecDeque::from(APPS.map(str::to_owned));
    let mut system = BTreeSet::new();
    while let Some(name) = queue.pop_front() {
        let key = name.to_ascii_lowercase();
        if files.contains_key(&key) || system.contains(&key) {
            continue;
        }
        ensure!(
            filename(&name) && (APPS.contains(&name.as_str()) || key.ends_with(".dll")),
            "Unexpected PE import"
        );
        ensure!(
            files.len() + system.len() < 256,
            "Unbounded PE dependency closure"
        );
        let dest = directory.join(&key);
        if !dest.is_file() {
            let candidate = tools.join(&name);
            if candidate.is_file() {
                fs::copy(candidate, &dest)?;
            } else {
                ensure!(
                    key.starts_with("api-ms-win-") || system32.join(&key).is_file(),
                    "Missing private Windows media DLL: {name}"
                );
                system.insert(key);
                continue;
            }
        }
        queue.extend(pe_imports(&tools, &dest, system32)?);
        files.insert(key, dest);
    }
    Ok(system.into_iter().collect())
}

fn pe_imports(tools: &Path, executable: &Path, system32: &Path) -> Result<Vec<String>> {
    let imports = execute(
        Command::new(tools.join("objdump.exe"))
            .arg("--private-headers")
            .arg(executable)
            .env("PATH", env::join_paths([tools, system32])?),
    )?;
    let imports = std::str::from_utf8(&imports.stdout)?;
    ensure!(
        imports.contains("file format pei-x86-64"),
        "Unexpected PE architecture"
    );
    Ok(imports
        .lines()
        .filter_map(|line| line.trim().strip_prefix("DLL Name:").map(str::trim))
        .map(str::to_owned)
        .collect())
}

fn git_path(canonical_root: &Path, subject: &Path) -> Result<String> {
    let canonical = subject.canonicalize()?;
    let relative = canonical
        .strip_prefix(canonical_root)
        .context("Windows media input outside the repository")?;
    ensure!(
        !relative.as_os_str().is_empty(),
        "Missing relative media path"
    );
    Ok(relative
        .to_str()
        .context("UTF-8 Windows media path")?
        .replace('\\', "/"))
}

fn prepare_nvenc_source(root: &Path, work: &Path, source_dir: &Path) -> Result<PathBuf> {
    let source = source_dir.join("libavcodec/nvenc.c");
    ensure!(
        digest(&source)?["sha256"] == NVENC_UPSTREAM_SHA256,
        "The pinned upstream NVENC file differs"
    );
    let patch = work.join(NVENC_BUFFER_PATCH);
    fs::write(&patch, NVENC_BUFFER_PATCH_BYTES)?;
    let canonical_root = root.canonicalize()?;
    let relative = git_path(&canonical_root, source_dir)?;
    // Windows canonical paths carry a prefix Git for Windows cannot open here.
    let relative_patch = git_path(&canonical_root, &patch)?;
    execute(
        Command::new("git")
            .current_dir(root)
            .args(GIT_PATCH)
            .arg(format!("--directory={relative}"))
            .arg("--")
            .arg(relative_patch),
    )
    .context("Apply the exact NVENC output-buffer observation patch")?;
    ensure!(
        digest(&source)?["sha256"] == NVENC_PATCHED_SHA256,
        "The observed NVENC source differs from the expected patch result"
    );
    Ok(patch)
}

fn source_build_recipe() -> String {
    let bash_flags = BASH_FLAGS.join(" ");
    let environment = COMPILER_ENVIRONMENT
        .map(|(name, value)| format!("`{name}={value}`"))
        .join(", ");
    let configure_options = OPTIONS.join(concat!(" ", "\\", "\n", "    "));
    let make = MAKE.join(" ");
    let git_patch = GIT_PATCH.join(" ");
    format!(
        "# Windows x64 FFmpeg build\n\n\
         Use a Windows x64 host with Windows tar and Git for Windows. The\n\
         `windows-standard-input-lock.json` records archive addresses, byte counts\n\
         and SHA-256 values. Verify each input against the lock before unpacking.\n\n\
         Extract the `msys-base` archive into an empty directory to create\n\
         `{MSYS_ROOT}`. In lock order, extract each `msys-package` and\n\
         `ucrt-package` into that tree, preserving their `usr` and `ucrt64`\n\
         prefixes, respectively. Omit `.PKGINFO`, `.BUILDINFO`, `.MTREE`,\n\
         `.INSTALL` and `.CHANGELOG` from the packages and omit the `usr`\n\
         hooks from UCRT packages. The `windows-standard-source-lock.json`\n\
         file identifies the matching Windows libraries and NVIDIA header sources.\n\n\
         Verify and extract the four build-only UCRT64 packages from\n\
         `windows-x64-cuda-llvm-input-lock.json` into the same private toolkit.\n\
         Use the staged Clang for device-only Ada PTX compilation. Do not\n\
         place the compiler or its libraries in the portable media payload.\n\n\
         Extract the `ffmpeg-source` archive to create `{FFMPEG_ROOT}`. From\n\
         its parent, apply the included patch with Git for Windows.\n\n\
         ```text\n\
         git {git_patch} --directory={FFMPEG_ROOT} -- {NVENC_BUFFER_PATCH}\n\
         ```\n\n\
         The SHA-256 of `libavcodec/nvenc.c` before the patch is\n\
         `{NVENC_UPSTREAM_SHA256}`. After the patch it is\n\
         `{NVENC_PATCHED_SHA256}`.\n\n\
         Run `{MSYS_ROOT}/{BASH} {bash_flags}` from `{FFMPEG_ROOT}` with a clean\n\
         environment. Set {environment}, and set `SYSTEMROOT` to the host Windows\n\
         directory. Set `PATH` in this order to `{MSYS_ROOT}/{UCRT_BIN}`,\n\
         `{MSYS_ROOT}/{MSYS_BIN}`, and the host Windows `System32` directory,\n\
         using full paths on the build host. Pass this configure command to Bash.\n\n\
         ```bash\n\
         {CONFIGURE} \\\n    {configure_options}\n\
         ```\n\n\
         Confirm the configure output reports GPL version 3 or later. Launch the\n\
         same Bash executable with the same working directory and environment\n\
         for the build, passing `{make}` as two arguments, `-c` and the entire\n\
         command after it. This builds `ffmpeg.exe` and `ffprobe.exe`.\n"
    )
}

fn corresponding_sources(
    files: &[Value],
    work: &Path,
    media_source: &Path,
    media_patch: &Path,
    font_archive: &Path,
    inputs: &[Value],
    system32: &Path,
) -> Result<Value> {
    let lock: Value = serde_json::from_str(SOURCE_LOCK)?;
    ensure!(
        lock["schema_version"] == 1,
        "Windows source lock schema differs"
    );
    let dlls = lock["dll_ownership"]
        .as_array()
        .context("Windows private DLL source inventory")?;
    let owners = lock["binary_to_source"]
        .as_array()
        .context("Windows package ownership records")?;
    let sources = lock["source_packages"]
        .as_array()
        .context("Windows source package records")?;
    let base_url = field(&lock, "base_url")?;
    let mut observed = BTreeSet::new();
    for file in files {
        let path = field(file, "path")?;
        let name = path
            .strip_prefix("bin/")
            .filter(|name| name.ends_with(".dll"));
        let Some(name) = name else { continue };
        let owner = dlls
            .iter()
            .find(|row| {
                row["name"]
                    .as_str()
                    .is_some_and(|record| record.eq_ignore_ascii_case(name))
            })
            .with_context(|| format!("No reviewed Windows package owns {name}"))?;
        ensure!(
            owner["bytes"] == file["bytes"] && owner["sha256"] == file["sha256"],
            "Windows DLL differs from its reviewed package: {name}"
        );
        let package = owners
            .iter()
            .find(|row| row["pkgname"] == owner["package"] && row["pkgver"] == owner["version"])
            .context("Missing exact Windows source package identity")?;
        observed.insert((field(package, "pkgbase")?, field(package, "pkgver")?));
    }
    ensure!(
        !observed.is_empty(),
        "No measured Windows runtime dependency closure"
    );
    let runtime_packages = observed.len();
    let mut headers = inputs.iter().filter(|row| {
        row["role"] == "ucrt-package" && row["name"] == "mingw-w64-ucrt-x86_64-ffnvcodec-headers"
    });
    let header = headers
        .next()
        .context("Missing pinned NVIDIA header package")?;
    ensure!(headers.next().is_none(), "Ambiguous NVIDIA header package");
    let owner = owners
        .iter()
        .find(|row| row["pkgname"] == header["name"] && row["pkgver"] == header["version"])
        .context("Missing exact NVIDIA header source package identity")?;
    observed.insert((field(owner, "pkgbase")?, field(owner, "pkgver")?));

    let archive_root = work.join("corresponding-source");
    fs::create_dir(&archive_root)?;
    let mut archive_inputs = Vec::new();
    let mut total = 0_u64;
    for (name, version) in &observed {
        let row = sources
            .iter()
            .find(|row| row["pkgbase"] == *name && row["version"] == *version)
            .context("Missing exact corresponding Windows source archive")?;
        let archive = field(row, "archive")?;
        archive_inputs.push(json!({"filename":archive,"base_url":base_url,"size":row["bytes"],"sha256":row["sha256"]}));
        archive_inputs.push(json!({"filename":format!("{archive}.sig"),"base_url":base_url,"size":row["signature_bytes"],"sha256":row["signature_sha256"]}));
        total = total
            .checked_add(
                row["bytes"]
                    .as_u64()
                    .context("Windows source archive size")?,
            )
            .and_then(|value| value.checked_add(row["signature_bytes"].as_u64()?))
            .context("Windows source closure byte count overflow")?;
    }
    stage(
        &archive_inputs,
        total,
        150 * 1024 * 1024,
        &archive_root,
        &system32.join("curl.exe"),
    )?;
    for asset in [media_source, media_patch, font_archive] {
        fs::copy(
            asset,
            archive_root.join(asset.file_name().context("Upstream source basename")?),
        )?;
    }
    fs::write(
        archive_root.join("windows-standard-source-lock.json"),
        SOURCE_LOCK,
    )?;
    fs::write(archive_root.join("windows-standard-input-lock.json"), LOCK)?;
    fs::write(archive_root.join(cuda_llvm::LOCK_NAME), cuda_llvm::LOCK)?;
    fs::copy(
        work.join(cuda_llvm::RECEIPT),
        archive_root.join(cuda_llvm::RECEIPT),
    )?;
    fs::copy(
        work.join("profile/configure.txt"),
        archive_root.join("windows-x64-ffmpeg-configure.txt"),
    )?;
    fs::write(
        archive_root.join("BUILD-WINDOWS-X64-FFMPEG.md"),
        source_build_recipe(),
    )?;
    let output = work.join("windows-x64-corresponding-source.tar");
    execute(
        Command::new(system32.join("tar.exe"))
            .current_dir(work)
            .args(["--create", "--format=pax", "--file"])
            .arg(&output)
            .arg("corresponding-source"),
    )?;
    Ok(json!({"archive":digest(&output)?,"native_packages":runtime_packages}))
}

pub(crate) fn build(root: &Path) -> Result<()> {
    let app_source = source(root)?;
    let lock: Value = serde_json::from_str(LOCK)?;
    ensure!(
        lock["schema_version"] == 1 && lock["target"] == TARGET,
        "Windows component lock target differs"
    );
    let work = asset_folder(root)?;
    let result = assemble(root, &work, &lock, &app_source);
    if let Err(error) = &result {
        crate::package::retain_failure(&work.join("failure.json"), error);
    }
    result
}

fn assemble(root: &Path, work: &Path, lock: &Value, app_source: &str) -> Result<()> {
    let rows = lock["archives"]
        .as_array()
        .context("Windows input archive records")?;
    let total = lock["total_bytes"].as_u64().context("Windows input size")?;
    let system32 = PathBuf::from(env::var_os("SystemRoot").context("Windows system directory")?)
        .join("System32");
    let inputs = work.join("inputs");
    let extraction = work.join("toolchain");
    fs::create_dir(&inputs)?;
    fs::create_dir(&extraction)?;
    stage(
        rows,
        total,
        64 * 1024 * 1024,
        &inputs,
        &system32.join("curl.exe"),
    )
    .context("Stage the authenticated Windows compiler packages")?;
    let tar = system32.join("tar.exe");
    unpack(
        &tar,
        &inputs.join(input(rows, "msys-base")?),
        &extraction,
        MSYS_ROOT,
    )?;
    let kit = extraction.join(MSYS_ROOT);
    for row in rows {
        let prefix = match field(row, "role")? {
            "msys-package" => "usr",
            "ucrt-package" => "ucrt64",
            "msys-base" | "ffmpeg-source" | "font" => continue,
            other => anyhow::bail!("Unexpected Windows package role {other}"),
        };
        unpack(&tar, &inputs.join(field(row, "filename")?), &kit, prefix)?;
    }
    let ffmpeg_source = inputs.join(input(rows, "ffmpeg-source")?);
    unpack(&tar, &ffmpeg_source, work, FFMPEG_ROOT)?;
    let source_dir = work.join(FFMPEG_ROOT);
    let media_patch = prepare_nvenc_source(root, work, &source_dir)?;
    let cuda_compiler = cuda_llvm::prepare(work, &kit, &tar, &system32)?;
    let configured = execute(
        compiler(&kit, &source_dir, &system32)?
            .arg(CONFIGURE)
            .args(OPTIONS),
    )
    .context("Configure FFmpeg with the pinned Windows libraries")?;
    ensure!(
        std::str::from_utf8(&configured.stdout)?.contains("License: GPL version 3 or later"),
        "Unexpected FFmpeg license"
    );
    let compiled = compiler(&kit, &source_dir, &system32)?
        .args(MAKE)
        .status()?;
    ensure!(compiled.success(), "Windows FFmpeg compilation failed");
    let output = work.join("profile");
    let bin = output.join("bin");
    let fonts = output.join("fonts");
    fs::create_dir_all(&bin)?;
    fs::create_dir(&fonts)?;
    for exe in APPS {
        fs::copy(source_dir.join(exe), bin.join(exe))?;
    }
    let imports = collect_deps(&kit, &bin, &system32)?;
    let font_source = inputs.join(input(rows, "font")?);
    unpack(&tar, &font_source, work, "dejavu-sans-ttf-2.37")?;
    let font = work.join("dejavu-sans-ttf-2.37/ttf/DejaVuSans.ttf");
    ensure!(
        digest(&font)?["sha256"] == lock["source_attestations"]["font_sha256"],
        "Unexpected hosted portable font identity"
    );
    fs::copy(font, fonts.join("DejaVuSans.ttf"))?;
    let configure_log = output.join("configure.txt");
    fs::write(&configure_log, configured.stdout)?;
    cuda_llvm::record_build(
        work,
        &source_dir,
        &configure_log,
        &bin.join("ffmpeg.exe"),
        &system32,
        cuda_compiler,
    )?;
    let mut files = Vec::new();
    for group in [&bin, &fonts] {
        for path in fs::read_dir(group)? {
            let path = path?.path();
            ensure!(path.is_file(), "Unexpected portable component entry");
            let relative = path
                .strip_prefix(&output)?
                .to_str()
                .context("UTF-8 component filename")?
                .replace('\\', "/");
            let mut record = digest(&path)?;
            record["path"] = json!(relative);
            files.push(record);
        }
    }
    files.sort_by(|left, right| left["path"].as_str().cmp(&right["path"].as_str()));
    for executable in APPS {
        let version = execute(
            Command::new(bin.join(executable))
                .env_clear()
                .env("PATH", &system32)
                .env(
                    "SYSTEMROOT",
                    system32.parent().context("Windows system root")?,
                )
                .arg("-version"),
        )?;
        ensure!(
            std::str::from_utf8(&version.stdout)?.contains("9.0.2"),
            "Relocated Windows media executable did not identify its version"
        );
    }
    let source_archive = corresponding_sources(
        &files,
        work,
        &ffmpeg_source,
        &media_patch,
        &font_source,
        rows,
        &system32,
    )?;
    let mut media_patch_identity = digest(&media_patch)?;
    media_patch_identity["filename"] = json!(NVENC_BUFFER_PATCH);
    fs::write(
        output.join("embed-profile.json"),
        serde_json::to_vec_pretty(&json!({
            "schema_version":1,"target":TARGET,"app_source":app_source,"files":files,"system_imports":imports,
            "ffmpeg_source_commit":lock["ffmpeg_source_commit"],"corresponding_sources":source_archive,
            "ffmpeg_source_patch":media_patch_identity,
            "status":"native_build_candidate",
        }))?,
    )?;
    bundle_app(
        root,
        work,
        &output,
        &system32,
        Delivery {
            target: TARGET,
            source_archive: "windows-x64-corresponding-source.tar",
            ffmpeg_license: &source_dir.join("COPYING.GPLv3"),
        },
    )
    .context("Embed and verify the Windows desktop application")?;
    tracing::info!(profile=%output.display(), "Staged the identified Windows component profile");
    Ok(())
}
