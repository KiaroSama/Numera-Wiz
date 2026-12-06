//! Verify byte identity and bound transfers for locked toolchain archives.
use super::{metadata, process};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    path::Path,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub(in super::super) fn verify(path: &Path, size: u64, expected_sha256: &str) -> Result<()> {
    let mut file = File::open(path)?;
    ensure!(
        file.metadata()?.len() == size,
        "Archive size differs for {}",
        path.display()
    );
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    let mut total = 0;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total = process::check_count(total, count as u64, size)?;
        hash.update(&buffer[..count]);
    }
    ensure!(
        total == size && hex::encode(hash.finalize()) == expected_sha256,
        "Archive digest differs for {}",
        path.display()
    );
    Ok(())
}

fn fetch_archive(
    url: &str,
    output: &Path,
    size: u64,
    deadline: Instant,
    allow_https_redirect: bool,
    resume_at: Option<u64>,
) -> Result<process::Output> {
    let length = size.to_string();
    let per_transfer = if size > 64 * 1024 * 1024 { 120 } else { 55 };
    let seconds = deadline
        .saturating_duration_since(Instant::now())
        .as_secs()
        .saturating_sub(2)
        .min(per_transfer);
    ensure!(seconds > 0, "Locked archive staging deadline exhausted");
    let transfer_seconds = seconds.to_string();
    let mut command = process::command("/usr/bin/curl");
    command.args([
        "--disable",
        "--silent",
        "--show-error",
        "--fail",
        "--proto",
        "=https",
        "--connect-timeout",
        "8",
        "--speed-limit",
        "8192",
        "--speed-time",
        "12",
        "--max-time",
        &transfer_seconds,
        "--max-filesize",
        &length,
    ]);
    if allow_https_redirect {
        command.args(["--location", "--max-redirs", "5", "--proto-redir", "=https"]);
    }
    if let Some(offset) = resume_at {
        command.args(["--range", &format!("{offset}-")]);
    }
    command.args(["--", url]);
    process::run(&mut command, deadline, seconds + 2, Some(output))
}

fn recover_archive(
    url: &str,
    partial: &Path,
    size: u64,
    offset: u64,
    deadline: Instant,
    allow_https_redirect: bool,
) -> Result<()> {
    if offset == 0 || offset >= size {
        fs::remove_file(partial)?;
        return fetch_archive(url, partial, size, deadline, allow_https_redirect, None)?.success();
    }
    let tail = partial.with_extension("remaining");
    let remaining = size - offset;
    fetch_archive(
        url,
        &tail,
        remaining,
        deadline,
        allow_https_redirect,
        Some(offset),
    )?
    .success()?;
    {
        let mut source = File::open(&tail)?;
        ensure!(
            source.metadata()?.len() == remaining,
            "Unexpected archive range length"
        );
        let mut destination = OpenOptions::new().append(true).open(partial)?;
        ensure!(
            std::io::copy(&mut source, &mut destination)? == remaining,
            "Incomplete archive suffix"
        );
    }
    fs::remove_file(tail)?;
    Ok(())
}

fn retryable_transfer(response: &process::Output) -> bool {
    // Reader errors are returned as Err by the supervisor before it produces
    // an Output. The elapsed-time case can leave a safely bounded partial.
    if let Some(failure) = &response.failure {
        return failure == "native output failure or deadline exceeded; no truncation accepted";
    }
    match response.status.code() {
        Some(5 | 6 | 7 | 18 | 28 | 52 | 55 | 56) => true,
        Some(22) => String::from_utf8_lossy(&response.stderr)
            .lines()
            .any(|line| {
                matches!(
                    line.strip_prefix("curl: (22) The requested URL returned error: "),
                    Some("404" | "408" | "410" | "429" | "500" | "502" | "503" | "504")
                )
            }),
        _ => false,
    }
}

fn archive_transports(url: &str, redirects: bool) -> Result<Vec<(String, bool)>> {
    // The historical ARM64 lock authenticates this original. Canonical also
    // serves the identical original in its live and security pools.
    if url
        == "https://snapshot.ubuntu.com/ubuntu/20261129T000000Z/pool/main/e/expat/expat_2.6.1.orig.tar.gz"
    {
        return Ok(vec![
            (
                "https://archive.ubuntu.com/ubuntu/pool/main/e/expat/expat_2.6.1.orig.tar.gz"
                    .into(),
                false,
            ),
            (
                "https://security.ubuntu.com/ubuntu/pool/main/e/expat/expat_2.6.1.orig.tar.gz"
                    .into(),
                false,
            ),
            (url.to_owned(), false),
        ]);
    }
    let Some(pool) = url
        .strip_prefix(metadata::SNAPSHOT)
        .and_then(|path| path.strip_prefix("/pool/"))
    else {
        return Ok(vec![(url.to_owned(), redirects)]);
    };

    let filename = pool
        .rsplit('/')
        .next()
        .context("Missing Ubuntu package filename")?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    // The signed frozen lock determines the path, byte count and digest.
    // These are alternate transports for those exact bytes, not APT sources.
    let mut routes = vec![
        (
            format!("https://archive.ubuntu.com/ubuntu/pool/{pool}"),
            false,
        ),
        (
            format!("https://security.ubuntu.com/ubuntu/pool/{pool}"),
            false,
        ),
        (
            format!("https://launchpad.net/ubuntu/+archive/primary/+files/{filename}"),
            true,
        ),
    ];
    let snapshot = (url.to_owned(), false);
    if filename.ends_with(".deb") {
        // The frozen snapshot retains locked versions after the live pools supersede them.
        routes.insert(0, snapshot);
    } else {
        routes.push(snapshot);
    }
    routes.push((format!("{url}?numera-ci-retry={nonce}"), false));
    Ok(routes)
}

fn locked_linux_route_case() -> Result<()> {
    for (pool, snapshot_first) in [
        (
            "main/b/binutils/libsframe1_2.42-4ubuntu2.10_amd64.deb",
            true,
        ),
        ("main/e/expat/expat_2.6.1.orig.tar.gz", false),
    ] {
        let url = format!("{}/pool/{pool}", metadata::SNAPSHOT);
        let filename = pool.rsplit('/').next().context("Missing test filename")?;
        let snapshot = (url.clone(), false);
        let archive = (
            format!("https://archive.ubuntu.com/ubuntu/pool/{pool}"),
            false,
        );
        let security = (
            format!("https://security.ubuntu.com/ubuntu/pool/{pool}"),
            false,
        );
        let launchpad = (
            format!("https://launchpad.net/ubuntu/+archive/primary/+files/{filename}"),
            true,
        );
        let expected = if snapshot_first {
            [snapshot, archive, security, launchpad]
        } else {
            [archive, security, launchpad, snapshot]
        };
        let routes = archive_transports(&url, false)?;
        let [(retry_url, redirects)] = routes
            .strip_prefix(expected.as_slice())
            .context("Frozen Linux package transport order differs")?
        else {
            bail!("Expected a single final frozen snapshot retry");
        };
        let nonce = retry_url
            .strip_prefix(&format!("{url}?numera-ci-retry="))
            .context("The final retry changed the locked snapshot path")?;
        ensure!(
            !*redirects && !nonce.is_empty() && nonce.bytes().all(|byte| byte.is_ascii_digit()),
            "Expected a direct frozen snapshot retry with a decimal cache marker"
        );
    }
    Ok(())
}

pub(in super::super) fn archive_transport_cases() -> Result<()> {
    locked_linux_route_case()?;
    let original = "https://snapshot.ubuntu.com/ubuntu/20261129T000000Z/pool/main/e/expat/expat_2.6.1.orig.tar.gz";
    let routes = archive_transports(original, false)?;
    ensure!(
        routes
            .iter()
            .map(|(url, redirects)| (url.as_str(), *redirects))
            .eq([
                (
                    "https://archive.ubuntu.com/ubuntu/pool/main/e/expat/expat_2.6.1.orig.tar.gz",
                    false
                ),
                (
                    "https://security.ubuntu.com/ubuntu/pool/main/e/expat/expat_2.6.1.orig.tar.gz",
                    false
                ),
                (original, false),
            ]),
        "The historical ARM64 Expat original needs its exact Canonical archive routes"
    );
    for unchanged in [
        original.replace(".orig.tar.gz", "-2ubuntu0.7.debian.tar.xz"),
        original.replace(".orig.tar.gz", "-2ubuntu0.7.dsc"),
        original.replace("20261129T000000Z", "20261128T000000Z"),
        original.replace("snapshot.ubuntu.com", "snapshot.ubuntu.com.invalid"),
    ] {
        ensure!(
            archive_transports(&unchanged, false)? == [(unchanged, false)],
            "Only the exact historical ARM64 Expat original receives these routes"
        );
    }
    Ok(())
}

pub(in super::super) fn download(
    url: &str,
    output: &Path,
    size: u64,
    expected_sha256: &str,
    deadline: Instant,
    allow_https_redirect: bool,
) -> Result<()> {
    let mut partial_name = output
        .file_name()
        .context("Missing download filename")?
        .to_owned();
    partial_name.push(".partial");
    let partial = output.with_file_name(partial_name);
    let transports = archive_transports(url, allow_https_redirect)?;
    for (index, (transport, redirects)) in transports.iter().enumerate() {
        let response = fetch_archive(transport, &partial, size, deadline, *redirects, None)?;
        let last = index + 1 == transports.len();
        let mut transfer = response.success();
        if response.failure.is_none() && response.status.code() == Some(28) {
            let offset = fs::metadata(&partial)?.len();
            if last || (offset > 0 && offset < size) {
                tracing::warn!(
                    target: super::LOG_TARGET,
                    archive = ?output.file_name(),
                    staged_bytes = offset,
                    "Locked archive transfer timed out, recovering once"
                );
                transfer = recover_archive(transport, &partial, size, offset, deadline, *redirects);
            }
        }
        if transfer.is_ok() {
            verify(&partial, size, expected_sha256)?;
            fs::rename(&partial, output)?;
            return Ok(());
        }
        if last || !retryable_transfer(&response) {
            return transfer.with_context(|| format!("Fetch {}", output.display()));
        }
        tracing::warn!(
                    target: super::LOG_TARGET,
            archive = ?output.file_name(),
            transport_attempt = index + 1,
            "Locked archive transport failed, trying another exact-byte source"
        );
        fs::remove_file(&partial)?;
        let tail = partial.with_extension("remaining");
        if tail.exists() {
            fs::remove_file(tail)?;
        }
    }
    bail!("No transport for locked archive {}", output.display())
}
