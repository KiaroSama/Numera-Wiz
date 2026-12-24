//! Bounded file operations shared by the candidate preflight evidence writers.
use anyhow::{Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

#[path = "proof_files/required_rejection.rs"]
mod required_rejection;

pub(super) const MIB: u64 = 1024 * 1024;

pub(super) fn hash_bytes(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(super) fn hash_file(path: &Path) -> Result<(u64, String)> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Expected a regular file"
    );
    let mut reader = File::open(path)?.take(2 * 1024 * MIB + 1);
    let mut digest = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let n = std::io::Read::read(&mut reader, &mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
        bytes += n as u64;
    }
    ensure!(
        bytes > 0 && bytes <= 2 * 1024 * MIB,
        "File exceeds the preflight size bound"
    );
    Ok((bytes, hex::encode(digest.finalize())))
}

pub(super) fn read_document(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Expected a regular JSON file"
    );
    let mut data = Vec::new();
    File::open(path)?.take(MIB + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MIB,
        "JSON document exceeds the preflight size bound"
    );
    Ok(data)
}

pub(super) fn write_report(path: &Path, report: &Value) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    serde_json::to_writer_pretty(&mut file, report)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn record_bound_leaves(
    root: &nw_platform::files::DirectoryStamp,
    invocation: uuid::Uuid,
    family: Value,
    (bundle, inputs): (&Value, &Value),
    device_sha256: &str,
    (window, cpu, refusal): (&Value, &Value, Option<&Value>),
) -> Result<()> {
    record_desktop_cpu(
        root,
        invocation,
        family.clone(),
        bundle,
        inputs,
        device_sha256,
        (window, cpu),
    )?;
    required_rejection::record(
        root,
        invocation,
        &family,
        (bundle, inputs),
        device_sha256,
        (refusal, cpu),
    )
}

fn record_desktop_cpu(
    root: &nw_platform::files::DirectoryStamp,
    invocation: uuid::Uuid,
    mut family: Value,
    bundle: &Value,
    inputs: &Value,
    device_sha256: &str,
    (window, cpu): (&Value, &Value),
) -> Result<()> {
    use crate::desktop_cpu_observation as composite;

    if !composite::both_passed(window, cpu) {
        return Ok(());
    }
    family["owner_case_inputs_sha256"] = bundle["owner_case_inputs_sha256"].clone();
    family["decode_fixtures_sha256"] = bundle["decode_fixtures_sha256"].clone();
    family["device_policy_sha256"] = bundle["device_policy_sha256"].clone();
    family["device_sha256"] = Value::from(device_sha256);
    let read = |name: &str| -> Result<_> {
        let source = root.open_child_source(std::ffi::OsStr::new(name))?;
        let mut bytes = Vec::new();
        source
            .try_clone_file()?
            .take(composite::MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok((source, bytes))
    };
    let (window_source, window_bytes) = read(composite::WINDOW_REPORT)?;
    let (cpu_source, cpu_bytes) = read(composite::CPU_REPORT)?;
    let manifest = composite::encode(
        invocation,
        &family,
        composite::Leaf {
            original: window,
            bytes: &window_bytes,
            input_sha256: &inputs["supplemental_native_window"]["input_sha256"],
        },
        composite::Leaf {
            original: cpu,
            bytes: &cpu_bytes,
            input_sha256: &inputs["cpu_reference"]["input_sha256"],
        },
    )?;
    window_source.revalidate()?;
    cpu_source.revalidate()?;
    root.revalidate()?;
    nw_platform::security::write_private(&root.path().join(composite::REPORT), &manifest, false)?;
    Ok(())
}
