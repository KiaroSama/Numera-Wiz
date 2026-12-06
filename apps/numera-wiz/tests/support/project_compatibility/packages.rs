//! Identify the actual prior and current packages against the frozen manifest.
use super::*;

#[derive(Clone)]
pub(super) struct Binary {
    pub(super) path: PathBuf,
    pub(super) identity: Value,
    pub(super) source: String,
    pub(super) label: &'static str,
}
impl Binary {
    pub(super) fn verify(&self) -> Result<()> {
        ensure!(
            file_identity(&self.path)? == self.identity,
            "Executable changed after identity validation"
        );
        Ok(())
    }
    pub(super) fn hash(&self) -> Result<&str> {
        self.identity["sha256"].as_str().context("Executable hash")
    }
}
pub(super) struct Configuration {
    pub(super) old: Binary,
    pub(super) new: Binary,
}
pub(super) fn environment_path(name: &str) -> Result<PathBuf> {
    let path =
        PathBuf::from(std::env::var_os(name).context("Required compatibility path missing")?);
    ensure!(path.is_absolute(), "Compatibility paths must be absolute");
    Ok(path)
}
pub(super) fn configuration(evidence: &Evidence) -> Result<Configuration> {
    ensure!(
        std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
        "Actual compatibility execution requires hosted checks"
    );
    let manifest_path = environment_path("NW_COMPAT_BASELINE_MANIFEST")?;
    let bytes = fs::read(&manifest_path)?;
    ensure!(
        bytes.as_slice()
            == include_bytes!("../../../../../ci/project-compatibility-baseline.json").as_slice(),
        "Baseline manifest differs from frozen source"
    );
    let manifest: Value = serde_json::from_slice(&bytes)?;
    let label = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x64",
        ("windows", "x86_64") => "windows-x64",
        ("macos", "aarch64") => "macos-arm64",
        ("macos", "x86_64") => "macos-x64",
        _ => anyhow::bail!("Unsupported native compatibility target"),
    };
    let target = manifest["targets"]
        .as_array()
        .context("Baseline targets")?
        .iter()
        .find(|row| row["target"] == label)
        .context("Missing baseline target")?;
    let evidence_dir = environment_path("NW_COMPAT_EVIDENCE_DIR")?;
    let prepared = read_json(&evidence_dir.join("preparation.json"), 65536)?;
    let source = std::env::var("NW_SOURCE_SHA").context("Current source SHA")?;
    ensure!(
        source.len() == 40 && source.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "Invalid current source SHA"
    );
    ensure!(
        prepared["status"] == "prepared"
            && prepared["target"] == label
            && prepared["source_sha"] == source
            && prepared["baseline_source_sha"] == manifest["source_sha"]
            && prepared["baseline_run"] == manifest["run_id"]
            && prepared["baseline_attempt"] == manifest["run_attempt"]
            && prepared["manifest_sha256"] == sha(&bytes),
        "Required package preparation did not succeed for these sources"
    );
    let provenance = read_json(
        &evidence_dir.join("current-package-provenance.json"),
        8 * 1024 * 1024,
    )?;
    let run = format!(
        "https://github.com/{}/actions/runs/{}",
        std::env::var("GITHUB_REPOSITORY")?,
        std::env::var("GITHUB_RUN_ID")?
    );
    ensure!(
        provenance["source_sha"] == source
            && provenance["target"] == label
            && provenance["run_url"] == run
            && provenance["run_attempt"] == std::env::var("GITHUB_RUN_ATTEMPT")?
            && provenance["native_features"] == json!(["desktop", "embedded-web"]),
        "Package provenance is not this exact hosted composition"
    );
    ensure!(
        provenance["executable"]["bytes"]
            .as_u64()
            .is_some_and(|bytes| bytes > 0),
        "Package executable length must be an integer"
    );
    let executable = if cfg!(windows) {
        "numera-wiz.exe"
    } else {
        "numera-wiz"
    };
    let entry = if cfg!(target_os = "macos") {
        "Numera Wiz.app/Contents/MacOS/numera-wiz"
    } else {
        executable
    };
    let matching = provenance["files"]
        .as_array()
        .context("Package file inventory")?
        .iter()
        .filter(|file| file["path"] == entry)
        .collect::<Vec<_>>();
    ensure!(
        matching.len() == 1
            && matching[0]["sha256"] == provenance["executable"]["sha256"]
            && matching[0]["bytes"] == provenance["executable"]["bytes"]
            && prepared["current"] == provenance["executable"],
        "Package executable file identity differs"
    );
    let old = Binary {
        path: environment_path("NW_COMPAT_PREVIOUS_EXE")?,
        identity: json!({"bytes":target["executable_bytes"],"sha256":target["executable_sha256"]}),
        source: text(&manifest, "source_sha")?,
        label: "prior",
    };
    let new = Binary {
        path: environment_path("NW_COMPAT_CURRENT_EXE")?,
        identity: provenance["executable"].clone(),
        source,
        label: "current",
    };
    ensure!(
        old.path != new.path
            && old.identity != new.identity
            && prepared["previous"] == old.identity,
        "Distinct identified executable snapshots are required"
    );
    old.verify()?;
    new.verify()?;
    evidence.record(json!({"phase":"configuration","target":label,"baseline_source":old.source,"baseline_run":manifest["run_id"],"baseline_attempt":manifest["run_attempt"],"prior":old.identity,"current_source":new.source,"current":new.identity,"native_features":provenance["native_features"]}))?;
    Ok(Configuration { old, new })
}
