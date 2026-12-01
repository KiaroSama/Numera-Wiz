//! Match runtime packages to the source lock and retain their verified archives.
use super::{LOCK, SOURCE_LOCK, download, metadata, number, process, run_tool, text};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::{Duration, Instant},
};

pub(super) fn source_closure(profile: &Value, snapshot: &str) -> Result<Value> {
    let locked: Value = serde_json::from_str(SOURCE_LOCK)?;
    ensure!(
        locked["snapshot"] == snapshot,
        "Corresponding sources use a different Ubuntu snapshot"
    );
    let libraries = profile["runtime"]["package_provenance"]
        .as_object()
        .context("Missing native source identities")?;
    let native = libraries
        .values()
        .chain(std::iter::once(&profile["font"]["provenance"]));
    let observed = native
        .map(|row| Ok((text(row, "source")?, text(row, "source_version")?)))
        .collect::<Result<BTreeSet<_>>>()?;
    let sources = locked["source_packages"]
        .as_array()
        .context("Missing corresponding-source lock")?;
    let expected = sources
        .iter()
        .map(|row| Ok((text(row, "name")?, text(row, "version")?)))
        .collect::<Result<BTreeSet<_>>>()?;
    ensure!(
        observed == expected && expected.len() == sources.len(),
        "Native payload and source lock differ"
    );
    Ok(
        json!({"package_count":expected.len(),"source_lock_sha256":metadata::digest(SOURCE_LOCK.as_bytes()),
        "total_source_bytes":number(&locked, "total_source_bytes")?}),
    )
}

pub(super) fn source_archive(
    directory: &Path,
    delivery: &Path,
    media: &Value,
    snapshot: &str,
) -> Result<()> {
    let locked: Value = serde_json::from_str(SOURCE_LOCK)?;
    let sources = locked["source_packages"]
        .as_array()
        .context("Missing corresponding-source lock")?;
    let archive_root = directory.join("corresponding-source");
    fs::create_dir(&archive_root)?;
    let name = text(media, "filename")?;
    fs::copy(directory.join(name), archive_root.join(name))?;
    let deadline = Instant::now() + Duration::from_secs(300);
    let signature_sha = text(media, "signature_sha256")?;
    metadata::sha256(signature_sha)?;
    download(
        &format!("{}.asc", text(media, "url")?),
        &archive_root.join(format!("{name}.asc")),
        number(media, "signature_size")?,
        signature_sha,
        deadline,
        false,
    )?;
    let mut inputs = BTreeMap::new();
    let mut total = 0;
    for source in sources {
        let pool = text(source, "directory")?;
        ensure!(
            pool.starts_with("pool/")
                && pool.split('/').all(|component| {
                    !matches!(component, "" | "." | "..")
                        && component
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b".+~_-".contains(&byte))
                }),
            "Invalid corresponding-source directory"
        );
        for file in source["files"]
            .as_array()
            .context("Missing source archive members")?
        {
            let name = text(file, "filename")?;
            ensure!(
                !matches!(name, "" | "." | "..")
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b".+~_-".contains(&byte)),
                "Invalid corresponding-source filename"
            );
            let size = number(file, "bytes")?;
            ensure!(
                (1..=process::FILE_LIMIT).contains(&size),
                "Corresponding-source payload too large"
            );
            total = process::check_count(total, size, 256 * 1024 * 1024)?;
            let digest = text(file, "sha256")?;
            metadata::sha256(digest)?;
            ensure!(
                inputs.insert(name, (pool, size, digest)).is_none(),
                "Repeated corresponding-source archive"
            );
        }
    }
    ensure!(
        !inputs.is_empty() && total == number(&locked, "total_source_bytes")?,
        "Corresponding-source archive size differs"
    );
    let input_rows = inputs.into_iter().collect::<Vec<_>>();
    std::thread::scope(|scope| -> Result<()> {
        let workers = input_rows
            .chunks(input_rows.len().div_ceil(6))
            .map(|group| {
                let archive_root = &archive_root;
                scope.spawn(move || {
                    group.iter().try_for_each(|(name, (pool, size, digest))| {
                        download(
                            &format!("{snapshot}/{pool}/{name}"),
                            &archive_root.join(name),
                            *size,
                            digest,
                            deadline,
                            false,
                        )
                    })
                })
            })
            .collect::<Vec<_>>();
        for worker in workers {
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("Corresponding-source staging worker stopped"))??;
        }
        Ok(())
    })?;
    fs::write(archive_root.join("ubuntu-source-lock.json"), SOURCE_LOCK)?;
    fs::write(archive_root.join("linux-build-inputs.json"), LOCK)?;
    let destination = delivery.join("corresponding-source.tar");
    let deadline = Instant::now() + Duration::from_secs(40);
    run_tool(
        process::command("/usr/bin/tar")
            .current_dir(directory)
            .args(["--create", "--sort=name", "--format=posix", "--file"])
            .arg(destination)
            .arg("corresponding-source"),
        deadline,
        40,
    )?;
    Ok(())
}
