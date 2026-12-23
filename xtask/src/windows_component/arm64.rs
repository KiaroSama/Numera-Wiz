//! Build a native Windows ARM64 CPU profile with the donor's pinned vcpkg port set.
mod startup;
use super::{
    APPS, Delivery, LOCK, asset_folder, bundle_app, execute, field, filename, input, stage, unpack,
};
use crate::package::{digest, retain_failure, source};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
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
const X264_RETRY_MESSAGES: [&[u8]; 3] = [
    b"--exists x264 failed with error code: 1",
    b"Package 'x264' not found",
    b"error: building x264:arm64-windows-numera failed with: BUILD_FAILED",
];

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
        assemble(root, &work, &system32, &app_source, &artifact)?;
        crate::package::copy_tree(&work.join("delivery"), &artifact.join("delivery"))?;
        tracing::info!(delivery=%artifact.join("delivery").display(), "Verified the Windows ARM64 portable package");
        Ok(())
    })();
    if let Err(error) = &result {
        retain_failure(&artifact.join("failure.json"), error);
    }
    result
}

fn relay_vcpkg(mut input: impl Read, mut log: impl Write) -> io::Result<[bool; 3]> {
    let mut buffer = [0; 8192];
    let mut observed = [false; 3];
    let overlap = X264_RETRY_MESSAGES
        .iter()
        .map(|message| message.len())
        .max()
        .unwrap_or_default();
    let mut window = Vec::with_capacity(buffer.len() + overlap);
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            return Ok(observed);
        }
        let bytes = &buffer[..count];
        log.write_all(bytes)?;
        log.flush()?;
        window.extend_from_slice(bytes);
        for (matched, message) in observed.iter_mut().zip(X264_RETRY_MESSAGES) {
            *matched |= window.windows(message.len()).any(|part| part == message);
        }
        let prefix = window.len().saturating_sub(overlap);
        drop(window.drain(..prefix));
    }
}

fn run_vcpkg(mut command: Command) -> Result<(bool, bool)> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().context("vcpkg stdout")?;
    let stderr = child.stderr.take().context("vcpkg stderr")?;
    thread::scope(|scope| {
        let output = scope.spawn(move || relay_vcpkg(stdout, io::stdout().lock()));
        let errors = scope.spawn(move || relay_vcpkg(stderr, io::stderr().lock()));
        let status = child.wait()?;
        let output = output
            .join()
            .map_err(|_| anyhow::anyhow!("vcpkg stdout relay stopped"))??;
        let errors = errors
            .join()
            .map_err(|_| anyhow::anyhow!("vcpkg stderr relay stopped"))??;
        let x264_missing = output.into_iter().zip(errors).all(|(out, err)| out || err);
        Ok((status.success(), x264_missing))
    })
}

fn x264_pc_metadata(path: &Path) -> Value {
    const MAX_BYTES: u64 = 8192;
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return json!({"state": "unavailable"});
    };
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return json!({"state": "outside_regular_file_limit"});
    }
    let mut bytes = Vec::new();
    let read = File::open(path).and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes));
    if read.is_err() || bytes.len() as u64 > MAX_BYTES {
        return json!({"state": "read_failed"});
    }
    let text = std::str::from_utf8(&bytes);
    let field = |prefix: &str| {
        text.as_ref().ok().and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix(prefix))
                .map(str::trim)
        })
    };
    let link_flags = field("Libs:").unwrap_or_default();
    json!({
        "state": "read",
        "bytes": bytes.len(),
        "sha256": hex::encode(Sha256::digest(&bytes)),
        "utf8": text.is_ok(),
        "name_is_x264": field("Name:") == Some("x264"),
        "has_version": field("Version:").is_some_and(|value| !value.is_empty()),
        "has_description": field("Description:").is_some_and(|value| !value.is_empty()),
        "has_x264_link_flag": link_flags.split_ascii_whitespace().any(|flag| flag == "-lx264"),
        "has_msvc_x264_link_flag": link_flags.split_ascii_whitespace().any(|flag| flag == "-llibx264"),
    })
}

fn report_x264_metadata(work: &Path, attempt: u8) {
    let checkout = work.join("vcpkg");
    let package = checkout
        .join(format!("packages/x264_{TRIPLET}"))
        .join("lib/pkgconfig/x264.pc");
    let build = checkout
        .join(format!("buildtrees/x264/{TRIPLET}-rel"))
        .join("x264.pc");
    let installed = work
        .join("installed")
        .join(TRIPLET)
        .join("lib/pkgconfig/x264.pc");
    tracing::info!(
        attempt,
        package = %x264_pc_metadata(&package),
        build = %x264_pc_metadata(&build),
        installed = %x264_pc_metadata(&installed),
        "Windows ARM64 x264 package metadata",
    );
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
    let install_ports = || {
        let mut command = owned_command(checkout.join("vcpkg.exe"));
        command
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
            .arg(format!("--x-install-root={}", install.display()));
        command
    };
    let (installed, x264_missing) = run_vcpkg(install_ports())?;
    if !installed {
        ensure!(x264_missing, "Build the pinned Windows ARM64 FFmpeg ports");
        report_x264_metadata(work, 1);
        tracing::warn!(
            "Retrying the pinned Windows ARM64 ports after x264 pkg-config discovery failed"
        );
        let recovered = run_vcpkg(install_ports());
        report_x264_metadata(work, 2);
        ensure!(
            recovered?.0,
            "Build the pinned Windows ARM64 FFmpeg ports after retrying x264"
        );
    }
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
    )
    .context("Archive the pinned Windows ARM64 port recipes with Git")?;
    // The pinned vcpkg MSYS acquisition verifies SHA-512 before extracting the
    // GNU tar package. This owned MSYS root also supplies FFmpeg's build shell.
    let tar = work.join("downloads/tools/msys2/27ddd6925c777801/usr/bin/tar.exe");
    let tar_metadata = fs::symlink_metadata(&tar).context("Locate vcpkg's pinned MSYS GNU tar")?;
    ensure!(
        tar_metadata.is_file()
            && tar_metadata.len() == 511_486
            && digest(&tar)?["sha256"]
                == "df0582941d1f451a76337863ba1dc8d8986ad0faf44f0e5f5c34afeb43c36453",
        "The staged GNU tar does not match the pinned MSYS package"
    );
    let tree_names = trees
        .iter()
        .map(|tree| {
            tree.iter()
                .map(|part| part.to_str().context("vcpkg archive path component"))
                .collect::<Result<Vec<_>>>()
                .map(|parts| parts.join("/"))
        })
        .collect::<Result<Vec<_>>>()?;
    let system_root = system32.parent().context("Windows system root")?;
    let tar_command = || {
        let mut command = Command::new(&tar);
        command
            .current_dir(work)
            .env_clear()
            .env("SystemRoot", system_root)
            .env("TEMP", work.join("temp"))
            .env("TMP", work.join("temp"));
        command
    };
    let archive = work.join(SOURCE_ARCHIVE);
    let archive_argument = format!("--file={SOURCE_ARCHIVE}");
    execute(
        tar_command()
            .args(["--create", "--format=pax", &archive_argument])
            .args(["corresponding-source", "-C", "vcpkg/buildtrees", "--"])
            .args(&tree_names),
    )
    .context("Archive the Windows ARM64 corresponding source with pinned GNU tar")?;
    execute(
        tar_command()
            .args(["--list", &archive_argument, "--no-recursion", "--"])
            .arg("corresponding-source/RECIPE.txt")
            .args(&tree_names),
    )
    .context("Verify all Windows ARM64 source roots in the archive")?;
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

fn verify_relocated_helper(
    binary: &Path,
    installed: &Path,
    system32: &Path,
    private_temp: &Path,
    artifact: &Path,
    attempt: &str,
) -> Result<()> {
    let name = binary
        .file_name()
        .and_then(|name| name.to_str())
        .context("Media helper name")?;
    let system = system32.parent().context("Windows system root")?;
    let mut command = Command::new(binary);
    command
        .current_dir(binary.parent().context("Relocated media directory")?)
        .env_clear()
        .env("PATH", system32)
        .env("SYSTEMROOT", system)
        .env("WINDIR", system)
        .env("TEMP", private_temp)
        .env("TMP", private_temp)
        .arg("-version");
    let strict = startup::Probe::run(binary, command, private_temp, &format!("{attempt}-offline"))
        .with_context(|| format!("Start relocated ARM64 {name}"))?;
    if !strict.success() {
        let diagnostic = |path: &Path, role: &str| -> Result<startup::Probe> {
            let mut command = Command::new(path);
            command
                .current_dir(path.parent().context("Media diagnostic directory")?)
                .arg("-version");
            startup::Probe::run(path, command, private_temp, &format!("{attempt}-{role}"))
        };
        let relocated_normal = diagnostic(binary, "relocated-inherited").ok();
        let installed_normal = diagnostic(installed, "original-inherited").ok();
        let inherited = [
            ("relocated_inherited", relocated_normal.as_ref()),
            ("original_inherited", installed_normal.as_ref()),
        ]
        .into_iter()
        .filter_map(|(role, probe)| probe.map(|probe| (role, probe)))
        .collect::<Vec<_>>();
        if startup::retain(artifact, binary, system32, attempt, &strict, &inherited).is_err() {
            tracing::warn!(
                helper = name,
                "Could not retain bounded ARM64 startup diagnostics"
            );
        }
        let status = |probe: Option<startup::Probe>| {
            probe.map_or_else(
                || json!({"completion":"diagnostic_unavailable"}),
                |probe| probe.status(),
            )
        };
        anyhow::bail!(
            "Native ARM64 {name} did not start with the offline release environment ({}). Inherited environment: relocated {}, original {}",
            strict.status(),
            status(relocated_normal),
            status(installed_normal),
        );
    }
    verify_media_configuration(name, std::str::from_utf8(&strict.stdout)?)
}

fn stage_media_helper(
    installed: &Path,
    linked: &Path,
    binary: &Path,
    system32: &Path,
    private_temp: &Path,
    artifact: &Path,
) -> Result<()> {
    fs::copy(installed, binary)?;
    require_arm64_image(binary)?;
    let packaged_identity = digest(binary)?;
    let linked_identity = linked.is_file().then(|| digest(linked)).transpose()?;
    if let Err(error) = verify_relocated_helper(
        binary,
        installed,
        system32,
        private_temp,
        artifact,
        "installed",
    ) {
        let differs = linked_identity
            .as_ref()
            .is_some_and(|identity| *identity != packaged_identity);
        if !differs {
            return Err(error).context(match linked_identity {
                Some(_) => "Installed helper matches the native link output byte for byte",
                None => "The native link output was absent from its expected build directory",
            });
        }
        // Probe the original link output only when a real post-link byte change is present.
        // The exact same relocation, architecture and configuration checks still apply.
        require_arm64_image(linked)?;
        fs::copy(linked, binary)?;
        ensure!(
            Some(digest(binary)?) == linked_identity,
            "Relocated native link output changed"
        );
        verify_relocated_helper(binary, linked, system32, private_temp, artifact, "linked")
            .with_context(|| format!("Both the installed helper and its distinct native link output failed; installed helper: {error:#}"))?;
        tracing::warn!(helper = ?binary.file_name(), "Used the verified native link output after a post-link byte change");
    }
    Ok(())
}

fn assemble(
    root: &Path,
    work: &Path,
    system32: &Path,
    app_source: &str,
    artifact: &Path,
) -> Result<()> {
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
    let links = work
        .join("vcpkg/buildtrees/ffmpeg")
        .join(format!("{TRIPLET}-rel"));
    let private_temp = work.join("temp");
    let mut records = Vec::new();
    for executable in APPS {
        let binary = bin.join(executable);
        let installed = media.join(executable);
        let stem = executable
            .strip_suffix(".exe")
            .context("Media executable suffix")?;
        let linked = links.join(format!("{stem}_g.exe"));
        stage_media_helper(
            &installed,
            &linked,
            &binary,
            system32,
            &private_temp,
            artifact,
        )?;
        let mut record = digest(&binary)?;
        record["path"] = json!(format!("bin/{executable}"));
        records.push(record);
    }
    tracing::info!(
        helpers = records.len(),
        "Verified relocated Windows ARM64 media helpers before packaging sources"
    );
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
    )
    .context("Fetch and verify the locked Windows ARM64 font archive with System32 curl.exe")?;
    let font_archive = work.join(input(std::slice::from_ref(font), "font")?);
    unpack(
        &system32.join("tar.exe"),
        &font_archive,
        work,
        "dejavu-sans-ttf-2.37",
    )
    .context("List and extract the locked Windows ARM64 font archive with System32 tar.exe")?;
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
