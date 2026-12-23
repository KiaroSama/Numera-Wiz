//! Finalize authenticated inputs for the protected candidate artifact upload.
use super::{RUN_ORIGIN, ledger, source_scope::coverage::Candidate, tracked_with_source};
use anyhow::{Context, Result, ensure};
use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, Mode, OFlags, RenameFlags},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::File,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::Path,
};
use uuid::Uuid;

mod owner;

const OUTPUT: &str = "release-evidence";
const MEMBERS: [&str; 4] = [
    "required-evidence.json",
    "observed-evidence.json",
    "qualification-ledger.json",
    "owner-qualification-plan.json",
];
const MAX_MEMBER: u64 = ledger::MAX_HOSTED_MEMBER_BYTES;
const ZIP_HEADROOM: u64 = 64 * 1024;
const OPEN_DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

struct Document {
    bytes: Vec<u8>,
    value: Value,
}

fn known_hash(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && value.bytes().any(|byte| byte != b'0')
}

fn env_hash(key: &str, length: usize) -> Result<String> {
    let value = env::var(key).with_context(|| format!("Missing trusted pin {key}"))?;
    ensure!(known_hash(&value, length), "Invalid trusted pin {key}");
    Ok(value)
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn require_private_directory(directory: &OwnedFd) -> Result<()> {
    let stat = fs::fstat(directory)?;
    ensure!(
        stat.st_uid == rustix::process::geteuid().as_raw() && stat.st_mode & 0o077 == 0,
        "Release evidence requires an exclusively owned private staging directory"
    );
    Ok(())
}

fn read_pinned(directory: &OwnedFd, name: &str, limit: u64, pin: &str) -> Result<Vec<u8>> {
    let file = File::from(
        fs::openat(
            directory,
            name,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY,
            Mode::empty(),
        )
        .with_context(|| format!("Open verified {name}"))?,
    );
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file()
            && metadata.mode() & 0o077 == 0
            && metadata.uid() == rustix::process::geteuid().as_raw()
            && metadata.len() > 0
            && metadata.len() <= limit,
        "Invalid protected member {name}"
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= limit && sha256(&bytes) == pin,
        "Protected member differs from its size or SHA-256 pin: {name}"
    );
    Ok(bytes)
}

fn input(directory: &OwnedFd, name: &str, limit: u64, pin: &str) -> Result<Document> {
    let bytes = read_pinned(directory, name, limit, pin)?;
    let value = serde_json::from_slice(&bytes).with_context(|| format!("Decode {name}"))?;
    Ok(Document { bytes, value })
}

fn verify_host() -> Result<String> {
    for (key, expected) in [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_REPOSITORY", "KiaroSama/Numera-Wiz"),
        ("GITHUB_REF", "refs/heads/main"),
        ("GITHUB_WORKFLOW_REF", ledger::WORKFLOW_REF),
        ("GITHUB_EVENT_NAME", "workflow_dispatch"),
        ("GITHUB_ACTOR", "KiaroSama"),
        ("GITHUB_TRIGGERING_ACTOR", "KiaroSama"),
    ] {
        ensure!(
            env::var(key).as_deref() == Ok(expected),
            "Release assembly belongs to the owner-started main candidate workflow"
        );
    }
    let run = env::var("GITHUB_RUN_ID")?;
    ensure!(
        run.len() <= 20
            && !run.starts_with('0')
            && run.parse::<u64>().is_ok_and(|id| id > 0)
            && run.bytes().all(|byte| byte.is_ascii_digit()),
        "Release assembly needs the exact current workflow run"
    );
    Ok(format!("{RUN_ORIGIN}{run}"))
}

pub(crate) fn run(root: &Path) -> Result<()> {
    let run = verify_host()?;
    let mut args = env::args_os().skip(2);
    let work = args
        .next()
        .context("Missing verified evidence staging directory")?;
    ensure!(
        args.next().is_none(),
        "Provide one verified evidence staging directory"
    );
    let directory = fs::open(Path::new(&work), OPEN_DIR, Mode::empty())?;
    require_private_directory(&directory)?;

    let manifest_sha = env_hash("CANDIDATE_MANIFEST_SHA256", 64)?;
    let manifest = input(
        &directory,
        "candidate-manifest.json",
        1024 * 1024,
        &manifest_sha,
    )?;
    let candidate = Candidate::from_manifest(&manifest.value, manifest_sha)?;
    let required = input(
        &directory,
        MEMBERS[0],
        MAX_MEMBER,
        &env_hash("REQUIRED_EVIDENCE_SHA256", 64)?,
    )?;
    let observed = input(
        &directory,
        MEMBERS[1],
        MAX_MEMBER,
        &env_hash("OBSERVED_EVIDENCE_SHA256", 64)?,
    )?;
    let plan = input(
        &directory,
        MEMBERS[3],
        MAX_MEMBER,
        &env_hash("OWNER_PLAN_SHA256", 64)?,
    )?;
    let review = env_hash("OWNER_REPORT_SHA256", 64)?;
    let commit = env_hash("OWNER_REPORT_COMMIT", 40)?;
    let report = input(&directory, "owner-qualification.json", 256 * 1024, &review)?;
    let candidate_sha = &candidate.manifest_sha256;
    let location = format!(
        "https://github.com/KiaroSama/Numera-Wiz/blob/{commit}/.github/owner-evidence/{candidate_sha}/owner-qualification.json"
    );

    owner::verify(
        root,
        &directory,
        owner::Documents {
            manifest: &manifest.value,
            required: &required.value,
            observed: &observed.value,
            plan: &plan.value,
            report: &report.value,
        },
        owner::Review {
            candidate_sha,
            run: &run,
            location: &location,
            sha256: &review,
        },
    )?;
    let tracked = tracked_with_source(root, &required.value, crate::tracked_completion(root)?)?;
    // Derivation runs the same complete document join as release-gate.
    let ledger = serde_json::to_vec(&ledger::derive(&required.value, &observed.value, &tracked)?)?;
    let payload = [
        required.bytes.as_slice(),
        observed.bytes.as_slice(),
        ledger.as_slice(),
        plan.bytes.as_slice(),
    ];
    verify_budget(payload.map(|entry| entry.len() as u64))?;
    publish(&directory, payload)
}

fn verify_budget(lengths: [u64; MEMBERS.len()]) -> Result<()> {
    ensure!(
        lengths
            .into_iter()
            .all(|length| length > 0 && length <= MAX_MEMBER)
            && lengths.into_iter().sum::<u64>() <= MAX_MEMBER - ZIP_HEADROOM,
        "Complete release evidence exceeds the bounded archive payload"
    );
    Ok(())
}

fn publish(directory: &OwnedFd, payload: [&[u8]; MEMBERS.len()]) -> Result<()> {
    let pending = format!(".release-evidence-{}", Uuid::new_v4().simple());
    let pending = pending.as_str();
    fs::mkdirat(directory, pending, Mode::RUSR | Mode::WUSR | Mode::XUSR)?;
    let stage = match fs::openat(directory, pending, OPEN_DIR, Mode::empty()) {
        Ok(stage) => stage,
        Err(error) => {
            let _ = fs::unlinkat(directory, pending, AtFlags::REMOVEDIR);
            return Err(error).context("Open the private release evidence output stage");
        }
    };
    let result = (|| -> Result<()> {
        for (name, bytes) in MEMBERS.into_iter().zip(payload) {
            let mut file = File::from(fs::openat(
                &stage,
                name,
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            )?);
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        fs::fsync(&stage)?;
        fs::renameat_with(
            directory,
            pending,
            directory,
            OUTPUT,
            RenameFlags::NOREPLACE,
        )?;
        Ok(())
    })();
    if result.is_err() {
        for name in MEMBERS {
            let _ = fs::unlinkat(&stage, name, AtFlags::empty());
        }
        let _ = fs::unlinkat(directory, pending, AtFlags::REMOVEDIR);
    }
    result.context("Publish the complete release evidence directory")?;
    fs::fsync(directory).context("Sync the release evidence output directory")
}

pub(super) fn self_check() -> Result<()> {
    use std::{fs as std_fs, os::unix::fs::DirBuilderExt};

    owner::self_check()?;
    let allowance = MAX_MEMBER - ZIP_HEADROOM;
    ensure!(
        verify_budget([1, 1, 1, allowance - 3]).is_ok()
            && verify_budget([1, 1, 1, allowance - 2]).is_err()
            && verify_budget([1, 0, 1, 1]).is_err()
            && verify_budget([u64::MAX, 1, 1, 1]).is_err(),
        "The release output budget accepted an incomplete or oversized payload"
    );
    let work = env::temp_dir().join(format!("numera-release-finalization-{}", Uuid::new_v4()));
    std_fs::DirBuilder::new().mode(0o700).create(&work)?;
    let check = (|| -> Result<()> {
        let directory = fs::open(&work, OPEN_DIR, Mode::empty())?;
        require_private_directory(&directory)?;
        let output = work.join(OUTPUT);
        std_fs::create_dir(&output)?;
        let transport: [&[u8]; 4] = [b"one", b"two", b"three", b"four"];
        ensure!(
            publish(&directory, transport).is_err()
                && output.read_dir()?.next().is_none()
                && work.read_dir()?.count() == 1,
            "Release output staging replaced an existing destination or left a partial result"
        );
        std_fs::remove_dir(&output)?;
        publish(&directory, transport)?;
        ensure!(
            output.read_dir()?.count() == MEMBERS.len()
                && work.read_dir()?.count() == 1
                && publish(&directory, [b"replacement"; MEMBERS.len()]).is_err(),
            "Release transport must finalize exactly once with four entries"
        );
        let delivered = fs::openat(&directory, OUTPUT, OPEN_DIR, Mode::empty())?;
        require_private_directory(&delivered)?;
        let first = MEMBERS[0];
        let pin = sha256(transport[0]);
        ensure!(
            read_pinned(&delivered, first, 3, &pin)?.as_slice() == transport[0]
                && read_pinned(&delivered, first, 2, &pin).is_err()
                && read_pinned(&delivered, first, 3, &sha256(b"tWo")).is_err(),
            "Release input custody accepted inconsistent bytes or limit"
        );
        for (name, expected) in MEMBERS.into_iter().zip(transport) {
            ensure!(
                std_fs::read(output.join(name))?.as_slice() == expected,
                "Final transport member changed"
            );
        }
        Ok(())
    })();
    let cleanup = std_fs::remove_dir_all(work);
    check?;
    cleanup?;
    Ok(())
}
