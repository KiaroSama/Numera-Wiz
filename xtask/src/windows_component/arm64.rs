//! Build a native Windows ARM64 CPU profile with the donor's pinned vcpkg port set.
use super::{
    APPS, Delivery, LOCK, asset_folder, bundle_app, execute, field, filename, input, stage, unpack,
};
use crate::package::{digest, retain_failure, source};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(super) const TARGET: &str = "aarch64-pc-windows-msvc";
const TRIPLET: &str = "arm64-windows-numera";
const SOURCE_ARCHIVE: &str = "windows-arm64-corresponding-source.tar";
const FFMPEG_VERSION: &str = "9.0.2";
const MANIFEST: &str = "components/windows-arm64";
const TRIPLET_TEMPLATE: &str = "triplets/arm64-windows-numera.cmake.in";
const PORT_PATCHES: [&str; 2] = ["offline-ffmpeg.patch", "dav1d-1.5.5.patch"];
const OVERLAY_PORTS: [&str; 2] = ["ffmpeg", "dav1d"];
const DONOR: &str = "https://github.com/KiaroSama/Numera-Video-Sub-Finder/tree/4f96ee7fc53c391c9209a7c23d8842a5478598df";

pub(super) fn require_arm64_image(path: &Path) -> Result<()> {
    let mut file = File::open(path)?;
    let mut dos_header = [0; 64];
    file.read_exact(&mut dos_header)?;
    ensure!(&dos_header[..2] == b"MZ", "Expected a Windows executable");
    let offset = u32::from_le_bytes(dos_header[60..64].try_into()?);
    ensure!((64..=65536).contains(&offset), "Invalid PE header offset");
    file.seek(SeekFrom::Start(u64::from(offset)))?;
    let mut pe_header = [0; 6];
    file.read_exact(&mut pe_header)?;
    ensure!(
        pe_header == [b'P', b'E', 0, 0, 0x64, 0xaa],
        "Expected a native ARM64 PE image: {}",
        path.display()
    );
    Ok(())
}

pub(crate) fn build(root: &Path) -> Result<()> {
    let app_source = source(root)?;
    let artifact = asset_folder(root)?;
    let result = (|| {
        let user_profile =
            PathBuf::from(env::var_os("USERPROFILE").context("Runner user profile")?);
        let system32 =
            PathBuf::from(env::var_os("SystemRoot").context("Windows system directory")?)
                .join("System32");
        // The Actions workspace can be on ReFS. Build and exercise the protected
        // owner state under the runner profile on the Windows system volume.
        let work = user_profile.join(format!("nw-a64-{}", std::process::id()));
        let system_drive = system32.components().next();
        ensure!(
            work.components().next() == system_drive && !work.exists(),
            "ARM64 staging requires a fresh directory on the system volume"
        );
        nw_platform::security::private_directory(&work)?;
        assemble(root, &work, &system32, &app_source)?;
        crate::package::copy_tree(&work.join("delivery"), &artifact.join("delivery"))?;
        tracing::info!(delivery=%artifact.join("delivery").display(), "Verified the Windows ARM64 portable package");
        Ok(())
    })();
    if let Err(error) = &result {
        retain_failure(&artifact.join("failure.json"), error);
    }
    result
}

fn vcpkg(root: &Path, work: &Path, baseline: &str) -> Result<PathBuf> {
    let checkout = work.join("vcpkg");
    fs::create_dir(&checkout)?;
    for args in [
        &["-c", "core.longpaths=true", "init", "--quiet"][..],
        &["config", "core.longpaths", "true"],
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/microsoft/vcpkg.git",
        ],
        &["fetch", "--quiet", "--depth=1", "origin", baseline],
        &["checkout", "--detach", "--quiet", baseline],
    ] {
        execute(
            Command::new("git")
                .current_dir(&checkout)
                .env("GIT_TERMINAL_PROMPT", "0")
                .args(args),
        )?;
    }
    let resolved = execute(
        Command::new("git")
            .current_dir(&checkout)
            .args(["rev-parse", "HEAD"]),
    )?;
    ensure!(
        std::str::from_utf8(&resolved.stdout)?.trim() == baseline,
        "The vcpkg checkout differs from the native manifest"
    );
    let recipe = root.join(MANIFEST);
    for patch in PORT_PATCHES {
        execute(
            Command::new("git")
                .current_dir(&checkout)
                .args(["apply", "--unidiff-zero"])
                .arg(recipe.join(patch)),
        )?;
    }
    let temp = work.join("temp");
    let downloads = work.join("downloads");
    let manifest = work.join("manifest");
    let triplets = work.join("triplets");
    fs::create_dir(&temp)?;
    fs::create_dir(&downloads)?;
    fs::create_dir(&manifest)?;
    fs::create_dir(&triplets)?;
    fs::copy(recipe.join("vcpkg.json"), manifest.join("vcpkg.json"))?;
    fs::copy(
        recipe.join(TRIPLET_TEMPLATE),
        triplets.join(format!("{TRIPLET}.cmake")),
    )?;
    let owned_command = |program: PathBuf| {
        let mut command = Command::new(program);
        command
            .current_dir(&checkout)
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .env("VCPKG_ROOT", &checkout)
            .env("VCPKG_DOWNLOADS", &downloads)
            .env("VCPKG_DISABLE_METRICS", "1")
            .env("VCPKG_BINARY_SOURCES", "clear")
            .stdin(Stdio::null());
        command
    };
    ensure!(
        owned_command(checkout.join("bootstrap-vcpkg.bat"))
            .arg("-disableMetrics")
            .status()?
            .success(),
        "Bootstrap the pinned vcpkg tool"
    );
    let install = work.join("installed");
    ensure!(
        owned_command(checkout.join("vcpkg.exe"))
            .args(["install", "--disable-metrics"])
            .arg(format!("--triplet={TRIPLET}"))
            .arg(format!("--host-triplet={TRIPLET}"))
            .arg(format!("--overlay-triplets={}", triplets.display()))
            .args(OVERLAY_PORTS.map(|port| {
                format!(
                    "--overlay-ports={}",
                    checkout.join("ports").join(port).display()
                )
            }))
            .arg(format!("--x-manifest-root={}", manifest.display()))
            .arg(format!("--x-install-root={}", install.display()))
            .status()?
            .success(),
        "Build the pinned Windows ARM64 FFmpeg ports"
    );
    Ok(install)
}

fn source_trees(buildtrees: &Path, port: &str) -> Result<Vec<PathBuf>> {
    let source = PathBuf::from(port).join("src");
    if !buildtrees.join(&source).exists() {
        return Ok(Vec::new());
    }
    let mut directories = Vec::new();
    for entry in fs::read_dir(buildtrees.join(&source))? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().context("vcpkg source folder name")?;
        if entry.file_type()?.is_dir() && name.ends_with(".clean") {
            ensure!(filename(name), "Unexpected vcpkg source folder name");
            directories.push(source.join(name));
        }
    }
    ensure!(
        directories.len() <= 8,
        "Unexpected source closure for {port}"
    );
    directories.sort();
    Ok(directories)
}

fn corresponding_sources(
    root: &Path,
    work: &Path,
    installed: &Path,
    font_archive: &Path,
    baseline: &str,
    system32: &Path,
) -> Result<(Value, PathBuf)> {
    let status = fs::read_to_string(installed.join("vcpkg/status"))?;
    let ports = status
        .lines()
        .filter_map(|line| line.strip_prefix("Package: "))
        .collect::<BTreeSet<_>>();
    ensure!(
        (2..=128).contains(&ports.len()),
        "Unexpected vcpkg port closure size"
    );
    let buildtrees = work.join("vcpkg/buildtrees");
    let mut trees = Vec::new();
    for port in &ports {
        ensure!(filename(port), "Unsafe vcpkg port name");
        trees.extend(source_trees(&buildtrees, port)?);
    }
    let required_tree = |name: &str| {
        trees
            .iter()
            .find(|path| path.starts_with(name))
            .with_context(|| format!("Missing corresponding source for {name}"))
    };
    let ffmpeg_license = buildtrees
        .join(required_tree("ffmpeg")?)
        .join("COPYING.GPLv3");
    required_tree("x264")?;
    let reproducible = work.join("corresponding-source");
    fs::create_dir(&reproducible)?;
    fs::copy(
        root.join(MANIFEST).join("vcpkg.json"),
        reproducible.join("vcpkg.json"),
    )?;
    for patch in PORT_PATCHES {
        fs::copy(root.join(MANIFEST).join(patch), reproducible.join(patch))?;
    }
    fs::copy(
        root.join(MANIFEST).join(TRIPLET_TEMPLATE),
        reproducible.join(format!("{TRIPLET}.cmake")),
    )?;
    fs::copy(
        font_archive,
        reproducible.join(font_archive.file_name().context("Font archive filename")?),
    )?;
    fs::write(reproducible.join("vcpkg-status.txt"), status.as_bytes())?;
    let notices = reproducible.join("notices");
    fs::create_dir(&notices)?;
    for port in &ports {
        let copyright = installed
            .join(TRIPLET)
            .join("share")
            .join(port)
            .join("copyright");
        if copyright.is_file() {
            fs::copy(copyright, notices.join(format!("{port}.txt")))?;
        }
    }
    fs::write(
        reproducible.join("RECIPE.txt"),
        format!(
            "Windows ARM64 CPU profile\nDonor ARM64 recipe: {DONOR}\nvcpkg: {baseline}\n\
             Bootstrap vcpkg at that commit, put the included triplet and manifest in\n\
             the selected manifest directory. At the vcpkg checkout, apply both included patches\n\
             using git apply --unidiff-zero <patch-file>.\n\
             Run a native release-only build from the manifest directory:\n\
             vcpkg install --triplet={TRIPLET} --host-triplet={TRIPLET} --overlay-triplets=. --overlay-ports=<vcpkg-checkout>/ports/ffmpeg --overlay-ports=<vcpkg-checkout>/ports/dav1d\n\
             The vcpkg snapshot contains the matching recipes, patches and upstream digests.\n\
             Extracted source trees include the applied port patches.\n"
        ),
    )?;
    // Git archive preserves the exact port recipes and patches without any checkout metadata.
    execute(
        Command::new("git")
            .current_dir(work.join("vcpkg"))
            .args(["archive", "--format=zip"])
            .arg(format!(
                "--output={}",
                reproducible.join("vcpkg-recipe.zip").display()
            ))
            .arg(baseline),
    )?;
    let archive = work.join(SOURCE_ARCHIVE);
    execute(
        Command::new(system32.join("tar.exe"))
            .args(["--create", "--format=pax", "--file"])
            .arg(&archive)
            .arg("-C")
            .arg(work)
            .arg("corresponding-source")
            .arg("-C")
            .arg(&buildtrees)
            .args(&trees),
    )?;
    Ok((
        json!({"archive":digest(&archive)?, "source_trees":trees.len(), "ports":ports.len()}),
        ffmpeg_license,
    ))
}

fn verify_media_configuration(executable: &str, version: &str) -> Result<()> {
    let identity = version
        .lines()
        .next()
        .and_then(|line| line.split_ascii_whitespace().nth(2));
    ensure!(
        identity == Some(FFMPEG_VERSION),
        "The relocated {executable} does not report FFmpeg {FFMPEG_VERSION}"
    );
    let flags = version
        .lines()
        .find_map(|line| line.strip_prefix("configuration: "))
        .context("The relocated FFmpeg helper did not report its build configuration")?;
    let arguments = || flags.split_ascii_whitespace();
    for flag in [
        "--enable-libx264",
        "--enable-libdav1d",
        "--enable-gpl",
        "--enable-version3",
        "--disable-network",
        "--disable-protocols",
    ] {
        ensure!(
            arguments().any(|argument| argument == flag),
            "The relocated {executable} is missing the required build option {flag}"
        );
    }
    ensure!(
        !arguments().any(|argument| argument == "--enable-nonfree"),
        "The relocated {executable} enables non-free components"
    );
    let protocols = arguments().find_map(|argument| argument.strip_prefix("--enable-protocol="));
    ensure!(
        protocols.map(|value| value.trim_matches('\'')) == Some("file,pipe,fd"),
        "The relocated {executable} does not restrict protocols to file, pipe and fd"
    );
    Ok(())
}

fn assemble(root: &Path, work: &Path, system32: &Path, app_source: &str) -> Result<()> {
    let recipe: Value = serde_json::from_slice(&fs::read(root.join(MANIFEST).join("vcpkg.json"))?)?;
    let baseline = field(&recipe, "builtin-baseline")?;
    ensure!(
        baseline.len() == 40 && baseline.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "Missing exact vcpkg commit"
    );
    let installed = vcpkg(root, work, baseline)?;
    let output = work.join("profile");
    let bin = output.join("bin");
    let fonts = output.join("fonts");
    fs::create_dir_all(&bin)?;
    fs::create_dir(&fonts)?;
    let media = installed.join(TRIPLET).join("tools/ffmpeg");
    let mut records = Vec::new();
    for executable in APPS {
        let binary = bin.join(executable);
        fs::copy(media.join(executable), &binary)?;
        require_arm64_image(&binary)?;
        let runtime = execute(
            Command::new(&binary)
                .env_clear()
                .env("PATH", system32)
                .env(
                    "SYSTEMROOT",
                    system32.parent().context("Windows system root")?,
                )
                .arg("-version"),
        )?;
        verify_media_configuration(executable, std::str::from_utf8(&runtime.stdout)?)?;
        let mut record = digest(&binary)?;
        record["path"] = json!(format!("bin/{executable}"));
        records.push(record);
    }
    let font_lock: Value = serde_json::from_str(LOCK)?;
    let font = font_lock["archives"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["role"] == "font"))
        .context("Reviewed Windows font lock")?;
    stage(
        std::slice::from_ref(font),
        font["size"].as_u64().context("Font archive bytes")?,
        1024 * 1024,
        work,
        &system32.join("curl.exe"),
    )?;
    let font_archive = work.join(input(std::slice::from_ref(font), "font")?);
    unpack(
        &system32.join("tar.exe"),
        &font_archive,
        work,
        "dejavu-sans-ttf-2.37",
    )?;
    let font = fonts.join("DejaVuSans.ttf");
    fs::copy(work.join("dejavu-sans-ttf-2.37/ttf/DejaVuSans.ttf"), &font)?;
    let mut record = digest(&font)?;
    ensure!(
        record["sha256"] == font_lock["source_attestations"]["font_sha256"],
        "Unexpected Windows ARM64 portable font identity"
    );
    record["path"] = json!("fonts/DejaVuSans.ttf");
    records.push(record);
    let (sources, license) =
        corresponding_sources(root, work, &installed, &font_archive, baseline, system32)?;
    fs::write(
        output.join("embed-profile.json"),
        serde_json::to_vec_pretty(&json!({
            "schema_version": 1,
            "target": TARGET,
            "app_source": app_source,
            "files": records,
            "ffmpeg_version": FFMPEG_VERSION,
            "vcpkg_baseline": baseline,
            "corresponding_sources": sources,
            "status": "native_cpu_candidate",
        }))?,
    )?;
    bundle_app(
        root,
        work,
        &output,
        system32,
        Delivery {
            target: TARGET,
            source_archive: SOURCE_ARCHIVE,
            ffmpeg_license: &license,
        },
    )
    .context("Exercise the native Windows ARM64 package")
}
