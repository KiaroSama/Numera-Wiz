//! Bounded file operations shared by the candidate preflight evidence writers.
use anyhow::{Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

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
    let bytes = std::io::copy(&mut reader, &mut digest)?;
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
