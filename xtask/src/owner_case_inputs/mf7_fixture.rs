//! Offline CPU authoring for the pending Windows CUDA reconfiguration case.

use crate::toolchain_capture::process;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs::{self, DirBuilder, File, OpenOptions},
    io::Read,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[path = "mf7_fixture/proof.rs"]
mod proof;

const SOURCE: &str = "c935e37456b3398deefe358e0227dc030c051822";
const PORTABLE_RECEIPT: &str = "742024706bbf552568ede32fa6ec970fdf861fd57e102dbaaf35ffa462a41897";
const METHOD_SEAL: &str = "8237935b8e70af9fd09772ddadbb65fd84f90f78f76802548eda7555aa8cb9fe";
const STABLE: &str = "mf7-stable-twin.mkv";
const CHANGED: &str = "mf7-matrix-switch.mkv";
const STABLE_SHA: &str = "ae033fe7ea7b139d9d0a2bc7cb5df861506b1ea6bdda1c8990aa7c4240652d9b";
const CHANGED_SHA: &str = "d21fc97d8f6ad2b4a0bad0e4002c21c2d6a639f0b65858296315fa95cd5a6de9";
const TWIN_BYTES: u64 = 4_130_551;
const MAX_MEDIA: u64 = 8 * 1024 * 1024;
const PREFIX: &str = "prefix.h264";
const ORIGINAL: &str = "ordinary.h264";
const ALTERNATE: &str = "late-matrix.h264";
const SPLICED: &str = "splice.h264";
const FIRST_EPOCH: usize = 3_072;
const SWITCHES: usize = 48;
const PERIOD: usize = 6;
const FRAMES: usize = FIRST_EPOCH + SWITCHES * PERIOD;
const SIGNAL: [&str; 3] = ["color_range", "color_primaries", "color_transfer"];
const HELD_FORMAT: [&str; 12] = [
    "-protocol_whitelist",
    "fd",
    "-format_whitelist",
    "matroska",
    "-f",
    "matroska",
    "-fd",
    "0",
    "-blocksize",
    "65536",
    "-i",
    "fd:",
];

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn open_bounded(path: &Path, maximum: u64) -> Result<File> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(metadata.is_file(), "Expected a regular MF7 input file");
    let file = File::open(path)?;
    ensure!(
        file.metadata()?.len() <= maximum,
        "MF7 file exceeds its bound"
    );
    Ok(file)
}

fn read_bounded(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_bounded(path, maximum)?
        .take(maximum + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= maximum, "MF7 file exceeded its bound");
    Ok(bytes)
}

struct Runtime {
    bin: PathBuf,
    files: serde_json::Map<String, Value>,
}

impl Runtime {
    fn authenticate(bin: &Path, receipt: &Path) -> Result<Self> {
        let bytes = read_bounded(receipt, 1024 * 1024)?;
        ensure!(
            hash(&bytes) == PORTABLE_RECEIPT,
            "MF7 portable receipt checksum mismatch"
        );
        let document: Value = serde_json::from_slice(&bytes)?;
        ensure!(document["source"] == SOURCE, "MF7 portable source mismatch");
        let files = document["component"]["offline_install"]["ffmpeg"]["runtime"]["files"]
            .as_object()
            .context("Missing MF7 runtime component identities")?;
        ensure!(files.len() == 45, "Unexpected MF7 runtime component count");
        for tool in ["ffmpeg", "ffprobe"] {
            ensure!(
                files[tool]["sha256"] == document["first_launch"]["result"][tool]["sha256"],
                "MF7 component must match its independently executed first-launch receipt"
            );
        }
        let runtime = Self {
            bin: bin.canonicalize()?,
            files: files.clone(),
        };
        runtime.revalidate()?;
        Ok(runtime)
    }

    fn revalidate(&self) -> Result<()> {
        let mut names = BTreeSet::new();
        for entry in fs::read_dir(&self.bin)? {
            ensure!(
                names.len() < self.files.len(),
                "Unexpected MF7 runtime directory member"
            );
            let name = entry?.file_name();
            let name = name
                .to_str()
                .context("MF7 runtime member name must use UTF-8")?;
            let approved = self
                .files
                .get(name)
                .context("Unlisted MF7 runtime directory member")?;
            let expected = approved["bytes"]
                .as_u64()
                .context("Invalid runtime byte count")?;
            let file = open_bounded(&self.bin.join(name), expected)?;
            let mut digest = Sha256::new();
            let mut reader = file.take(expected + 1);
            let mut buf = [0u8; 64 * 1024];
            let mut actual = 0u64;
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                digest.update(&buf[..n]);
                actual += n as u64;
            }
            ensure!(
                actual == expected && approved["sha256"] == hex::encode(digest.finalize()),
                "MF7 runtime member byte identity changed"
            );
            names.insert(name.to_owned());
        }
        ensure!(
            names.len() == self.files.len(),
            "Missing MF7 runtime directory member"
        );
        Ok(())
    }
}

struct Run<'a> {
    runtime: &'a Runtime,
    work: &'a Path,
    deadline: Instant,
}

impl Run<'_> {
    fn call(&self, tool: &str, args: &[&str], input: Option<&str>) -> Result<process::Output> {
        let path = self.runtime.bin.join(tool);
        let path = path.to_str().context("MF7 component path must use UTF-8")?;
        let mut command = process::command(path);
        command
            .env("PATH", "")
            .env("HOME", self.work)
            .env("LD_LIBRARY_PATH", env::join_paths([&self.runtime.bin])?)
            .env("AV_LOG_FORCE_NOCOLOR", "1")
            .current_dir(self.work)
            .args(args);
        if let Some(name) = input {
            command.stdin(open_bounded(&self.work.join(name), MAX_MEDIA)?);
        }
        let output = process::run(&mut command, self.deadline, 25, None)?;
        output.success()?;
        ensure!(
            output.stdout.len() <= 4 * 1024 * 1024 && output.stderr.len() <= 128 * 1024,
            "MF7 native output exceeded its evidence bound"
        );
        Ok(output)
    }

    fn probe(&self, name: &str, args: &[&str]) -> Result<Value> {
        let mut command = args.to_vec();
        command.extend(HELD_FORMAT);
        let output = self.call("ffprobe", &command, Some(name))?;
        ensure!(
            output.stderr.is_empty(),
            "MF7 FFprobe reported an input diagnostic"
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    }

    fn segment(&self, name: &str, frames: usize, matrix: &str) -> Result<()> {
        let frames = frames.to_string();
        let signal = format!(
            "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace={matrix}"
        );
        let codec_signal = format!("colorprim=bt709:transfer=bt709:colormatrix={matrix}");
        self.call(
            "ffmpeg",
            &[
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=192x128:rate=24",
                "-vf",
                &signal,
                "-c:v",
                "libx264",
                "-profile:v",
                "high",
                "-preset",
                "veryfast",
                "-crf",
                "20",
                "-g",
                "24",
                "-bf",
                "0",
                "-threads:v",
                "2",
                "-filter_threads",
                "1",
                "-pix_fmt",
                "yuv420p",
                "-x264-params",
                &codec_signal,
                "-frames:v",
                &frames,
                "-bitexact",
                "-fs",
                "8388608",
                "-f",
                "h264",
                name,
            ],
            None,
        )?;
        Ok(())
    }

    fn compose(&self, output: &str, changed: bool, pressure: &str) -> Result<()> {
        let splice = self.work.join(SPLICED);
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&splice)?;
        let mut count = 0;
        for (index, part) in std::iter::once(PREFIX)
            .chain((0..SWITCHES).map(|index| {
                if changed && index.is_multiple_of(2) {
                    ALTERNATE
                } else {
                    ORIGINAL
                }
            }))
            .enumerate()
        {
            let component = open_bounded(&self.work.join(part), MAX_MEDIA)?;
            let length = component.metadata()?.len();
            ensure!(
                length > 0 && (index == 0 || length <= 65_536),
                "Unexpected MF7 segment length"
            );
            count = process::check_count(count, length, MAX_MEDIA)?;
            ensure!(
                std::io::copy(&mut component.take(length + 1), &mut file)? == length,
                "MF7 segment changed during assembly"
            );
        }
        file.sync_all()?;
        drop(file);
        let clock = self.call(
            "ffprobe",
            &[
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-f",
                "h264",
                "-show_entries",
                "stream=time_base",
                "-of",
                "json",
                SPLICED,
            ],
            None,
        )?;
        let clock: Value = serde_json::from_slice(&clock.stdout)?;
        ensure!(
            clock["streams"] == json!([{"time_base":"1/1200000"}]),
            "Unexpected authored raw clock"
        );
        self.call(
            "ffmpeg",
            &[
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-protocol_whitelist",
                "file",
                "-f",
                "h264",
                "-framerate",
                "24",
                "-i",
                SPLICED,
                "-map",
                "0:0",
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-c:v",
                "copy",
                "-bsf:v",
                "setts=pts=N*50000:dts=N*50000:duration=50000",
                "-bitexact",
                "-metadata",
                pressure,
                "-fs",
                "8388608",
                "-f",
                "matroska",
                output,
            ],
            None,
        )?;
        fs::remove_file(splice)?;
        Ok(())
    }
}

fn verify_twin(work: &Path, name: &str, sha256: &str) -> Result<Value> {
    let bytes = read_bounded(&work.join(name), TWIN_BYTES)?;
    ensure!(
        bytes.len() as u64 == TWIN_BYTES && hash(&bytes) == sha256,
        "MF7 twin bytes do not match the independently frozen corpus"
    );
    Ok(json!({"name":name,"bytes":TWIN_BYTES,"sha256":sha256}))
}

pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<()> {
    let paths: Vec<_> = args.into_iter().take(4).map(PathBuf::from).collect();
    let [bin, receipt, output] = paths.as_slice() else {
        anyhow::bail!("Expected runtime bin, verified portable receipt, and fresh output directory")
    };
    let runtime = Runtime::authenticate(bin, receipt)?;
    let name = output
        .file_name()
        .context("Missing MF7 output directory name")?;
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let parent = parent.unwrap_or_else(|| Path::new(".")).canonicalize()?;
    let output = parent.join(name);
    DirBuilder::new().mode(0o700).create(&output)?;
    let output = nw_platform::security::private_directory(&output)?;
    let stamp = nw_platform::files::DirectoryStamp::capture_resolved(&output)?;
    let work = Run {
        runtime: &runtime,
        work: stamp.path(),
        deadline: Instant::now() + Duration::from_secs(120),
    };
    for (name, frames, matrix) in [
        (PREFIX, FIRST_EPOCH, "bt709"),
        (ORIGINAL, PERIOD, "bt709"),
        (ALTERNATE, PERIOD, "smpte170m"),
    ] {
        work.segment(name, frames, matrix)?;
    }
    let mut pressure = String::from("comment=");
    for index in 0..24 {
        if index != 0 {
            pressure.push('\n');
        }
        pressure.push_str(&format!(
            "Independent matrix-transition test line {index:02} "
        ));
        pressure.push_str(&"a".repeat(160));
    }
    work.compose(STABLE, false, &pressure)?;
    work.compose(CHANGED, true, &pressure)?;
    let stable = verify_twin(&output, STABLE, STABLE_SHA)?;
    let changed = verify_twin(&output, CHANGED, CHANGED_SHA)?;
    let facts = proof::observe(&work)?;
    runtime.revalidate()?;
    stamp.revalidate()?;
    verify_twin(&output, STABLE, STABLE_SHA)?;
    verify_twin(&output, CHANGED, CHANGED_SHA)?;
    for file in [
        PREFIX,
        ORIGINAL,
        ALTERNATE,
        proof::STABLE_RENDER,
        proof::CHANGED_RENDER,
        proof::DROPPED_RENDER,
    ] {
        fs::remove_file(output.join(file))?;
    }
    let manifest = json!({
        "schema":"numera.mf7-j04.rust-cpu-fixture.v1",
        "scope":"linux-x64-offline-native-software",
        "owner_case":"application_gpu_reconfiguration_retention",
        "owner_case_state":"pending_protected_candidate_and_physical_windows_gpu",
        "runtime_source": SOURCE, "runtime_component":runtime.files,
        "portable_receipt_sha256":PORTABLE_RECEIPT,"independent_method_manifest_sha256":METHOD_SEAL,
        "corpus":{"stable":stable,"changed":changed}, "observed":facts,
        "protected_candidate_verified":false,"physical_gpu_verified":false,"release_qualified":false
    });
    let mut bytes = serde_json::to_vec_pretty(&manifest)?;
    bytes.push(b'\n');
    ensure!(bytes.len() <= 32 * 1024, "MF7 receipt exceeds its bound");
    stamp.revalidate()?;
    let path = stamp.path().join("mf7-cpu-fixture.json");
    nw_platform::security::write_private(&path, &bytes, false)?;
    Ok(())
}
