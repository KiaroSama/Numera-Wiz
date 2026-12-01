//! Match runtime packages to the source lock and retain their verified archives.
use super::{LOCK, SOURCE_LOCK, download, metadata, number, process, run_tool, text, verify};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::{Duration, Instant},
};

const SOURCE_WORKERS: usize = 6;
const SOURCE_TRANSFER_BUDGET: u64 = 720;
const SEED_BYTES: u64 = 247_828_480;
const SEED_SHA256: &str = "2e406863bd7c28583edd1a2f86dd1121710ff7ed273598bfd05e175ab3d50602";
const LOCK_MEMBERS: [(&str, &str); 2] = [
    ("ubuntu-source-lock.json", SOURCE_LOCK),
    ("linux-build-inputs.json", LOCK),
];
type SourceMembers<'a> = BTreeMap<&'a str, (&'a str, u64, &'a str)>;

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
) -> Result<Value> {
    let locked: Value = serde_json::from_str(SOURCE_LOCK)?;
    let sources = locked["source_packages"]
        .as_array()
        .context("Missing corresponding-source lock")?;
    let archive_root = directory.join("corresponding-source");
    fs::create_dir(&archive_root)?;
    let mut inputs = SourceMembers::new();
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
    let provenance = if let Some(seed) =
        std::env::var_os("NW_LINUX_SOURCE_ARCHIVE_SEED").filter(|value| !value.is_empty())
    {
        unpack_seed(Path::new(&seed), &archive_root, media, &inputs)
            .context("Verify the reviewed Linux source seed against current locks")?;
        json!({"scope":"verified_locked_source_members","workflow_run_id":46606255110_u64,
            "artifact_id":15467594603_u64,"source_archive_sha256":SEED_SHA256})
    } else {
        download_sources(directory, &archive_root, media, snapshot, inputs)?;
        json!({"scope":"verified_publisher_source_members"})
    };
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
    Ok(provenance)
}

fn download_sources(
    directory: &Path,
    archive_root: &Path,
    media: &Value,
    snapshot: &str,
    inputs: SourceMembers<'_>,
) -> Result<()> {
    let name = text(media, "filename")?;
    fs::copy(directory.join(name), archive_root.join(name))?;
    let deadline = Instant::now() + Duration::from_secs(SOURCE_TRANSFER_BUDGET);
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
    let mut input_rows = inputs.into_iter().collect::<Vec<_>>();
    input_rows.sort_by_key(|(_, (_, size, _))| Reverse(*size));
    std::thread::scope(|scope| -> Result<()> {
        let workers = (0..SOURCE_WORKERS.min(input_rows.len()))
            .map(|worker| {
                let input_rows = &input_rows;
                scope.spawn(move || {
                    input_rows
                        .iter()
                        .skip(worker)
                        .step_by(SOURCE_WORKERS)
                        .try_for_each(|(name, (pool, size, digest))| {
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
    for (name, content) in LOCK_MEMBERS {
        fs::write(archive_root.join(name), content)?;
    }
    Ok(())
}

fn unpack_seed(
    seed: &Path,
    archive_root: &Path,
    media: &Value,
    inputs: &SourceMembers<'_>,
) -> Result<()> {
    ensure!(
        fs::symlink_metadata(seed)?.is_file(),
        "Invalid source seed file"
    );
    verify(seed, SEED_BYTES, SEED_SHA256)?;
    let name = text(media, "filename")?;
    let signature_name = format!("{name}.asc");
    let mut expected = inputs
        .keys()
        .copied()
        .chain([name, signature_name.as_str()])
        .chain(LOCK_MEMBERS.iter().map(|(name, _)| *name))
        .collect::<BTreeSet<_>>();
    let deadline = Instant::now() + Duration::from_secs(90);
    let listing = process::run(
        process::command("/usr/bin/tar")
            .args(["--list", "--verbose", "--numeric-owner", "--file"])
            .arg(seed),
        deadline,
        15,
        None,
    )?;
    listing.success()?;
    let mut directory = false;
    for line in listing.text()?.lines() {
        let member = line
            .split_ascii_whitespace()
            .last()
            .context("Missing source seed member")?;
        if member == "corresponding-source/" && line.starts_with('d') {
            ensure!(!directory, "Repeated source seed directory");
            directory = true;
            continue;
        }
        ensure!(
            line.starts_with('-')
                && member
                    .strip_prefix("corresponding-source/")
                    .is_some_and(|member| expected.remove(member)),
            "Unexpected source seed member"
        );
    }
    ensure!(
        directory && expected.is_empty(),
        "Incomplete source seed archive"
    );
    let parent = archive_root
        .parent()
        .context("Missing source staging parent")?;
    run_tool(
        process::command("/usr/bin/tar")
            .current_dir(parent)
            .args([
                "--extract",
                "--no-same-owner",
                "--no-same-permissions",
                "--no-overwrite-dir",
                "--file",
            ])
            .arg(seed),
        deadline,
        30,
    )?;
    for (name, (_, size, sha256)) in inputs {
        verify(&archive_root.join(name), *size, sha256)?;
    }
    verify(
        &archive_root.join(name),
        number(media, "size")?,
        text(media, "sha256")?,
    )?;
    verify(
        &archive_root.join(signature_name),
        number(media, "signature_size")?,
        text(media, "signature_sha256")?,
    )?;
    for (name, content) in LOCK_MEMBERS {
        verify(
            &archive_root.join(name),
            content.len() as u64,
            &metadata::digest(content.as_bytes()),
        )?;
    }
    Ok(())
}
