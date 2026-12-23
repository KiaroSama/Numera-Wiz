//! Path-free startup evidence from the native ARM64 media tools.
use crate::package::digest;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CAPTURE_LIMIT: u64 = 64 * 1024;
const IMAGE_LIMIT: u64 = 256 * 1024 * 1024;

pub(super) struct Probe {
    executable: String,
    started_epoch_seconds: u64,
    elapsed_ms: u128,
    pid: u32,
    status: ExitStatus,
    completion: &'static str,
    pub(super) stdout: Vec<u8>,
    stdout_bytes: u64,
    stderr_bytes: u64,
}

struct Capture(PathBuf);

impl Capture {
    fn create(path: PathBuf) -> Result<(Self, File)> {
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?;
        Ok((Self(path), file))
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Probe {
    pub(super) fn run(path: &Path, mut command: Command, work: &Path, role: &str) -> Result<Self> {
        let executable = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| safe_module(name))
            .context("Expected a native tool basename")?
            .to_owned();
        let (stdout_path, stdout) =
            Capture::create(work.join(format!("{executable}-{role}-stdout")))?;
        let (stderr_path, stderr) =
            Capture::create(work.join(format!("{executable}-{role}-stderr")))?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        let started_epoch_seconds = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let clock = Instant::now();
        let mut child = command.spawn().context("Launch the native version probe")?;
        drop(command);
        let pid = child.id();
        let (status, completion) = loop {
            let status = child.try_wait();
            let reason = if let Ok(Some(status)) = status {
                break (status, "exited");
            } else if status.is_err() {
                "wait_failed"
            } else if [stdout_path.0.as_path(), stderr_path.0.as_path()]
                .into_iter()
                .any(|path| fs::metadata(path).is_ok_and(|file| file.len() > CAPTURE_LIMIT))
            {
                "capture_limit"
            } else if clock.elapsed() >= Duration::from_secs(12) {
                "timeout"
            } else {
                thread::sleep(Duration::from_millis(25));
                continue;
            };
            // A -version probe owns one native leaf; the operating system's
            // separate crash reporter is neither part of the tool nor terminated here.
            let _ = child.kill();
            let cleanup = Instant::now();
            let status = loop {
                if let Some(status) = child.try_wait().context("Reap the native version probe")? {
                    break status;
                }
                ensure!(
                    cleanup.elapsed() < Duration::from_secs(3),
                    "Native version probe cleanup expired"
                );
                thread::sleep(Duration::from_millis(25));
            };
            break (status, reason);
        };
        let then_stdout = fs::metadata(&stdout_path.0)?.len();
        let stderr_bytes = fs::metadata(&stderr_path.0)?.len();
        let completion = if then_stdout > CAPTURE_LIMIT || stderr_bytes > CAPTURE_LIMIT {
            "capture_limit"
        } else {
            completion
        };
        let mut stdout = Vec::new();
        File::open(&stdout_path.0)?
            .take(CAPTURE_LIMIT)
            .read_to_end(&mut stdout)?;
        Ok(Self {
            executable,
            started_epoch_seconds,
            elapsed_ms: clock.elapsed().as_millis(),
            pid,
            status,
            completion,
            stdout,
            stdout_bytes: then_stdout,
            stderr_bytes,
        })
    }

    pub(super) fn success(&self) -> bool {
        self.completion == "exited" && self.status.success()
    }

    pub(super) fn status(&self) -> Value {
        json!({"completion": self.completion, "exit_status": self.status.code().map(|code| format!("0x{:08x}", code as u32))})
    }

    fn receipt(&self, role: &str) -> Value {
        json!({
            "role": role, "executable": self.executable, "process_id": self.pid,
            "started_epoch_seconds": self.started_epoch_seconds, "elapsed_ms": self.elapsed_ms,
            "status": self.status(), "stdout_bytes": self.stdout_bytes,
            "stderr_bytes": self.stderr_bytes,
        })
    }
}

fn u16le(bytes: &[u8], from: usize) -> u16 {
    u16::from_le_bytes([bytes[from], bytes[from + 1]])
}

fn u32le(bytes: &[u8], from: usize) -> u32 {
    u32::from_le_bytes([
        bytes[from],
        bytes[from + 1],
        bytes[from + 2],
        bytes[from + 3],
    ])
}

fn read(file: &mut File, offset: u64, bytes: &mut [u8]) -> Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(bytes)?;
    Ok(())
}

fn coff(file: &mut File) -> Result<(u64, [u8; 24])> {
    let mut header = [0; 64];
    read(file, 0, &mut header)?;
    let offset = u64::from(u32le(&header, 60));
    ensure!(
        &header[..2] == b"MZ" && (64..=65536).contains(&offset),
        "Invalid PE DOS header"
    );
    let mut pe = [0; 24];
    read(file, offset, &mut pe)?;
    ensure!(&pe[..4] == b"PE\0\0", "Invalid PE signature");
    Ok((offset, pe))
}

fn machine(path: &Path) -> Option<String> {
    let (_, pe) = coff(&mut File::open(path).ok()?).ok()?;
    Some(format!("0x{:04x}", u16le(&pe, 4)))
}

struct Section {
    rva: u32,
    raw_bytes: u32,
    offset: u32,
    flags: u32,
}

struct Image {
    file: File,
    machine: u16,
    entrypoint: u32,
    directories: Vec<(u32, u32)>,
    sections: Vec<Section>,
}

impl Image {
    fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        ensure!(
            length <= IMAGE_LIMIT,
            "Native media image exceeds inspection bounds"
        );
        let (offset, pe) = coff(&mut file)?;
        let machine = u16le(&pe, 4);
        let count = usize::from(u16le(&pe, 6));
        let optional_bytes = usize::from(u16le(&pe, 20));
        ensure!(
            (112..=1024).contains(&optional_bytes) && (1..=96).contains(&count),
            "Invalid PE section metadata"
        );
        let mut optional = vec![0; optional_bytes];
        read(&mut file, offset + 24, &mut optional)?;
        ensure!(u16le(&optional, 0) == 0x20b, "Expected a PE32+ media tool");
        let directory_count = usize::try_from(u32le(&optional, 108))?;
        ensure!(
            directory_count <= 16 && 112 + directory_count * 8 <= optional.len(),
            "Invalid PE directory table"
        );
        let (directory_rows, _) = optional[112..112 + directory_count * 8].as_chunks::<8>();
        let directories = directory_rows
            .iter()
            .map(|entry| (u32le(entry, 0), u32le(entry, 4)))
            .collect();
        let mut headers = vec![0; count * 40];
        read(&mut file, offset + 24 + optional_bytes as u64, &mut headers)?;
        let mut sections = Vec::with_capacity(count);
        for row in headers.as_chunks::<40>().0 {
            let section = Section {
                rva: u32le(row, 12),
                raw_bytes: u32le(row, 16),
                offset: u32le(row, 20),
                flags: u32le(row, 36),
            };
            ensure!(
                u64::from(section.offset) + u64::from(section.raw_bytes) <= length,
                "PE section exceeds the image"
            );
            sections.push(section);
        }
        Ok(Self {
            file,
            machine,
            entrypoint: u32le(&optional, 16),
            directories,
            sections,
        })
    }

    fn directory(&self, index: usize) -> (u32, u32) {
        self.directories.get(index).copied().unwrap_or_default()
    }

    fn span(&self, rva: u32, bytes: usize) -> Result<(u64, u32)> {
        let bytes = u32::try_from(bytes)?;
        let matches = self.sections.iter().filter_map(|section| {
            let delta = rva.checked_sub(section.rva)?;
            (delta.checked_add(bytes)? <= section.raw_bytes)
                .then_some((u64::from(section.offset) + u64::from(delta), section.flags))
        });
        let mut mapped = matches;
        let found = mapped.next().context("PE RVA has no file-backed section")?;
        ensure!(
            mapped.next().is_none(),
            "PE RVA has ambiguous file-backed sections"
        );
        Ok(found)
    }

    fn rva(&mut self, rva: u32, bytes: &mut [u8]) -> Result<()> {
        let (offset, _) = self.span(rva, bytes.len())?;
        read(&mut self.file, offset, bytes)
    }

    fn import_name(&mut self, rva: u32) -> Result<String> {
        let section = self
            .sections
            .iter()
            .find(|section| {
                rva.checked_sub(section.rva)
                    .is_some_and(|delta| delta < section.raw_bytes)
            })
            .context("Import name is outside file-backed PE sections")?;
        let bytes = (section.raw_bytes - (rva - section.rva)).min(128) as usize;
        let mut name = [0; 128];
        self.rva(rva, &mut name[..bytes])?;
        let end = name[..bytes]
            .iter()
            .position(|byte| *byte == 0)
            .context("Unterminated PE import name")?;
        let text = std::str::from_utf8(&name[..end])?;
        ensure!(safe_module(text), "A PE import had an unsafe module name");
        Ok(text.to_owned())
    }

    fn imports(&mut self, index: usize, delayed: bool) -> Result<Vec<String>> {
        let (base, bytes) = self.directory(index);
        if base == 0 && bytes == 0 {
            return Ok(Vec::new());
        }
        let width = if delayed { 32 } else { 20 };
        let mut names = Vec::new();
        for offset in (0..bytes).step_by(width as usize).take(128) {
            ensure!(
                offset.checked_add(width).is_some_and(|end| end <= bytes),
                "Truncated PE import descriptor"
            );
            let mut row = [0; 32];
            let rva = base
                .checked_add(offset)
                .context("PE import descriptor RVA overflow")?;
            self.rva(rva, &mut row[..width as usize])?;
            if row[..width as usize].iter().all(|byte| *byte == 0) {
                return Ok(names);
            }
            ensure!(
                !delayed || u32le(&row, 0) & 1 == 1,
                "Non-RVA delay import descriptor"
            );
            let name = u32le(&row, if delayed { 4 } else { 12 });
            names.push(self.import_name(name)?);
        }
        anyhow::bail!("PE import descriptor count exceeded its bound or lacked a terminator")
    }

    fn entry_instruction(&mut self) -> Option<String> {
        if !matches!(self.machine, 0xaa64 | 0xa64e) || !self.entrypoint.is_multiple_of(4) {
            return None;
        }
        let (offset, flags) = self.span(self.entrypoint, 4).ok()?;
        if flags & 0x2000_0000 == 0 {
            return None;
        }
        let mut word = [0; 4];
        read(&mut self.file, offset, &mut word).ok()?;
        Some(format!("0x{:08x}", u32::from_le_bytes(word)))
    }
}

fn safe_module(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || [b"COM", b"LPT"].into_iter().any(|prefix| {
            stem.as_bytes()
                .strip_prefix(prefix)
                .is_some_and(|number| matches!(number, [b'1'..=b'9']))
        });
    !reserved
        && !name.is_empty()
        && name.len() <= 120
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

fn search_candidate(name: &str, beside: &Path, system32: &Path) -> Value {
    let lower = name.to_ascii_lowercase();
    let (candidate, architecture) = if lower.starts_with("api-ms-") || lower.starts_with("ext-ms-")
    {
        ("api_set_contract", None)
    } else if beside.join(name).is_file() {
        ("beside_executable", machine(&beside.join(name)))
    } else if system32.join(name).is_file() {
        ("system32_file", machine(&system32.join(name)))
    } else {
        ("absent_in_two_inspected_locations", None)
    };
    json!({"module":name, "search_candidate":candidate, "candidate_machine":architecture})
}

fn image_diagnostics(binary: &Path, system32: &Path) -> Result<Value> {
    let mut image = Image::open(binary)?;
    let beside = binary
        .parent()
        .context("Missing native media binary directory")?;
    let imports = |names: Result<Vec<String>>| match names {
        Ok(names) => {
            json!({"entries":names.iter().map(|name| search_candidate(name, beside, system32)).collect::<Vec<_>>()})
        }
        Err(_) => json!({"status":"unreadable_or_outside_inspection_bounds"}),
    };
    let (tls, tls_bytes) = image.directory(9);
    Ok(json!({
        "identity":digest(binary)?,
        "pe_machine":format!("0x{:04x}", image.machine),
        "entry_rva":format!("0x{:08x}", image.entrypoint),
        "arm64_entry_instruction":image.entry_instruction(),
        "tls_directory":{"rva":format!("0x{tls:08x}"),"bytes":tls_bytes},
        "executable_file_regions":image.sections.iter()
            .filter(|section| section.flags & 0x2000_0000 != 0 && section.raw_bytes > 0)
            .map(|section| json!({"rva":section.rva,"raw_bytes":section.raw_bytes,"file_offset":section.offset}))
            .collect::<Vec<_>>(),
        "import_table":imports(image.imports(1, false)),
        "delay_import_table":imports(image.imports(13, true)),
    }))
}

pub(super) fn retain(
    artifact: &Path,
    binary: &Path,
    system32: &Path,
    attempt: &str,
    strict: &Probe,
    inherited: &[(&str, &Probe)],
) -> Result<()> {
    let mut probes = vec![strict.receipt("relocated_offline")];
    probes.extend(inherited.iter().map(|(role, probe)| probe.receipt(role)));
    let image = image_diagnostics(binary, system32)
        .unwrap_or_else(|_| json!({"status":"unreadable_or_outside_inspection_bounds"}));
    let report = json!({
        "schema_version":1,"attempt":attempt,"image":image,"probes":probes,
        "import_scope":"direct_and_delay_names_in_the_image; candidate_locations_are_not_loader_resolution"
    });
    let evidence = artifact.join(format!(
        "arm64-{}-{attempt}-startup.json",
        strict.executable
    ));
    fs::write(evidence, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
